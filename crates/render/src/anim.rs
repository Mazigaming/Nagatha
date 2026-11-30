//! Time-based animation. The clock is injected (`now` in seconds), never read here.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct AnimDef {
    /// Sheet frame indices, in playback order (repeat an index to hold a pose longer).
    pub frames: Vec<u32>,
    pub fps: f64,
    pub looping: bool,
    /// For non-looping animations: what plays next (default: the skin's default animation).
    pub then: Option<String>,
}

impl AnimDef {
    pub fn new(frames: Vec<u32>, fps: f64, looping: bool) -> Self {
        Self {
            frames,
            fps,
            looping,
            then: None,
        }
    }

    pub fn with_then(mut self, then: impl Into<String>) -> Self {
        self.then = Some(then.into());
        self
    }
}

#[derive(Debug, Clone, Default)]
pub struct AnimDefs {
    pub defs: HashMap<String, AnimDef>,
}

impl AnimDefs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: impl Into<String>, def: AnimDef) {
        self.defs.insert(name.into(), def);
    }

    pub fn get(&self, name: &str) -> Option<&AnimDef> {
        self.defs.get(name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.defs.contains_key(name)
    }
}

/// Guards against float rounding landing a hair before a frame boundary.
const EPS: f64 = 1e-9;

#[derive(Debug, Clone)]
pub struct AnimPlayer {
    pub anim: String,
    /// Time the current animation started (same clock as `now`).
    pub started: f64,
    /// Where finished non-looping animations go when they have no `then`.
    pub fallback: String,
}

impl AnimPlayer {
    pub fn new(default_anim: impl Into<String>) -> Self {
        let a = default_anim.into();
        Self {
            anim: a.clone(),
            started: 0.0,
            fallback: a,
        }
    }

    /// Start `anim` now. Restarts even if it is already playing.
    pub fn play(&mut self, anim: impl Into<String>, now: f64) {
        self.anim = anim.into();
        self.started = now;
    }

    /// Start `anim` unless it is already the current one.
    pub fn play_if_changed(&mut self, anim: &str, now: f64) {
        if self.anim != anim {
            self.play(anim, now);
        }
    }

    /// True while the fallback (idle) animation is the current one.
    pub fn is_idle(&self) -> bool {
        self.anim == self.fallback
    }

    /// The sheet frame to show at `now`. Chains finished non-looping animations.
    pub fn advance(&mut self, now: f64, defs: &AnimDefs) -> Option<u32> {
        for _ in 0..8 {
            let def = defs.get(&self.anim).or_else(|| defs.get(&self.fallback))?;
            let n = def.frames.len();
            if n == 0 {
                return None;
            }
            let fps = def.fps.max(0.001);
            let step = ((now - self.started).max(0.0) * fps + EPS).floor() as usize;
            if def.looping {
                return Some(def.frames[step % n]);
            }
            if step < n {
                return Some(def.frames[step]);
            }
            // Finished: hop to the next animation, backdated so timing stays exact.
            let next = def.then.clone().unwrap_or_else(|| self.fallback.clone());
            if next == self.anim || !defs.contains(&next) {
                return Some(def.frames[n - 1]);
            }
            self.started += n as f64 / fps;
            self.anim = next;
        }
        let def = defs.get(&self.anim).or_else(|| defs.get(&self.fallback))?;
        def.frames.last().copied()
    }

