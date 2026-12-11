//! One delayed frame callback per window for decorative working indicators.
use gpui_kit::{App, EntityId, Global, Window, WindowId};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
    time::Duration,
};

const INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);

#[derive(Default)]
struct FrameQueue<K, V>(HashMap<K, Weak<RefCell<HashSet<V>>>>);
impl<K: Eq + std::hash::Hash, V: Eq + std::hash::Hash> FrameQueue<K, V> {
    /// A returned batch is owned only by the timer/frame callback, never by
    /// the registry. Closing a window drops that callback and its requests.
    fn enqueue(&mut self, window: K, view: V) -> Option<Rc<RefCell<HashSet<V>>>> {
        if let Some(batch) = self.0.get(&window).and_then(Weak::upgrade) {
            batch.borrow_mut().insert(view);
            return None;
        }
        self.0.retain(|_, pending| pending.strong_count() != 0);
        let batch = Rc::new(RefCell::new(HashSet::from([view])));
        self.0.insert(window, Rc::downgrade(&batch));
        Some(batch)
    }
}

#[derive(Default)]
struct WorkingFrames(FrameQueue<WindowId, EntityId>);
impl Global for WorkingFrames {}

pub(super) fn request(window: &mut Window, cx: &mut App, view: EntityId) {
    if !window.is_visible() {
        return;
    }
    if cx.try_global::<WorkingFrames>().is_none() {
        cx.set_global(WorkingFrames(FrameQueue(HashMap::new())));
    }
    let id = window.window_handle().window_id();
    let Some(batch) = cx.global_mut::<WorkingFrames>().0.enqueue(id, view) else { return; };
    window.spawn(cx, async move |cx| {
        cx.background_executor().timer(INTERVAL).await;
        // Dirty logo views only inside a display callback, not in the timer
        // handler: input arriving in between must not force a synchronous draw.
        cx.on_next_frame(move |window, cx| {
            let views = batch.take();
            // Remove this batch before its views render and request another.
            let WorkingFrames(queue) = cx.global_mut::<WorkingFrames>();
            queue.0.remove(&id);
            if window.is_visible() && !cx.reduce_motion() && crate::native_motion::motion_allowed() {
                for view in views {
                    cx.notify(view);
                }
            }
        });
    }).detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_logos_share_one_batch_and_windows_are_independent() {
        let mut clock = FrameQueue::default();
        let batch = clock.enqueue(1, 10).unwrap();
        for view in [10, 11, 12, 13] {
            assert!(clock.enqueue(1, view).is_none());
        }
        let other = clock.enqueue(2, 20).unwrap();
        assert_eq!(batch.take(), HashSet::from([10, 11, 12, 13]));
        assert_eq!(other.take(), HashSet::from([20]));
        drop(batch);
        assert!(clock.enqueue(1, 12).is_some());
    }

    #[test]
    fn closed_windows_do_not_accumulate_pending_batches() {
        let mut clock = FrameQueue::default();
        for id in 0..100 {
            drop(clock.enqueue(id, id).unwrap());
            assert_eq!(clock.0.len(), 1);
        }
    }
}

#[cfg(all(test, feature = "visual-export"))]
mod gpui_tests {
    use super::*;
    use gpui_kit::{AppContext as _, Context, IntoElement, Render, TestAppContext, div, px, size};

    struct Fixture;
    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn four_requests_schedule_one_display_callback(cx: &mut TestAppContext) {
        let window = cx.open_window(size(px(100.), px(100.)), |_, _| Fixture);
        let views: Vec<_> = (0..4).map(|_| cx.new(|_| Fixture)).collect();
        window.update(cx, |_, window, cx| {
            assert!(window.is_visible());
            for view in &views { request(window, cx, view.entity_id()); }
        }).unwrap();
        cx.run_until_parked();
        let frame = window.update(cx, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
        assert_eq!(frame, 0, "wakeups use the shared delayed tick");
        cx.executor().advance_clock(INTERVAL + Duration::from_millis(5));
        cx.run_until_parked();
        let frame = window.update(cx, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
        assert_eq!(frame, 1, "four logos must share one display callback");
        cx.executor().advance_clock(INTERVAL + Duration::from_millis(5));
        cx.run_until_parked();
        let frame = window.update(cx, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
        assert_eq!(frame, 0, "the clock must stop when no logo asks for another tick");
    }
}
