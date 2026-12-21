//! Putting a finished scene in drawing order without moving its primitives
//! more than once or allocating, and scene helpers for tests: a finished scene
//! described as text, to compare two frames by, and forgetting the orderings
//! the bounds tree replays.

use crate::{
    DrawOrder, MonochromeSprite, PaintSurface, Path, PolychromeSprite, Quad, ScaledPixels, Scene,
    Shadow, SubpixelSprite, Underline,
};
use std::mem;

/// Consecutive low-usage [`Scene::clear`] calls required before shrinking
/// oversized scene or sort-scratch buffers.
const HIGH_WATER_LOW_USAGE_FRAMES: u32 = 120;

/// Element-count capacity threshold above which a buffer is eligible to shrink
/// when underutilized.
const HIGH_WATER_MAX_CAPACITY_ELEMENTS: usize = 4096;

/// Byte-size capacity threshold above which a buffer is eligible to shrink
/// when underutilized.
const HIGH_WATER_MAX_CAPACITY_BYTES: usize = 64 * 1024;

/// Lower bound on retained element capacity when shrinking small-element Vecs.
const HIGH_WATER_MIN_RETAINED_ELEMENTS: usize = 1024;

#[inline]
const fn shrink_threshold<T>() -> usize {
    let elem_size = mem::size_of::<T>();
    if elem_size == 0 {
        return HIGH_WATER_MAX_CAPACITY_ELEMENTS;
    }
    let by_bytes = HIGH_WATER_MAX_CAPACITY_BYTES / elem_size;
    if by_bytes < HIGH_WATER_MAX_CAPACITY_ELEMENTS {
        if by_bytes < 256 { 256 } else { by_bytes }
    } else {
        HIGH_WATER_MAX_CAPACITY_ELEMENTS
    }
}

#[inline]
const fn min_retained_capacity<T>() -> usize {
    let threshold = shrink_threshold::<T>();
    if threshold < HIGH_WATER_MIN_RETAINED_ELEMENTS {
        threshold
    } else {
        HIGH_WATER_MIN_RETAINED_ELEMENTS
    }
}

/// High-water decay state for a single buffer or paired (scene, scratch) buffer.
#[derive(Default)]
struct HighWater {
    low_usage_frames: u32,
    recent_peak: usize,
}

impl HighWater {
    #[inline]
    fn clear_and_maybe_shrink<T>(&mut self, vec: &mut Vec<T>) {
        let usage = vec.len();
        self.clear_and_maybe_shrink_with_usage(vec, usage);
    }

    #[inline]
    fn clear_and_maybe_shrink_with_usage<T>(&mut self, vec: &mut Vec<T>, usage: usize) {
        vec.clear();
        let cap = vec.capacity();
        if cap <= shrink_threshold::<T>() {
            self.low_usage_frames = 0;
            self.recent_peak = 0;
            return;
        }
        if usage < cap / 4 {
            self.recent_peak = self.recent_peak.max(usage);
            self.low_usage_frames = self.low_usage_frames.saturating_add(1);
            if self.low_usage_frames >= HIGH_WATER_LOW_USAGE_FRAMES {
                let target = self
                    .recent_peak
                    .saturating_mul(2)
                    .max(min_retained_capacity::<T>());
                vec.shrink_to(target);
                self.low_usage_frames = 0;
                self.recent_peak = 0;
            }
        } else {
            self.low_usage_frames = 0;
            self.recent_peak = 0;
        }
    }

