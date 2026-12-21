//! Snapshot and filter the already-painted frame at backdrop blur barriers.
use std::cell::Cell;

use crate::fast::frame::FrameTarget;
use gpui::Quad;
use wgpu::util::DeviceExt;

/// Consecutive frames without any blurred quad before releasing the three
/// full-viewport backdrop textures.
const BLUR_IDLE_RELEASE_FRAMES: u32 = 30;

/// Initial number of `Params` slots in the dynamic uniform buffer (slot 0 is
/// reserved for the final blit pass; slots 1..N hold per-quad blur params).
const INITIAL_PARAM_SLOTS: u32 = 16;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    bounds: [f32; 4],
    clip: [f32; 4],
    corners: [f32; 4],
    fade_a: [f32; 4],
    fade_b: [f32; 4],
    blur: [f32; 4],
}

/// Compiled pipelines and layout kept alive across idle target releases so
/// reopening a blurred modal/overlay does not recompile WGSL shaders.
struct BackdropBlurPipelines {
    format: wgpu::TextureFormat,
    sampler: wgpu::Sampler,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    horizontal: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
}

/// Full-viewport render targets and pooled dynamic-offset uniform buffer /
/// cached bind groups released once the scene has no blurred quads for
/// `BLUR_IDLE_RELEASE_FRAMES` consecutive frames.
struct BackdropBlurTargets {
    format: wgpu::TextureFormat,
    frame: wgpu::Texture,
    view: wgpu::TextureView,
    snapshot: wgpu::Texture,
    snapshot_view: wgpu::TextureView,
    scratch: wgpu::Texture,
    scratch_view: wgpu::TextureView,
    params_buffer: wgpu::Buffer,
    param_stride: u32,
    slot_capacity: u32,
    next_slot: Cell<u32>,
    horizontal_bind_group: wgpu::BindGroup,
    blur_bind_group: wgpu::BindGroup,
    blit_bind_group: wgpu::BindGroup,
}

#[derive(Default)]
pub(crate) struct BackdropBlur {
    pipelines: Option<BackdropBlurPipelines>,
    targets: Option<BackdropBlurTargets>,
    blur_free_frames: u32,
}

fn create_params_buffer(
    device: &wgpu::Device,
    param_stride: u32,
    slot_capacity: u32,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("backdrop parameters"),
        size: u64::from(param_stride) * u64::from(slot_capacity),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
    original: &wgpu::TextureView,
    params_buffer: &wgpu::Buffer,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: params_buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(original),
            },
        ],
    })
}

impl BackdropBlurPipelines {
    fn new(target: &FrameTarget) -> Self {
        let device = target.device;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<Params>() as u64
                        ),
                    },
                    count: None,
                },
            ],
        });
        let blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop pipeline layout"),
            bind_group_layouts: &[
                Some(&layout),
                None,
                None,
                Some(&target.bind_group_layouts.fast_rounded_clip.layout),
            ],
            immediate_size: 0,
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop blit layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let source = crate::fast::rounded_clip::shader(include_str!("backdrop_blur.wgsl"));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = |label, layout, vertex, fragment| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target.format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let blur = pipeline("backdrop blur", &blur_layout, "vs_blur", "fs_blur");
        let horizontal = pipeline(
            "backdrop horizontal",
            &blit_layout,
            "vs_horizontal",
            "fs_horizontal",
        );
        let blit = pipeline("backdrop blit", &blit_layout, "vs_blit", "fs_blit");
        Self {
            format: target.format,
            sampler,
            layout,
            pipeline: blur,
            horizontal,
            blit,
        }
    }
}

