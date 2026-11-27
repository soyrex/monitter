#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Started,
    Moved,
}

#[derive(Default)]
pub struct ScrollGesture {
    active: bool,
    axes: u8,
    stopped_axes: u8,
    ended_at_frame: bool,
}

impl ScrollGesture {
    pub fn delta_phase(&mut self, finger: bool) -> Phase {
        if !finger {
            return Phase::Moved;
        }
        if self.active {
            Phase::Moved
        } else {
            self.active = true;
            Phase::Started
        }
    }

    pub fn axis_moved(&mut self, horizontal: bool) {
        let bit = if horizontal { 2 } else { 1 };
        self.axes |= bit;
        self.stopped_axes &= !bit;
        self.ended_at_frame = self.axes != 0 && self.stopped_axes & self.axes == self.axes;
    }

    pub fn axis_stopped(&mut self, horizontal: bool) {
        let bit = if horizontal { 2 } else { 1 };
        if self.axes & bit != 0 {
            self.stopped_axes |= bit;
            self.ended_at_frame = self.stopped_axes & self.axes == self.axes;
        }
    }

    pub fn finish_frame(&mut self) -> bool {
        if self.ended_at_frame {
            self.reset();
            true
        } else {
            false
        }
    }

    pub fn cancel(&mut self) -> bool {
        let was_active = self.active;
        self.reset();
        was_active
    }

    fn reset(&mut self) {
        self.active = false;
        self.axes = 0;
        self.stopped_axes = 0;
        self.ended_at_frame = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{Phase, ScrollGesture};

    #[test]
    fn only_finger_deltas_start_a_stream() {
        let mut gesture = ScrollGesture::default();
        assert_eq!(gesture.delta_phase(false), Phase::Moved);
        assert!(!gesture.finish_frame());
        assert_eq!(gesture.delta_phase(true), Phase::Started);
        assert_eq!(gesture.delta_phase(true), Phase::Moved);
    }

    #[test]
    fn waits_for_every_moving_axis_to_stop() {
        let mut gesture = ScrollGesture::default();
        assert_eq!(gesture.delta_phase(true), Phase::Started);
        gesture.axis_moved(false);
        gesture.axis_moved(true);
        gesture.axis_stopped(false);
        assert!(!gesture.finish_frame());
        assert_eq!(gesture.delta_phase(true), Phase::Moved);
        gesture.axis_stopped(true);
        assert!(gesture.finish_frame());
        assert_eq!(gesture.delta_phase(true), Phase::Started);
    }

    #[test]
    fn stop_in_the_first_frame_follows_its_started_delta() {
        let mut gesture = ScrollGesture::default();
        gesture.axis_moved(false);
        gesture.axis_stopped(false);
        assert_eq!(gesture.delta_phase(true), Phase::Started);
        assert!(gesture.finish_frame());
        assert_eq!(gesture.delta_phase(true), Phase::Started);
    }

    #[test]
    fn movement_after_one_axis_stops_cancels_the_pending_end() {
        let mut gesture = ScrollGesture::default();
        assert_eq!(gesture.delta_phase(true), Phase::Started);
        gesture.axis_moved(false);
        gesture.axis_stopped(false);
        gesture.axis_moved(true);
        assert!(!gesture.finish_frame());
        assert_eq!(gesture.delta_phase(true), Phase::Moved);
        gesture.axis_stopped(true);
        gesture.axis_stopped(false);
        assert!(gesture.finish_frame());
    }

    #[test]
    fn cancel_resets_the_stream() {
        let mut gesture = ScrollGesture::default();
        assert_eq!(gesture.delta_phase(true), Phase::Started);
        assert!(gesture.cancel());
        assert!(!gesture.cancel());
        assert_eq!(gesture.delta_phase(true), Phase::Started);
    }
}