    #[inline]
    fn clear_pair_and_maybe_shrink<T>(&mut self, primary: &mut Vec<T>, scratch: &mut Vec<T>) {
        let len = primary.len();
        primary.clear();
        scratch.clear();
        let primary_cap = primary.capacity();
        let scratch_cap = scratch.capacity();
        let max_cap = primary_cap.max(scratch_cap);
        let threshold = shrink_threshold::<T>();
        if max_cap <= threshold {
            self.low_usage_frames = 0;
            self.recent_peak = 0;
            return;
        }
        if len < max_cap / 4 {
            self.recent_peak = self.recent_peak.max(len);
            self.low_usage_frames = self.low_usage_frames.saturating_add(1);
            if self.low_usage_frames >= HIGH_WATER_LOW_USAGE_FRAMES {
                let target = self
                    .recent_peak
                    .saturating_mul(2)
                    .max(min_retained_capacity::<T>());
                if primary_cap > threshold && self.recent_peak < primary_cap / 4 {
                    primary.shrink_to(target);
                }
                if scratch_cap > threshold && self.recent_peak < scratch_cap / 4 {
                    scratch.shrink_to(target);
                }
                self.low_usage_frames = 0;
                self.recent_peak = 0;
            }
        } else {
            self.low_usage_frames = 0;
            self.recent_peak = 0;
        }
    }
}

#[derive(Default)]
struct PermutationHighWater {
    order: HighWater,
    counts: HighWater,
    keys: HighWater,
    wide_keys: HighWater,
}

#[derive(Default)]
struct SceneHighWater {
    paint_operations: HighWater,
    shadows: HighWater,
    quads: HighWater,
    paths: HighWater,
    underlines: HighWater,
    monochrome_sprites: HighWater,
    subpixel_sprites: HighWater,
    polychrome_sprites: HighWater,
    surfaces: HighWater,
    permutation: PermutationHighWater,
}

/// Room to sort a scene's primitives in, kept from one frame to the next so
/// that a frame does not allocate megabytes to put what it drew in order.
#[derive(Default)]
pub(crate) struct SortScratch {
    permutation: Permutation,
    shadows: Vec<Shadow>,
    quads: Vec<Quad>,
    paths: Vec<Path<ScaledPixels>>,
    underlines: Vec<Underline>,
    monochrome_sprites: Vec<MonochromeSprite>,
    subpixel_sprites: Vec<SubpixelSprite>,
    polychrome_sprites: Vec<PolychromeSprite>,
    surfaces: Vec<PaintSurface>,
    high_water: SceneHighWater,
}

/// The order to gather a kind of primitive in, and what working it out takes.
#[derive(Default)]
struct Permutation {
    /// The index of the primitive to put at each place.
    order: Vec<u32>,
    /// For each draw order, how many primitives have it, and then where the
    /// next of them goes.
    counts: Vec<u32>,
    /// Draw orders packed with indices, when they are too spread out to count.
    keys: Vec<u64>,
    /// Sprites' draw orders, textures and tiles packed with indices.
    wide_keys: Vec<u128>,
    /// Peak lengths reached during the current frame before [`Scene::clear`].
    frame_peak_order: usize,
    frame_peak_counts: usize,
    frame_peak_keys: usize,
    frame_peak_wide_keys: usize,
}

impl Permutation {
    #[inline]
    fn clear_and_maybe_shrink(&mut self, hw: &mut PermutationHighWater) {
        let order_usage = mem::take(&mut self.frame_peak_order).max(self.order.len());
        let counts_usage = mem::take(&mut self.frame_peak_counts).max(self.counts.len());
        let keys_usage = mem::take(&mut self.frame_peak_keys).max(self.keys.len());
        let wide_keys_usage = mem::take(&mut self.frame_peak_wide_keys).max(self.wide_keys.len());
        hw.order
            .clear_and_maybe_shrink_with_usage(&mut self.order, order_usage);
        hw.counts
            .clear_and_maybe_shrink_with_usage(&mut self.counts, counts_usage);
        hw.keys
            .clear_and_maybe_shrink_with_usage(&mut self.keys, keys_usage);
        hw.wide_keys
            .clear_and_maybe_shrink_with_usage(&mut self.wide_keys, wide_keys_usage);
    }
}

