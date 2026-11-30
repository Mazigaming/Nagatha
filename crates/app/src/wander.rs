//! What the pet does on her own when nobody needs her: wander along the screen, sit
//! down for a while, stretch, yawn, look around, dance a little.
//!
//! Pure logic (time and positions in, animation and position out) so it can be tested
//! without a compositor. She only acts when the caller says she is free: no chat, no
//! Claude working, no one dragging her.

/// Pause between idle behaviours, seconds.
const GAP: (f64, f64) = (25.0, 70.0);
/// Walking speed in pet heights per second.
const SPEED: f64 = 0.35;

#[derive(Debug, Clone, PartialEq)]
enum State {
    Idle,
    Walking {
        target: f64,
        dir: f64,
    },
    /// Playing `anim` until `until` (looping ones like sit/dance are stopped then).
    Busy {
        anim: &'static str,
        until: f64,
    },
}

#[derive(Debug, Default, PartialEq)]
pub struct Step {
    /// Animation to start now.
    pub anim: Option<&'static str>,
    /// New x for the pet's left edge.
    pub x: Option<i32>,
    /// She would like to sit on a window rather than the floor, if there is one.
    pub perch: bool,
}

pub struct Wander {
    /// Music is playing: idle moments turn into dancing more often.
    pub music: Option<&'static str>,
    rng: u64,
    state: State,
    next_at: f64,
    x: f64,
}

impl Wander {
    pub fn new(seed: u64, now: f64) -> Self {
        let mut w = Self {
            music: None,
            rng: seed | 1,
            state: State::Idle,
            next_at: 0.0,
            x: 0.0,
        };
        w.next_at = now + w.between(GAP.0, GAP.1);
        w
    }

    fn rand(&mut self) -> f64 {
        // xorshift64*: plenty for picking where to walk.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn between(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.rand()
    }

    /// True while `anim` is one this module started (so the caller still counts her as free).
    pub fn owns(&self, anim: &str) -> bool {
        match &self.state {
            State::Walking { dir, .. } => anim == walk_anim(*dir),
            State::Busy { anim: a, .. } => anim == *a,
            State::Idle => false,
        }
    }

    #[cfg(test)]
    pub fn is_walking(&self) -> bool {
        matches!(self.state, State::Walking { .. })
    }

    /// Someone else took over (chat, Claude, a drag): drop what she was doing.
    pub fn interrupt(&mut self, now: f64) {
        self.state = State::Idle;
        self.next_at = now + self.between(GAP.0, GAP.1);
    }

    /// Start `anim` right now for `secs` (e.g. a new song came on). The caller plays it.
    pub fn burst(&mut self, now: f64, anim: &'static str, secs: f64) {
        self.state = State::Busy {
            anim,
            until: now + secs,
        };
    }

    /// When the caller should wake up for her next decision.
    pub fn next_wake(&self) -> f64 {
        match self.state {
            State::Idle => self.next_at,
            State::Busy { until, .. } => until,
            // Walking advances every frame; the walk animation already wakes the loop.
            State::Walking { .. } => f64::INFINITY,
        }
    }

