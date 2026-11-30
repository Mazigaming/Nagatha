//! Random idle behaviours ("blink every 3-7 s, yawn every minute or so").
//! Pure and deterministic: the clock and the RNG seed are injected.

#[derive(Debug, Clone, PartialEq)]
pub struct IdleEvent {
    pub anim: String,
    pub min_secs: f64,
    pub max_secs: f64,
}

#[derive(Debug, Clone)]
pub struct IdleScheduler {
    events: Vec<IdleEvent>,
    next: Vec<f64>,
    rng: u64,
}

impl IdleScheduler {
    pub fn new(events: Vec<IdleEvent>, now: f64, seed: u64) -> Self {
        let mut s = Self {
            next: vec![0.0; events.len()],
            events,
            rng: seed | 1,
        };
        s.reset(now);
        s
    }

    fn rand01(&mut self) -> f64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let v = self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (v >> 11) as f64 / (1u64 << 53) as f64
    }

    fn schedule(&mut self, i: usize, now: f64) {
        let (lo, hi) = (
            self.events[i].min_secs,
            self.events[i].max_secs.max(self.events[i].min_secs),
        );
        self.next[i] = now + lo + self.rand01() * (hi - lo);
    }

    /// Re-arm every event relative to `now` (call after a busy period).
    pub fn reset(&mut self, now: f64) {
        for i in 0..self.events.len() {
            self.schedule(i, now);
        }
    }

    /// If an idle event is due, return its animation and re-arm it. At most one per call.
    pub fn poll(&mut self, now: f64) -> Option<String> {
        let due = (0..self.events.len())
            .filter(|&i| now >= self.next[i])
            .min_by(|&a, &b| self.next[a].total_cmp(&self.next[b]))?;
        self.schedule(due, now);
        Some(self.events[due].anim.clone())
    }

    /// When the next idle event is due, so the event loop knows how long it may sleep.
    pub fn next_deadline(&self) -> Option<f64> {
        self.next.iter().copied().min_by(f64::total_cmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(anim: &str, lo: f64, hi: f64) -> IdleEvent {
        IdleEvent {
            anim: anim.into(),
            min_secs: lo,
            max_secs: hi,
        }
    }

    #[test]
    fn nothing_fires_before_its_minimum_delay() {
        let mut s = IdleScheduler::new(vec![ev("blink", 3.0, 7.0)], 0.0, 42);
        assert_eq!(s.poll(2.9), None);
        assert!(s.next_deadline().unwrap() >= 3.0);
        assert!(s.next_deadline().unwrap() <= 7.0);
    }

    #[test]
    fn fires_once_then_rearms_in_the_window() {
        let mut s = IdleScheduler::new(vec![ev("blink", 3.0, 7.0)], 0.0, 42);
        assert_eq!(s.poll(10.0).as_deref(), Some("blink"));
        assert_eq!(s.poll(10.0), None);
        let d = s.next_deadline().unwrap();
        assert!((13.0..=17.0).contains(&d), "{d}");
    }

    #[test]
    fn same_seed_same_schedule() {
        let a = IdleScheduler::new(vec![ev("blink", 3.0, 7.0), ev("yawn", 30.0, 60.0)], 0.0, 7);
        let b = IdleScheduler::new(vec![ev("blink", 3.0, 7.0), ev("yawn", 30.0, 60.0)], 0.0, 7);
        assert_eq!(a.next, b.next);
    }

    #[test]
    fn empty_scheduler_is_inert() {
        let mut s = IdleScheduler::new(vec![], 0.0, 1);
        assert_eq!(s.poll(1e9), None);
        assert_eq!(s.next_deadline(), None);
    }
}