/// How much wider than the number of primitives their draw orders may spread
/// before [`sort_by_draw_order`] sorts them rather than counting them, so that
/// the counts are never much longer than the primitives.
const MAX_ORDERS_PER_PRIMITIVE: usize = 4;

/// Puts `items` in draw order, keeping the order they came in among those of
/// one draw order, as a stable sort does.
///
/// A primitive's draw order is one past the greatest among the primitives
/// before it that it overlaps, or its layer's, so a scene of thousands of
/// primitives has a few dozen of them. They are counted rather than compared:
/// one pass counts how many primitives have each order, the next puts each
/// where its order's run is up to. Orders spread wider than
/// [`MAX_ORDERS_PER_PRIMITIVE`] allows are sorted as packed keys instead. A
/// scene with no primitive out of order is left as it is.
fn sort_by_draw_order<T: Clone>(
    items: &mut Vec<T>,
    permutation: &mut Permutation,
    gathered: &mut Vec<T>,
    draw_order: impl Fn(&T) -> DrawOrder,
) {
    if items.len() < 2 {
        return;
    }
    let mut max = 0;
    let mut sorted = true;
    let mut previous = 0;
    for item in items.iter() {
        let order = draw_order(item);
        sorted &= order >= previous;
        previous = order;
        max = max.max(order);
    }
    if sorted {
        return;
    }
    let Permutation {
        order,
        counts,
        keys,
        frame_peak_order,
        frame_peak_counts,
        frame_peak_keys,
        ..
    } = permutation;
    if max as usize > items.len() * MAX_ORDERS_PER_PRIMITIVE {
        keys.clear();
        keys.extend(
            items
                .iter()
                .enumerate()
                .map(|(index, item)| (u64::from(draw_order(item)) << 32) | index as u64),
        );
        *frame_peak_keys = (*frame_peak_keys).max(keys.len());
        keys.sort_unstable();
        order.clear();
        order.extend(keys.iter().map(|&key| key as u32));
        *frame_peak_order = (*frame_peak_order).max(order.len());
    } else {
        counts.clear();
        counts.resize(max as usize + 1, 0);
        *frame_peak_counts = (*frame_peak_counts).max(counts.len());
        for item in items.iter() {
            counts[draw_order(item) as usize] += 1;
        }
        let mut start = 0;
        for count in counts.iter_mut() {
            let primitives = *count;
            *count = start;
            start += primitives;
        }
        order.clear();
        order.resize(items.len(), 0);
        *frame_peak_order = (*frame_peak_order).max(order.len());
        for (index, item) in items.iter().enumerate() {
            let next = &mut counts[draw_order(item) as usize];
            order[*next as usize] = index as u32;
            *next += 1;
        }
    }
    gather(items, order, gathered);
}

/// Puts sprites in draw order, those of one draw order grouped by the atlas
/// texture they come from and then by tile, keeping the order they came in
/// among sprites of one tile, as a stable sort does.
///
/// The draw order, texture, tile and index of each sprite are packed into one
/// integer, so the sort compares integers lying next to each other rather
/// than reaching into a sprite for its key on every comparison. Sprites
/// already in that order are left as they are.
fn sort_sprites<T: Clone>(
    items: &mut Vec<T>,
    permutation: &mut Permutation,
    gathered: &mut Vec<T>,
    key: impl Fn(&T) -> (DrawOrder, u32, u32),
) {
    if items.len() < 2 {
        return;
    }
    let Permutation {
        order,
        wide_keys,
        frame_peak_order,
        frame_peak_wide_keys,
        ..
    } = permutation;
    wide_keys.clear();
    wide_keys.extend(items.iter().enumerate().map(|(index, item)| {
        let (draw_order, texture, tile) = key(item);
        (u128::from(draw_order) << 96)
            | (u128::from(texture) << 64)
            | (u128::from(tile) << 32)
            | index as u128
    }));
    *frame_peak_wide_keys = (*frame_peak_wide_keys).max(wide_keys.len());
    if wide_keys.is_sorted() {
        return;
    }
    wide_keys.sort_unstable();
    order.clear();
    order.extend(wide_keys.iter().map(|&key| key as u32));
    *frame_peak_order = (*frame_peak_order).max(order.len());
    gather(items, order, gathered);
}