impl BackdropBlurTargets {
    fn new(
        target: &FrameTarget,
        pipelines: &BackdropBlurPipelines,
        size: wgpu::Extent3d,
        required_slots: u32,
    ) -> Self {
        let device = target.device;
        let make_texture = |label, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: target.format,
                usage,
                view_formats: &[],
            })
        };
        let frame = make_texture(
            "backdrop frame",
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let view = frame.create_view(&Default::default());
        let snapshot = make_texture(
            "backdrop snapshot",
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let snapshot_view = snapshot.create_view(&Default::default());
        let scratch = make_texture(
            "backdrop horizontal",
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let scratch_view = scratch.create_view(&Default::default());

        let alignment = device.limits().min_uniform_buffer_offset_alignment.max(1);
        let params_size = std::mem::size_of::<Params>() as u32;
        let param_stride = params_size.next_multiple_of(alignment);
        let slot_capacity = required_slots
            .max(INITIAL_PARAM_SLOTS)
            .checked_next_power_of_two()
            .unwrap_or(required_slots.max(INITIAL_PARAM_SLOTS));
        let params_buffer = create_params_buffer(device, param_stride, slot_capacity);
        let horizontal_bind_group = create_bind_group(
            device,
            &pipelines.layout,
            &pipelines.sampler,
            &snapshot_view,
            &snapshot_view,
            &params_buffer,
            "backdrop horizontal binding",
        );
        let blur_bind_group = create_bind_group(
            device,
            &pipelines.layout,
            &pipelines.sampler,
            &scratch_view,
            &snapshot_view,
            &params_buffer,
            "backdrop blur binding",
        );
        let blit_bind_group = create_bind_group(
            device,
            &pipelines.layout,
            &pipelines.sampler,
            &view,
            &snapshot_view,
            &params_buffer,
            "backdrop blit binding",
        );
        Self {
            format: target.format,
            frame,
            view,
            snapshot,
            snapshot_view,
            scratch,
            scratch_view,
            params_buffer,
            param_stride,
            slot_capacity,
            next_slot: Cell::new(1),
            horizontal_bind_group,
            blur_bind_group,
            blit_bind_group,
        }
    }

    fn ensure_capacity(
        &mut self,
        device: &wgpu::Device,
        pipelines: &BackdropBlurPipelines,
        required_slots: u32,
    ) {
        if required_slots <= self.slot_capacity {
            return;
        }
        self.slot_capacity = required_slots
            .checked_next_power_of_two()
            .unwrap_or(required_slots);
        self.params_buffer = create_params_buffer(device, self.param_stride, self.slot_capacity);
        self.horizontal_bind_group = create_bind_group(
            device,
            &pipelines.layout,
            &pipelines.sampler,
            &self.snapshot_view,
            &self.snapshot_view,
            &self.params_buffer,
            "backdrop horizontal binding",
        );
        self.blur_bind_group = create_bind_group(
            device,
            &pipelines.layout,
            &pipelines.sampler,
            &self.scratch_view,
            &self.snapshot_view,
            &self.params_buffer,
            "backdrop blur binding",
        );
        self.blit_bind_group = create_bind_group(
            device,
            &pipelines.layout,
            &pipelines.sampler,
            &self.view,
            &self.snapshot_view,
            &self.params_buffer,
            "backdrop blit binding",
        );
    }
}

impl BackdropBlur {
    pub(crate) fn prepare(
        &mut self,
        target: &FrameTarget,
        size: wgpu::Extent3d,
        blur_quads: usize,
    ) {
        self.blur_free_frames = 0;
        if self
            .pipelines
            .as_ref()
            .is_none_or(|pipelines| pipelines.format != target.format)
        {
            self.pipelines = Some(BackdropBlurPipelines::new(target));
            // Existing bind groups were built against the previous layout.
            self.targets = None;
        }
        let pipelines = self.pipelines.as_ref().unwrap();
        // Slot 0 stays zeroed for the final blit pass; slots 1..=blur_quads hold quad params.
        let required_slots = u32::try_from(blur_quads)
            .unwrap_or(u32::MAX - 1)
            .saturating_add(1);
        let needs_new_targets = self
            .targets
            .as_ref()
            .is_none_or(|targets| targets.frame.size() != size || targets.format != target.format);
        if needs_new_targets {
            self.targets = Some(BackdropBlurTargets::new(
                target,
                pipelines,
                size,
                required_slots,
            ));
        } else if let Some(targets) = self.targets.as_mut() {
            targets.ensure_capacity(target.device, pipelines, required_slots);
        }
        if let Some(targets) = self.targets.as_ref() {
            targets.next_slot.set(1);
        }
    }

    pub(crate) fn on_blur_free_frame(&mut self) {
        if self.targets.is_some() {
            self.blur_free_frames = self.blur_free_frames.saturating_add(1);
            if self.blur_free_frames >= BLUR_IDLE_RELEASE_FRAMES {
                self.release_targets();
            }
        } else {
            self.blur_free_frames = 0;
        }
    }

    /// Destroys and drops the full-viewport backdrop textures while keeping
    /// compiled pipelines cached for the next blurred overlay.
    ///
    /// Call only when the targets are guaranteed idle (after `BLUR_IDLE_RELEASE_FRAMES`
    /// blur-free frames or after polling the device on resize).
    pub(crate) fn release_targets(&mut self) {
        if let Some(targets) = self.targets.take() {
            let BackdropBlurTargets {
                frame,
                view,
                snapshot,
                snapshot_view,
                scratch,
                scratch_view,
                params_buffer,
                horizontal_bind_group,
                blur_bind_group,
                blit_bind_group,
                ..
            } = targets;
            drop((
                horizontal_bind_group,
                blur_bind_group,
                blit_bind_group,
                view,
                snapshot_view,
                scratch_view,
            ));
            frame.destroy();
            snapshot.destroy();
            scratch.destroy();
            params_buffer.destroy();
        }
        self.blur_free_frames = 0;
    }

    /// Drops the full-viewport backdrop targets without calling `.destroy()`
    /// eagerly, for recovery/unconfigure paths where prior work may still be
    /// in flight.
    pub(crate) fn drop_targets(&mut self) {
        self.targets = None;
        self.blur_free_frames = 0;
    }

    pub(crate) fn frame_view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|targets| &targets.view)
    }

    pub(crate) fn draw(
        &self,
        target: &FrameTarget,
        encoder: &mut wgpu::CommandEncoder,
        quad: &Quad,
        clip: &wgpu::BindGroup,
        clip_offset: u32,
    ) {
        let (Some(pipelines), Some(targets)) = (self.pipelines.as_ref(), self.targets.as_ref())
        else {
            return;
        };
        let size = targets.frame.size();
        let b = quad.bounds;
        let c = quad.content_mask.bounds;
        let mask = quad.content_mask;
        let margin = quad.background.backdrop_blur_radius() * 2.0 + 2.0;
        let left = (b.origin.x.0 - margin)
            .floor()
            .max(0.0)
            .min(size.width as f32) as u32;
        let top = (b.origin.y.0 - margin)
            .floor()
            .max(0.0)
            .min(size.height as f32) as u32;
        let right = (b.origin.x.0 + b.size.width.0 + margin)
            .ceil()
            .max(0.0)
            .min(size.width as f32) as u32;
        let bottom = (b.origin.y.0 + b.size.height.0 + margin)
            .ceil()
            .max(0.0)
            .min(size.height as f32) as u32;
        if right <= left || bottom <= top {
            return;
        }
        let origin = wgpu::Origin3d {
            x: left,
            y: top,
            z: 0,
        };
        let mut from = targets.frame.as_image_copy();
        from.origin = origin;
        let mut to = targets.snapshot.as_image_copy();
        to.origin = origin;
        encoder.copy_texture_to_texture(
            from,
            to,
            wgpu::Extent3d {
                width: right - left,
                height: bottom - top,
                depth_or_array_layers: 1,
            },
        );
        let params = Params {
            bounds: [b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0],
            clip: [c.origin.x.0, c.origin.y.0, c.size.width.0, c.size.height.0],
            corners: [
                quad.corner_radii.top_left.0,
                quad.corner_radii.top_right.0,
                quad.corner_radii.bottom_right.0,
                quad.corner_radii.bottom_left.0,
            ],
            fade_a: [
                mask.fade_top.0,
                mask.fade_bottom.0,
                mask.fade_height.0,
                mask.fade_bottom_height.0,
            ],
            fade_b: [
                mask.fade_left.0,
                mask.fade_right.0,
                mask.fade_left_height.0,
                mask.fade_right_height.0,
            ],
            blur: [quad.background.backdrop_blur_radius(), 0., 0., 0.],
        };
        let slot = targets.next_slot.get();
        targets.next_slot.set(slot.saturating_add(1));
        let (horizontal_overflow, blur_overflow, dynamic_offset) = if slot < targets.slot_capacity {
            let offset = slot * targets.param_stride;
            target.queue.write_buffer(
                &targets.params_buffer,
                u64::from(offset),
                bytemuck::bytes_of(&params),
            );
            (None, None, offset)
        } else {
            let buffer = target
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("backdrop parameters overflow"),
                    contents: bytemuck::bytes_of(&params),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let horizontal = create_bind_group(
                target.device,
                &pipelines.layout,
                &pipelines.sampler,
                &targets.snapshot_view,
                &targets.snapshot_view,
                &buffer,
                "backdrop horizontal overflow",
            );
            let blur = create_bind_group(
                target.device,
                &pipelines.layout,
                &pipelines.sampler,
                &targets.scratch_view,
                &targets.snapshot_view,
                &buffer,
                "backdrop blur overflow",
            );
            (Some(horizontal), Some(blur), 0)
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("backdrop horizontal pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.scratch_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipelines.horizontal);
            pass.set_bind_group(
                0,
                horizontal_overflow
                    .as_ref()
                    .unwrap_or(&targets.horizontal_bind_group),
                &[dynamic_offset],
            );
            pass.draw(0..4, 0..1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop blur pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipelines.pipeline);
        pass.set_bind_group(
            0,
            blur_overflow.as_ref().unwrap_or(&targets.blur_bind_group),
            &[dynamic_offset],
        );
        pass.set_bind_group(3, clip, &[clip_offset]);
        pass.draw(0..4, 0..1);
    }

    pub(crate) fn finish(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let (Some(pipelines), Some(targets)) = (self.pipelines.as_ref(), self.targets.as_ref())
        else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop frame blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipelines.blit);
        pass.set_bind_group(0, &targets.blit_bind_group, &[0]);
        pass.draw(0..4, 0..1);
    }
}
