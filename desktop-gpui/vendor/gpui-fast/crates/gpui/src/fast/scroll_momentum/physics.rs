use std::time::{Duration, Instant};

// Let a normal flick coast for roughly two seconds, with room for a faster
// throw. Finger movement stays direct; these limits apply only after release.
const FRICTION: f32 = 2.0;
pub(crate) const MIN_SPEED: f32 = 20.0;
const MAX_SPEED: f32 = 6000.0;
pub(crate) const MAX_DURATION: f32 = 3.0;

#[derive(Default)]
pub(crate) struct Momentum {
    pub(crate) generation: u64,
    tracking: bool,
    velocity: f32,
    sample: Option<Instant>,
}

impl Momentum {
    pub(crate) fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.tracking = false;
        self.velocity = 0.;
        self.sample = None;
    }

    pub(crate) fn start(&mut self, delta: f32, now: Instant) {
        self.cancel();
        self.tracking = true;
        self.velocity = (delta / 0.016).clamp(-MAX_SPEED, MAX_SPEED);
        self.sample = Some(now);
    }

    pub(crate) fn moved(&mut self, delta: f32, now: Instant) {
        if !self.tracking {
            self.cancel();
            return;
        }
        // Wayland sends a zero-distance axis packet immediately before stop.
        // It is a release marker, not a new velocity sample. In particular,
        // +0.0 has a positive sign and must not erase a negative velocity.
        if delta == 0. {
            return;
        }
        let dt = self
            .sample
            .map_or(0.016, |t| now.duration_since(t).as_secs_f32())
            .clamp(0.004, 0.08);
        let sample = (delta / dt).clamp(-MAX_SPEED, MAX_SPEED);
        self.velocity = if sample.signum() != self.velocity.signum() {
            sample
        } else {
            0.5 * self.velocity + 0.5 * sample
        };
        self.sample = Some(now);
    }

    pub(crate) fn end(&mut self, now: Instant, reduce_motion: bool) -> Option<f32> {
        if !self.tracking {
            self.cancel();
            return None;
        }
        self.tracking = false;
        let gap = now.duration_since(self.sample?).as_secs_f32();
        let velocity = self.velocity * (-FRICTION * gap).exp();
        (gap <= Duration::from_millis(80).as_secs_f32()
            && velocity.abs() >= MIN_SPEED
            && !reduce_motion)
            .then_some(velocity)
    }
}

pub(crate) fn step(velocity: f32, dt: f32) -> (f32, f32) {
    let decay = (-FRICTION * dt).exp();
    (velocity * (1. - decay) / FRICTION, velocity * decay)
}

#[cfg(test)]
mod tests {
    use super::{FRICTION, MAX_SPEED, MIN_SPEED, Momentum, step};
    use std::time::{Duration, Instant};

    #[test]
    fn gestures_require_start_and_fast_recent_release() {
        let t = Instant::now();
        let mut m = Momentum::default();
        m.moved(10., t);
        assert_eq!(m.end(t, false), None);
        m.start(0.1, t);
        assert_eq!(m.end(t, false), None);
        m.start(10., t);
        assert_eq!(m.end(t + Duration::from_millis(81), false), None);
        m.start(10., t);
        assert_eq!(m.end(t, true), None);
        m.start(10., t);
        assert!(m.end(t, false).is_some());
        assert_eq!(m.end(t, false), None);
    }

    #[test]
    fn reversal_speed_cap_and_cancel() {
        let t = Instant::now();
        let mut m = Momentum::default();
        m.start(1000., t);
        assert_eq!(m.velocity, MAX_SPEED);
        m.moved(-4., t + Duration::from_millis(16));
        assert!(m.end(t + Duration::from_millis(16), false).unwrap() < 0.);
        m.start(10., t);
        let generation = m.generation;
        m.cancel();
        assert_ne!(m.generation, generation);
        assert_eq!(m.end(t, false), None);
    }

    #[test]
    fn terminal_zero_packet_preserves_release_velocity_in_both_directions() {
        let t = Instant::now();
        for direction in [-1., 1.] {
            let mut m = Momentum::default();
            m.start(direction * 10., t);
            m.moved(direction * 12., t + Duration::from_millis(12));
            // The compositor sends an axis(0) packet followed by axis_stop.
            m.moved(0., t + Duration::from_millis(24));
            let velocity = m.end(t + Duration::from_millis(24), false)
                .expect("the release marker must not erase momentum");
            assert_eq!(velocity.signum(), direction);
            assert!(velocity.abs() > 500.);
        }
        // Zero-distance packets cannot make an old movement sample fresh.
        let mut m = Momentum::default();
        m.start(-10., t);
        m.moved(0., t + Duration::from_millis(100));
        assert_eq!(m.end(t + Duration::from_millis(100), false), None);
    }

    #[test]
    fn exponential_decay_is_frame_rate_independent_and_bounded() {
        let mut v = 1000.;
        let mut distance = 0.;
        for _ in 0..300 {
            let (d, next) = step(v, 0.01);
            distance += d;
            v = next;
        }
        let (single, final_v) = step(1000., 3.);
        assert!((distance - single).abs() < 0.01);
        assert!((v - final_v).abs() < 0.01);
        assert!(distance < 1000. / FRICTION && v < MIN_SPEED);
        assert!(step(-1000., 0.1).0 < 0.);
    }
}