/// Puts the item at `order[i]` at place `i`.
///
/// Sorting indices and then gathering once moves each item a single time,
/// where sorting the items themselves moves them as often as the sort needs
/// to compare them — and these items are 112 to 168 bytes each.
fn gather<T: Clone>(items: &mut Vec<T>, order: &[u32], gathered: &mut Vec<T>) {
    gathered.clear();
    gathered.extend(order.iter().map(|&index| items[index as usize].clone()));
    mem::swap(items, gathered);
}

impl Scene {
    /// Forgets the orderings recorded for replaying, so the next frame orders
    /// every primitive from scratch.
    #[cfg(test)]
    pub(crate) fn forget_orderings(&mut self) {
        self.primitive_bounds.forget();
    }

    /// Everything this finished scene draws, in drawing order, as text two
    /// scenes can be compared by: each primitive with its bounds, clip, colours
    /// and ordering, and each layer's bounds. Atlas tiles are left out, since
    /// two windows need not place the same glyph in the same tile.
    #[cfg(test)]
    pub(crate) fn describe(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for operation in &self.paint_operations {
            match operation {
                crate::PaintOperation::StartLayer(bounds) => {
                    lines.push(format!("layer {bounds:?}"))
                }
                crate::PaintOperation::EndLayer => lines.push("end layer".into()),
                crate::PaintOperation::FastRoundedClip(clip) => {
                    lines.push(format!("rounded clip {clip:?}"))
                }
                crate::PaintOperation::Primitive(..) => {}
            }
        }
        lines.extend(self.shadows.iter().map(|shadow| format!("{shadow:?}")));
        lines.extend(self.quads.iter().map(|quad| format!("{quad:?}")));
        lines.extend(
            self.underlines
                .iter()
                .map(|underline| format!("{underline:?}")),
        );
        lines.extend(self.monochrome_sprites.iter().map(|sprite| {
            format!(
                "monochrome sprite {} {:?} {:?} {:?}",
                sprite.order, sprite.bounds, sprite.content_mask, sprite.color
            )
        }));
        lines.extend(self.subpixel_sprites.iter().map(|sprite| {
            format!(
                "subpixel sprite {} {:?} {:?} {:?}",
                sprite.order, sprite.bounds, sprite.content_mask, sprite.color
            )
        }));
        lines.extend(self.polychrome_sprites.iter().map(|sprite| {
            format!(
                "polychrome sprite {} {:?} {:?}",
                sprite.order, sprite.bounds, sprite.content_mask
            )
        }));
        lines.extend(
            self.paths
                .iter()
                .map(|path| format!("path {} {:?}", path.order, path.bounds)),
        );
        lines
    }
}

/// Clears `scene`'s primitive buffers and [`SortScratch`], shrinking buffers
/// that have stayed far below their high-water capacity for
/// [`HIGH_WATER_LOW_USAGE_FRAMES`] consecutive clears.
#[inline]
pub(crate) fn clear_primitives_and_shrink(scene: &mut Scene) {
    let scratch = &mut scene.sort_scratch;
    let hw = &mut scratch.high_water;
    hw.paint_operations
        .clear_and_maybe_shrink(&mut scene.paint_operations);
    hw.shadows
        .clear_pair_and_maybe_shrink(&mut scene.shadows, &mut scratch.shadows);
    hw.quads
        .clear_pair_and_maybe_shrink(&mut scene.quads, &mut scratch.quads);
    hw.paths
        .clear_pair_and_maybe_shrink(&mut scene.paths, &mut scratch.paths);
    hw.underlines
        .clear_pair_and_maybe_shrink(&mut scene.underlines, &mut scratch.underlines);
    hw.monochrome_sprites.clear_pair_and_maybe_shrink(
        &mut scene.monochrome_sprites,
        &mut scratch.monochrome_sprites,
    );
    hw.subpixel_sprites.clear_pair_and_maybe_shrink(
        &mut scene.subpixel_sprites,
        &mut scratch.subpixel_sprites,
    );
    hw.polychrome_sprites.clear_pair_and_maybe_shrink(
        &mut scene.polychrome_sprites,
        &mut scratch.polychrome_sprites,
    );
    hw.surfaces
        .clear_pair_and_maybe_shrink(&mut scene.surfaces, &mut scratch.surfaces);
    scratch
        .permutation
        .clear_and_maybe_shrink(&mut hw.permutation);
}