    /// Advance by `dt` seconds. `x` is the pet's current left edge, `pet` its size and
    /// `screen_w` the output width (logical pixels).
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        now: f64,
        dt: f64,
        free: bool,
        x: i32,
        pet: (u32, u32),
        screen_w: i32,
        idle_anim: &'static str,
    ) -> Step {
        if !free {
            if self.state != State::Idle {
                self.interrupt(now);
            }
            return Step::default();
        }
        let max_x = (screen_w - pet.0 as i32).max(0) as f64;
        match self.state.clone() {
            State::Idle if now >= self.next_at => self.decide(now, x as f64, max_x),
            State::Idle => Step::default(),
            State::Walking { target, dir } => {
                let step = SPEED * pet.1.max(1) as f64 * dt.clamp(0.0, 0.25);
                self.x = (self.x + dir * step).clamp(0.0, max_x);
                let arrived = (target - self.x) * dir <= 0.0 || self.x <= 0.0 || self.x >= max_x;
                let mut out = Step {
                    x: Some(self.x.round() as i32),
                    ..Step::default()
                };
                if arrived {
                    self.state = State::Idle;
                    self.next_at = now + self.between(GAP.0, GAP.1);
                    out.anim = Some(idle_anim);
                }
                out
            }
            State::Busy { until, .. } if now >= until => {
                self.state = State::Idle;
                self.next_at = now + self.between(GAP.0, GAP.1);
                Step {
                    anim: Some(idle_anim),
                    ..Step::default()
                }
            }
            State::Busy { .. } => Step::default(),
        }
    }

    fn decide(&mut self, now: f64, x: f64, max_x: f64) -> Step {
        let roll = self.rand();
        if roll < 0.5 && max_x > 0.0 {
            // Somewhere at least a fifth of the screen away.
            let mut target = self.between(0.0, max_x);
            if (target - x).abs() < max_x * 0.2 {
                target = if x > max_x / 2.0 {
                    x - max_x * 0.4
                } else {
                    x + max_x * 0.4
                };
            }
            let target = target.clamp(0.0, max_x);
            let dir = if target > x { 1.0 } else { -1.0 };
            self.x = x;
            self.state = State::Walking { target, dir };
            return Step {
                anim: Some(walk_anim(dir)),
                ..Step::default()
            };
        }
        if let Some(dance) = self.music {
            if self.rand() < 0.6 {
                let secs = self.between(8.0, 16.0);
                self.state = State::Busy {
                    anim: dance,
                    until: now + secs,
                };
                return Step {
                    anim: Some(dance),
                    ..Step::default()
                };
            }
        }
        let (anim, secs) = match self.rand() {
            r if r < 0.25 => ("sit", self.between(15.0, 40.0)),
            r if r < 0.45 => ("stretch", 2.6),
            r if r < 0.65 => ("yawn", 2.2),
            r if r < 0.85 => ("look_around", 3.0),
            _ => ("dance", self.between(4.0, 8.0)),
        };
        self.state = State::Busy {
            anim,
            until: now + secs,
        };
        let perch = anim == "sit" && self.rand() < 0.6;
        Step {
            anim: Some(anim),
            x: None,
            perch,
        }
    }
}

fn walk_anim(dir: f64) -> &'static str {
    if dir > 0.0 {
        "walk_right"
    } else {
        "walk_left"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_until_walking(w: &mut Wander, mut now: f64) -> f64 {
        for _ in 0..200 {
            now = w.next_wake().min(now + 100.0);
            let s = w.tick(now, 0.05, true, 500, (200, 240), 1920, "idle");
            if w.is_walking() {
                assert!(matches!(s.anim, Some("walk_left") | Some("walk_right")));
                return now;
            }
            if s.anim.is_some() && !w.is_walking() {
                // A one-shot or sit; let it finish.
                now = w.next_wake();
                w.tick(now, 0.05, true, 500, (200, 240), 1920, "idle");
            }
        }
        panic!("never decided to walk");
    }

    #[test]
    fn she_waits_before_doing_anything() {
        let mut w = Wander::new(42, 0.0);
        assert_eq!(
            w.tick(1.0, 0.05, true, 0, (200, 240), 1920, "idle"),
            Step::default()
        );
        assert!(w.next_wake() >= GAP.0);
    }

    #[test]
    fn walking_moves_toward_the_target_and_stops_on_screen() {
        let mut w = Wander::new(7, 0.0);
        let mut now = run_until_walking(&mut w, 0.0);
        let mut last = 500;
        let mut moved = false;
        for _ in 0..2000 {
            now += 0.05;
            let s = w.tick(now, 0.05, true, last, (200, 240), 1920, "idle");
            if let Some(x) = s.x {
                assert!((0..=1720).contains(&x), "off screen: {x}");
                moved |= x != last;
                last = x;
            }
            if !w.is_walking() {
                assert_eq!(s.anim, Some("idle"));
                assert!(moved);
                return;
            }
        }
        panic!("never arrived");
    }

    #[test]
    fn being_busy_elsewhere_interrupts_her() {
        let mut w = Wander::new(7, 0.0);
        let now = run_until_walking(&mut w, 0.0);
        let s = w.tick(now + 0.05, 0.05, false, 500, (200, 240), 1920, "idle");
        assert_eq!(s, Step::default());
        assert!(!w.is_walking());
        assert!(w.next_wake() > now + GAP.0 - 1.0);
    }
}