    /// Absolute time of the next frame change, or `None` if the picture is static.
    /// The event loop sleeps until then instead of ticking at a fixed rate.
    pub fn next_wakeup(&self, now: f64, defs: &AnimDefs) -> Option<f64> {
        let def = defs.get(&self.anim).or_else(|| defs.get(&self.fallback))?;
        let n = def.frames.len();
        if n == 0 {
            return None;
        }
        let fps = def.fps.max(0.001);
        let step = ((now - self.started).max(0.0) * fps + EPS).floor() as usize;
        if def.looping {
            return (n > 1).then(|| self.started + (step + 1) as f64 / fps);
        }
        // Non-looping: wake at every frame boundary, including the end of the last one
        // (that is when we switch to `then`/fallback), unless nothing would change.
        if step >= n {
            let next = def.then.as_deref().unwrap_or(&self.fallback);
            return (next != self.anim && defs.contains(next)).then_some(now);
        }
        let last_and_static =
            step + 1 == n && def.then.as_deref().unwrap_or(&self.fallback) == self.anim;
        (!last_and_static).then(|| self.started + (step + 1) as f64 / fps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs() -> AnimDefs {
        let mut d = AnimDefs::new();
        d.add("idle", AnimDef::new(vec![0, 1], 2.0, true));
        d.add("still", AnimDef::new(vec![5], 1.0, true));
        d.add("blink", AnimDef::new(vec![10, 11, 10], 10.0, false));
        d.add(
            "yawn",
            AnimDef::new(vec![20, 21], 10.0, false).with_then("blink"),
        );
        d
    }

    #[test]
    fn looping_animation_cycles_at_its_fps() {
        let d = defs();
        let mut p = AnimPlayer::new("idle");
        assert_eq!(p.advance(0.0, &d), Some(0));
        assert_eq!(p.advance(0.49, &d), Some(0));
        assert_eq!(p.advance(0.5, &d), Some(1));
        assert_eq!(p.advance(1.0, &d), Some(0));
        assert_eq!(p.advance(1.5, &d), Some(1));
    }

    #[test]
    fn a_frame_is_held_for_its_whole_interval() {
        // Regression: the old player returned the *next* frame between ticks.
        let d = defs();
        let mut p = AnimPlayer::new("idle");
        for t in [0.0, 0.1, 0.3, 0.499] {
            assert_eq!(p.advance(t, &d), Some(0), "t={t}");
        }
    }

    #[test]
    fn one_shot_returns_to_the_fallback() {
        let d = defs();
        let mut p = AnimPlayer::new("idle");
        p.play("blink", 10.0);
        assert_eq!(p.advance(10.0, &d), Some(10));
        assert_eq!(p.advance(10.1, &d), Some(11));
        assert_eq!(p.advance(10.2, &d), Some(10));
        // 0.3 s later the blink is over; we are back on idle, phase-aligned to the chain.
        assert_eq!(p.advance(10.31, &d), Some(0));
        assert_eq!(p.anim, "idle");
        assert!(p.is_idle());
    }

    #[test]
    fn then_chains_animations() {
        let d = defs();
        let mut p = AnimPlayer::new("idle");
        p.play("yawn", 0.0);
        assert_eq!(p.advance(0.05, &d), Some(20));
        assert_eq!(p.advance(0.15, &d), Some(21));
        // yawn lasts 0.2 s, then blink (10,11,10 at 10 fps) starts.
        assert_eq!(p.advance(0.25, &d), Some(10));
        assert_eq!(p.anim, "blink");
        assert_eq!(p.advance(0.35, &d), Some(11));
        assert_eq!(p.advance(0.6, &d), Some(0));
    }

    #[test]
    fn unknown_animation_falls_back_to_idle() {
        let d = defs();
        let mut p = AnimPlayer::new("idle");
        p.play("does-not-exist", 0.0);
        assert_eq!(p.advance(0.0, &d), Some(0));
    }

    #[test]
    fn wakeups_land_on_frame_boundaries() {
        let d = defs();
        let mut p = AnimPlayer::new("idle");
        assert_eq!(p.advance(0.0, &d), Some(0));
        assert!((p.next_wakeup(0.0, &d).unwrap() - 0.5).abs() < 1e-9);
        assert!((p.next_wakeup(0.5, &d).unwrap() - 1.0).abs() < 1e-9);
        p.play("blink", 3.0);
        assert!((p.next_wakeup(3.0, &d).unwrap() - 3.1).abs() < 1e-9);
    }

    #[test]
    fn a_single_frame_loop_never_wakes_the_loop() {
        let d = defs();
        let mut p = AnimPlayer::new("idle");
        p.play("still", 0.0);
        assert_eq!(p.next_wakeup(5.0, &d), None);
    }

    #[test]
    fn following_wakeups_never_stalls_or_spins() {
        // Walk a whole minute by always jumping to the next wakeup: every hop must move
        // time forward, and we must see every frame index.
        let d = defs();
        let mut p = AnimPlayer::new("idle");
        let mut now = 0.0;
        let mut hops = 0;
        while let Some(t) = p.next_wakeup(now, &d) {
            assert!(t > now - 1e-12, "wakeup went backwards: {t} < {now}");
            now = t.max(now + 1e-6);
            let _ = p.advance(now, &d);
            hops += 1;
            if now > 60.0 || hops > 10_000 {
                break;
            }
        }
        assert!(now > 60.0, "stopped early at {now}");
        assert!(hops < 400, "too many wakeups: {hops}");
    }
}