/// What [`Scene::finish`] does: puts every primitive in drawing order.
/// Sprites of one order are grouped by the atlas texture they come from:
/// a batch draws from one texture, and tile ids, which each texture
/// numbers from zero, would interleave them.
#[inline]
pub(crate) fn sort_in_drawing_order(scene: &mut Scene) {
    crate::fast::rounded_clip_scene::compile(scene);
    let scratch = &mut scene.sort_scratch;
    macro_rules! sort {
        ($field:ident, $order:expr) => {
            sort_by_draw_order(
                &mut scene.$field,
                &mut scratch.permutation,
                &mut scratch.$field,
                $order,
            )
        };
    }
    macro_rules! sort_sprites {
        ($field:ident) => {
            sort_sprites(
                &mut scene.$field,
                &mut scratch.permutation,
                &mut scratch.$field,
                |sprite| {
                    (
                        sprite.order,
                        sprite.tile.texture_id.index,
                        sprite.tile.tile_id.0,
                    )
                },
            )
        };
    }
    sort!(shadows, |shadow: &Shadow| shadow.order);
    sort!(quads, |quad: &Quad| quad.order);
    sort!(paths, |path: &Path<ScaledPixels>| path.order);
    sort!(underlines, |underline: &Underline| underline.order);
    sort_sprites!(monochrome_sprites);
    sort_sprites!(subpixel_sprites);
    sort_sprites!(polychrome_sprites);
    sort!(surfaces, |surface: &PaintSurface| surface.order);
}

#[cfg(test)]
mod tests {
    use super::{MAX_ORDERS_PER_PRIMITIVE, Permutation, sort_by_draw_order, sort_sprites};
    use crate::DrawOrder;
    use rand::{Rng as _, SeedableRng as _, rngs::StdRng};

    /// A primitive as the sorts see it, and where it was before them.
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Item {
        order: DrawOrder,
        texture: u32,
        tile: u32,
        painted: usize,
    }

    /// Random primitives with draw orders below `orders`, from few textures
    /// and tiles so that many share them.
    fn items(rng: &mut StdRng, len: usize, orders: DrawOrder) -> Vec<Item> {
        (0..len)
            .map(|painted| Item {
                order: rng.random_range(0..orders),
                texture: rng.random_range(0..3),
                tile: rng.random_range(0..8),
                painted,
            })
            .collect()
    }

    /// Lengths and order spreads covering no items, one, orders already in
    /// order, orders counted, and orders spread too wide to count.
    fn cases(rng: &mut StdRng) -> Vec<Vec<Item>> {
        let mut cases = vec![Vec::new(), items(rng, 1, 5)];
        for _ in 0..200 {
            let len = rng.random_range(2..300);
            let spread = match rng.random_range(0..4) {
                0 => 1,
                1 => rng.random_range(2..30),
                2 => (len * MAX_ORDERS_PER_PRIMITIVE + 1) as DrawOrder,
                _ => rng.random_range(len * MAX_ORDERS_PER_PRIMITIVE + 2..100_000) as DrawOrder,
            };
            let mut case = items(rng, len, spread);
            // The greatest order is the one that decides how they are sorted.
            let greatest = rng.random_range(0..len);
            case[greatest].order = spread - 1;
            if rng.random_ratio(1, 5) {
                case.sort_by_key(|item| item.order);
            }
            cases.push(case);
        }
        cases
    }

