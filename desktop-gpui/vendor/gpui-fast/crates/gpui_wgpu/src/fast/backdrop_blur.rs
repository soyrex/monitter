//! Snapshot and filter the already-painted frame at backdrop blur barriers.
use crate::fast::frame::FrameTarget;
use bytemuck::Zeroable;
use gpui::Quad;
use wgpu::util::DeviceExt;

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

pub(crate) struct BackdropBlur {
    pub(crate) frame: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    snapshot: wgpu::Texture,
    snapshot_view: wgpu::TextureView,
    scratch_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    horizontal: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
}

impl BackdropBlur {
    pub(crate) fn new(target: &FrameTarget, size: wgpu::Extent3d) -> Self {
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
                        has_dynamic_offset: false,
                        min_binding_size: None,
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
            frame,
            view,
            snapshot,
            snapshot_view,
            scratch_view,
            sampler,
            layout,
            pipeline: blur,
            horizontal,
            blit,
        }
    }

    fn binding(
        &self,
        target: &FrameTarget,
        view: &wgpu::TextureView,
        original: &wgpu::TextureView,
        params: Params,
    ) -> wgpu::BindGroup {
        let buffer = target
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("backdrop parameters"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        target.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop binding"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(original),
                },
            ],
        })
    }

    pub(crate) fn draw(
        &self,
        target: &FrameTarget,
        encoder: &mut wgpu::CommandEncoder,
        quad: &Quad,
        clip: &wgpu::BindGroup,
        clip_offset: u32,
    ) {
        let size = self.frame.size();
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
        let mut from = self.frame.as_image_copy();
        from.origin = origin;
        let mut to = self.snapshot.as_image_copy();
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
        let horizontal = self.binding(target, &self.snapshot_view, &self.snapshot_view, params);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("backdrop horizontal pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.scratch_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.horizontal);
            pass.set_bind_group(0, &horizontal, &[]);
            pass.draw(0..4, 0..1);
        }
        let binding = self.binding(target, &self.scratch_view, &self.snapshot_view, params);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop blur pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &binding, &[]);
        pass.set_bind_group(3, clip, &[clip_offset]);
        pass.draw(0..4, 0..1);
    }

    pub(crate) fn finish(
        &self,
        target: &FrameTarget,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) {
        let binding = self.binding(target, &self.view, &self.snapshot_view, Params::zeroed());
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
        pass.set_pipeline(&self.blit);
        pass.set_bind_group(0, &binding, &[]);
        pass.draw(0..4, 0..1);
    }
}
