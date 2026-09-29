use crate::context::Context;
use crate::event::{Category, Event};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EscalationError {
    #[error("invalid level configuration")]
    InvalidLevel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EscalationConfig {
    pub levels_min: [u64; 4],
    pub global_min_gap_secs: u64,
    pub jitter: f64,
    pub mercy_cap: u8,
    pub mercy_timer_multiplier: f64,
}

impl Default for EscalationConfig {
    fn default() -> Self {
        Self {
            levels_min: [3, 8, 18, 38],
            global_min_gap_secs: 90,
            jitter: 0.15,
            mercy_cap: 2,
            mercy_timer_multiplier: 2.0,
        }
    }
}

pub fn compute_level(secs: u64, cfg: &EscalationConfig, ctx: &Context) -> u8 {
    let mins = secs / 60;
    let effective_mins = if ctx.mercy {
        (mins as f64 * cfg.mercy_timer_multiplier) as u64
    } else {
        mins
    };
    let cap = if ctx.mercy { cfg.mercy_cap } else { 4 };
    let mut level = 0u8;
    for (i, &threshold) in cfg.levels_min.iter().enumerate() {
        if effective_mins >= threshold {
            level = (i + 1) as u8;
            if level >= cap {
                return cap;
            }
        }
    }
    level.min(cap)
}

#[derive(Debug, Clone, Copy)]
pub enum DeescalationAction {
    LevelMinus1,
    LevelMinus2,
    Freeze(u64),
}

impl DeescalationAction {
    pub fn apply_deescalation(level: u8, action: DeescalationAction) -> u8 {
        match action {
            DeescalationAction::LevelMinus1 => level.saturating_sub(1),
            DeescalationAction::LevelMinus2 => level.saturating_sub(2),
            DeescalationAction::Freeze(..) => level,
        }
    }
}

pub fn apply_event(ctx: &mut Context, now_secs: f64, _ev: &Event, _cfg: &EscalationConfig) {
    if ctx.last_event_ts == 0.0 {
        ctx.last_event_ts = now_secs;
        return;
    }
    let dt = now_secs - ctx.last_event_ts;
    if dt > 0.0 {
        match ctx.category {
            Category::Work | Category::Meeting => {
                ctx.category_secs += dt as u64;
            }
            Category::Distraction => {
                if ctx.idle_secs == 0 {
                    ctx.category_secs += dt as u64;
                }
            }
            Category::Neutral | Category::Private => {
                if ctx.idle_secs == 0 {
                    ctx.category_secs += dt as u64;
                }
            }
        }
        ctx.since.water_secs += dt as u64;
        ctx.since.food_secs += dt as u64;
        ctx.since.stretch_secs += dt as u64;
        ctx.since.break_secs += dt as u64;
    }
    ctx.last_event_ts = now_secs;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context::new()
    }

    fn ctx_mercy() -> Context {
        let mut c = Context::new();
        c.mercy = true;
        c
    }

    #[test]
    fn level_zero_at_start() {
        let cfg = EscalationConfig::default();
        assert_eq!(compute_level(0, &cfg, &ctx()), 0);
    }

    #[test]
    fn level_one_at_three_minutes() {
        let cfg = EscalationConfig::default();
        assert_eq!(compute_level(179, &cfg, &ctx()), 0);
        assert_eq!(compute_level(180, &cfg, &ctx()), 1);
    }

    #[test]
    fn level_two_at_eight_minutes() {
        let cfg = EscalationConfig::default();
        assert_eq!(compute_level(479, &cfg, &ctx()), 1);
        assert_eq!(compute_level(480, &cfg, &ctx()), 2);
    }

    #[test]
    fn level_three_at_18_minutes() {
        let cfg = EscalationConfig::default();
        assert_eq!(compute_level(1079, &cfg, &ctx()), 2);
        assert_eq!(compute_level(1080, &cfg, &ctx()), 3);
    }

    #[test]
    fn level_four_at_38_minutes() {
        let cfg = EscalationConfig::default();
        assert_eq!(compute_level(2279, &cfg, &ctx()), 3);
        assert_eq!(compute_level(2280, &cfg, &ctx()), 4);
    }

    #[test]
    fn mercy_caps_level_at_two() {
        let cfg = EscalationConfig::default();
        assert_eq!(compute_level(2280, &cfg, &ctx_mercy()), 2);
    }

    #[test]
    fn mercy_stretches_thresholds() {
        let cfg = EscalationConfig::default();
        // mercy multiplier 2.0 makes thresholds effectively half as far
        // 4 minutes (240s) normally = level 1; with mercy = 8 effective min = level 2
        assert_eq!(compute_level(240, &cfg, &ctx()), 1);
        assert_eq!(compute_level(240, &cfg, &ctx_mercy()), 2);
    }

    #[test]
    fn deescalation_minus_one() {
        assert_eq!(
            DeescalationAction::apply_deescalation(3, DeescalationAction::LevelMinus1),
            2
        );
    }

    #[test]
    fn deescalation_minus_two() {
        assert_eq!(
            DeescalationAction::apply_deescalation(3, DeescalationAction::LevelMinus2),
            1
        );
    }

    #[test]
    fn deescalation_freeze() {
        assert_eq!(
            DeescalationAction::apply_deescalation(3, DeescalationAction::Freeze(300)),
            3
        );
    }

    #[test]
    fn deescalation_no_underflow() {
        assert_eq!(
            DeescalationAction::apply_deescalation(0, DeescalationAction::LevelMinus1),
            0
        );
    }

    #[test]
    fn apply_event_accumulates_category_secs() {
        let mut c = ctx();
        apply_event(&mut c, 10.0, &Event::Tick, &EscalationConfig::default());
        assert_eq!(c.last_event_ts, 10.0);
        assert_eq!(c.category_secs, 0); // first call seeds last_event_ts, no accumulation
        apply_event(&mut c, 20.0, &Event::Tick, &EscalationConfig::default());
        assert_eq!(c.category_secs, 10);
        assert_eq!(c.last_event_ts, 20.0);
    }

    #[test]
    fn apply_event_accumulates_across_large_gaps() {
        let mut c = ctx();
        apply_event(&mut c, 3600.0, &Event::Tick, &EscalationConfig::default());
        assert_eq!(c.last_event_ts, 3600.0);
        assert_eq!(c.category_secs, 0); // first call seeds timestamp
        apply_event(&mut c, 7200.0, &Event::Tick, &EscalationConfig::default());
        assert_eq!(c.category_secs, 3600);
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn level_is_monotonic(secs in 0..10000u64) {
            let cfg = EscalationConfig::default();
            let ctx = Context::new();
            let prev = compute_level(secs, &cfg, &ctx);
            let next = compute_level(secs + 1, &cfg, &ctx);
            prop_assert!(next >= prev, "level must not decrease: {} -> {} at secs={}", prev, next, secs);
        }

        #[test]
        fn mercy_caps_level(secs in 0..10000u64) {
            let cfg = EscalationConfig::default();
            let mut ctx = Context::new();
            ctx.mercy = true;
            let level = compute_level(secs, &cfg, &ctx);
            prop_assert!(level <= cfg.mercy_cap, "mercy level {} exceeded cap {}", level, cfg.mercy_cap);
        }

        #[test]
        fn mercy_level_is_monotonic(secs in 0..10000u64) {
            let cfg = EscalationConfig::default();
            let mut ctx = Context::new();
            ctx.mercy = true;
            let prev = compute_level(secs, &cfg, &ctx);
            let next = compute_level(secs + 1, &cfg, &ctx);
            prop_assert!(next >= prev, "mercy level must not decrease: {} -> {} at secs={}", prev, next, secs);
        }
    }
}