    #[test]
    fn draw_order_sort_is_a_stable_sort_by_draw_order() {
        let mut rng = StdRng::seed_from_u64(7);
        let mut permutation = Permutation::default();
        let mut gathered = Vec::new();
        for case in cases(&mut rng) {
            let mut expected = case.clone();
            expected.sort_by_key(|item| item.order);
            let mut sorted = case.clone();
            sort_by_draw_order(&mut sorted, &mut permutation, &mut gathered, |item| {
                item.order
            });
            assert_eq!(sorted, expected, "sorting {case:?}");
        }
    }

    #[test]
    fn draw_order_sort_counts_orders_unless_they_spread_too_wide() {
        let mut rng = StdRng::seed_from_u64(13);
        let mut gathered = Vec::new();
        let (mut counted, mut packed) = (0, 0);
        for mut case in cases(&mut rng) {
            let mut permutation = Permutation::default();
            let in_order = case.is_sorted_by_key(|item| item.order);
            let greatest = case.iter().map(|item| item.order).max().unwrap_or(0) as usize;
            sort_by_draw_order(&mut case, &mut permutation, &mut gathered, |item| {
                item.order
            });
            let (counts, keys) = (permutation.counts.len(), permutation.keys.len());
            if in_order {
                assert_eq!((counts, keys), (0, 0), "sorting what is in order");
            } else if greatest > case.len() * MAX_ORDERS_PER_PRIMITIVE {
                assert_eq!((counts, keys), (0, case.len()), "orders up to {greatest}");
                packed += 1;
            } else {
                assert_eq!((counts, keys), (greatest + 1, 0), "orders up to {greatest}");
                counted += 1;
            }
        }
        assert!(
            counted > 0 && packed > 0,
            "{counted} counted, {packed} packed"
        );
    }

    #[test]
    fn draw_order_sort_counts_orders_up_to_the_widest_spread_it_allows() {
        let mut permutation = Permutation::default();
        let mut gathered = Vec::new();
        let item = |order, painted| Item {
            order,
            texture: 0,
            tile: 0,
            painted,
        };
        let widest = (2 * MAX_ORDERS_PER_PRIMITIVE) as DrawOrder;
        let mut sorted = vec![item(widest, 0), item(0, 1)];
        sort_by_draw_order(&mut sorted, &mut permutation, &mut gathered, |item| {
            item.order
        });
        assert_eq!(sorted, [item(0, 1), item(widest, 0)]);
        assert_eq!(permutation.counts.len(), widest as usize + 1);

        let mut sorted = vec![item(widest + 1, 0), item(0, 1)];
        sort_by_draw_order(&mut sorted, &mut permutation, &mut gathered, |item| {
            item.order
        });
        assert_eq!(sorted, [item(0, 1), item(widest + 1, 0)]);
        assert_eq!(permutation.keys.len(), 2);
    }

    #[test]
    fn sprite_sort_is_a_stable_sort_by_order_texture_and_tile() {
        let mut rng = StdRng::seed_from_u64(11);
        let mut permutation = Permutation::default();
        let mut gathered = Vec::new();
        for case in cases(&mut rng) {
            let mut expected = case.clone();
            expected.sort_by_key(|item| (item.order, item.texture, item.tile));
            let mut sorted = case.clone();
            sort_sprites(&mut sorted, &mut permutation, &mut gathered, |item| {
                (item.order, item.texture, item.tile)
            });
            assert_eq!(sorted, expected, "sorting {case:?}");
            sort_sprites(&mut sorted, &mut permutation, &mut gathered, |item| {
                (item.order, item.texture, item.tile)
            });
            assert_eq!(sorted, expected, "sorting {case:?} again");
        }
    }

    #[test]
    fn sprite_sort_keeps_every_bit_of_its_keys() {
        let mut permutation = Permutation::default();
        let mut gathered = Vec::new();
        let item = |order, texture, tile, painted| Item {
            order,
            texture,
            tile,
            painted,
        };
        let mut sorted = vec![
            item(u32::MAX, 0, 0, 0),
            item(0, u32::MAX, 0, 1),
            item(0, 0, u32::MAX, 2),
            item(0, 0, 0, 3),
        ];
        sort_sprites(&mut sorted, &mut permutation, &mut gathered, |item| {
            (item.order, item.texture, item.tile)
        });
        let painted: Vec<usize> = sorted.iter().map(|item| item.painted).collect();
        assert_eq!(painted, [3, 2, 1, 0]);
    }

    #[test]
    fn scene_and_sort_scratch_shrink_after_low_usage_frames() {
        use super::HIGH_WATER_LOW_USAGE_FRAMES;
        use crate::{Bounds, ContentMask, Quad, ScaledPixels, Scene, point, size};

        let make_quad = |x: f32| {
            let bounds = Bounds {
                origin: point(ScaledPixels(x), ScaledPixels(0.)),
                size: size(ScaledPixels(10.), ScaledPixels(10.)),
            };
            Quad {
                bounds,
                content_mask: ContentMask { bounds },
                ..Default::default()
            }
        };

        let mut scene = Scene::default();
        // Spike with 5000 unsorted quads (interleaving overlapping + non-overlapping).
        for i in 0..5000usize {
            let x = if i % 2 == 0 { 0. } else { (i as f32) * 12. };
            scene.insert_primitive(make_quad(x));
        }
        scene.finish();
        let peak_quads_cap = scene.quads.capacity();
        let peak_scratch_quads_cap = scene.sort_scratch.quads.capacity();
        let min_peak_quads_cap = peak_quads_cap.min(peak_scratch_quads_cap);
        let peak_ops_cap = scene.paint_operations.capacity();
        let peak_order_cap = scene.sort_scratch.permutation.order.capacity();
        assert!(min_peak_quads_cap >= 5000);
        assert!(peak_ops_cap >= 5000);
        assert!(peak_order_cap >= 5000);
        scene.clear();

        // 119 consecutive low-usage frames do not shrink yet.
        for _ in 0..(HIGH_WATER_LOW_USAGE_FRAMES - 1) {
            for i in 0..10usize {
                let x = if i % 2 == 0 { 0. } else { (i as f32) * 12. };
                scene.insert_primitive(make_quad(x));
            }
            scene.finish();
            scene.clear();
        }
        // `gather` swaps `scene.quads` and `sort_scratch.quads` each frame, so
        // check both stay at or above the smaller peak capacity until frame 120.
        assert!(scene.quads.capacity() >= min_peak_quads_cap);
        assert!(scene.sort_scratch.quads.capacity() >= min_peak_quads_cap);
        assert_eq!(scene.paint_operations.capacity(), peak_ops_cap);
        assert_eq!(
            scene.sort_scratch.permutation.order.capacity(),
            peak_order_cap
        );

        // The 120th consecutive low-usage clear shrinks scene & scratch buffers.
        for i in 0..10usize {
            let x = if i % 2 == 0 { 0. } else { (i as f32) * 12. };
            scene.insert_primitive(make_quad(x));
        }
        scene.finish();
        scene.clear();

        assert!(scene.quads.capacity() < min_peak_quads_cap);
        assert!(scene.sort_scratch.quads.capacity() < min_peak_quads_cap);
        assert!(scene.paint_operations.capacity() < peak_ops_cap);
        assert!(scene.sort_scratch.permutation.order.capacity() < peak_order_cap);
    }
}
