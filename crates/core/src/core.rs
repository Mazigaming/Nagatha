use crate::action::Action;
use crate::context::Context;
use crate::escalation::{DeescalationAction, EscalationConfig};
use crate::event::{Category, CtlCommand, Event, UiEvent};
use crate::rules::RulesConfig;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("config error: {0}")]
    Config(#[from] crate::config::ConfigError),
    #[error("rules error: {0}")]
    Rules(#[from] crate::rules::RuleError),
    #[error("lua error: {0}")]
    Lua(#[from] crate::lua::LuaError),
    #[error("persistence error: {0}")]
    Persistence(#[from] crate::persistence::PersistenceError),
}

/// Where `coaches/` and `lines/` live: `$NAGATHA_DATA`, else `~/.config/nagatha` when it
/// has its own coaches, else the source checkout this binary was built from, else ".".
/// Independent of the working directory, so `exec-once = nagatha` finds them too.
pub fn data_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("NAGATHA_DATA") {
        return d.into();
    }
    let user = dirs::config_dir().map(|d| d.join("nagatha"));
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    [user, Some(repo)]
        .into_iter()
        .flatten()
        .find(|d| d.join("coaches").is_dir())
        .unwrap_or_else(|| ".".into())
}

#[derive(Debug, Clone)]
pub struct CoreConfig {
    pub rules_path: std::path::PathBuf,
    pub escalation: EscalationConfig,
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            rules_path: crate::rules::RulesConfig::default_path(),
            escalation: EscalationConfig::default(),
        }
    }
}

#[derive(Debug)]
pub struct Core {
    pub ctx: Context,
    pub cfg: CoreConfig,
    pub rules: Option<RulesConfig>,
    pub coaches: Vec<crate::lua::CoachModule>,
    pub lines: crate::lua::LineStore,
    pub actions: Vec<Action>,
    pub lua: mlua::Lua,
}

impl Core {
    pub fn new(cfg: CoreConfig) -> Self {
        let mut ctx = Context::new();
        ctx.mercy = false;
        Self {
            ctx,
            cfg,
            rules: None,
            coaches: Vec::new(),
            lines: crate::lua::LineStore {
                distraction: crate::lua::LinePool {
                    levels: Default::default(),
                },
                initiation: crate::lua::LinePool {
                    levels: Default::default(),
                },
                time: crate::lua::LinePool {
                    levels: Default::default(),
                },
                body: crate::lua::LinePool {
                    levels: Default::default(),
                },
                praise: std::collections::HashMap::new(),
            },
            actions: Vec::new(),
            lua: mlua::Lua::new(),
        }
    }

    pub fn init(&mut self) -> Result<(), CoreError> {
        self.rules = Some(
            crate::rules::RulesConfig::load(&self.cfg.rules_path)
                .ok()
                .unwrap_or_default(),
        );
        let data = data_dir();
        self.coaches = crate::lua::load_coaches(&self.lua, &data.join("coaches"))?;
        self.lines = crate::lua::LineStore::load(&data.join("lines"));
        Ok(())
    }

    pub fn handle(&mut self, now_secs: f64, ev: &Event) -> Result<Vec<Action>, CoreError> {
        self.actions.clear();
        crate::escalation::apply_event(&mut self.ctx, now_secs, ev, &self.cfg.escalation);

        match ev {
            Event::ActiveWindow { app, title } => {
                if let Some(rules) = &self.rules {
                    if let Some(cat) = crate::rules::match_rule(rules, app, title) {
                        self.ctx.category = cat;
                    }
                }
                self.ctx.app = app.clone();
                self.ctx.title = title.clone();
            }
            Event::TitleChanged { title } => {
                self.ctx.title = title.clone();
            }
            Event::Fullscreen(fs) => {
                self.ctx.fullscreen = *fs;
            }
            Event::IdleFor { secs } => {
                self.ctx.idle_secs = *secs;
            }
            Event::Resumed => {
                self.ctx.idle_secs = 0;
            }
            Event::Ui(ui) => match ui {
                UiEvent::ButtonDone => {
                    let current = crate::escalation::compute_level(
                        self.ctx.category_secs,
                        &self.cfg.escalation,
                        &self.ctx,
                    );
                    self.ctx.level = DeescalationAction::apply_deescalation(
                        current,
                        DeescalationAction::LevelMinus1,
                    );
                    self.ctx.category_secs = 0;
                }
                UiEvent::ButtonSnooze5 => {
                    self.ctx.level = self.ctx.level.min(1);
                }
                UiEvent::ButtonThisIsWork => {
                    self.ctx.category = Category::Work;
                    self.ctx.category_secs = 0;
                    self.ctx.level = 0;
                }
                UiEvent::ButtonBreak => {
                    self.ctx.category = Category::Neutral;
                    self.ctx.category_secs = 0;
                    self.ctx.level = 0;
                }
                _ => {}
            },
            Event::Ctl(cmd) => match cmd {
                CtlCommand::MercyOn => self.ctx.mercy = true,
                CtlCommand::MercyOff => self.ctx.mercy = false,
                _ => {}
            },
            Event::Tick => {}
        }

        if !self.ctx.paused && !self.ctx.fullscreen && self.ctx.idle_secs == 0 {
            let new_level = crate::escalation::compute_level(
                self.ctx.category_secs,
                &self.cfg.escalation,
                &self.ctx,
            );
            let level_changed = new_level > self.ctx.level;
            if level_changed {
                self.ctx.level = new_level;
            }

            let body_level = match self.ctx.category {
                Category::Work | Category::Neutral => {
                    if self.ctx.since.water_secs >= 7200 {
                        2
                    } else if self.ctx.since.water_secs >= 3600 {
                        1
                    } else {
                        0
                    }
                }
                _ => 0,
            };

            let body_changed = body_level > self.ctx.last_body_level;
            if level_changed || body_changed {
                self.ctx.last_body_level = self.ctx.last_body_level.max(body_level);
                let coach_actions = crate::lua::run_coaches(
                    &self.lua,
                    &mut self.ctx,
                    &self.coaches,
                    &self.lines,
                    ev,
                )?;
                self.actions.extend(coach_actions);
            }
        }

        Ok(std::mem::take(&mut self.actions))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rule;
    use std::path::PathBuf;

    fn make_core() -> Core {
        let mut core = Core::new(CoreConfig {
            rules_path: PathBuf::from(""),
            escalation: EscalationConfig::default(),
        });
        core.rules = Some(RulesConfig {
            rules: vec![Rule {
                app: Some("firefox|chrome".into()),
                title: Some("(?i)youtube|reddit".into()),
                category: Category::Distraction,
                permanent: false,
            }],
        });
        core.lines.distraction = crate::lua::LinePool {
            levels: [
                vec![],
                vec!["Hey. {app}. Was that the plan?".into()],
                vec!["{mins} minutes on {app}. Taking notes.".into()],
                vec!["I'm in the middle of your screen.".into()],
                vec!["The logs are damning.".into()],
            ],
        };
        core
    }

    #[test]
    fn active_window_matches_rule_and_escalates() {
        let mut core = make_core();
        let _ = core
            .handle(
                0.0,
                &Event::ActiveWindow {
                    app: "firefox".into(),
                    title: "reddit - r/adhd".into(),
                },
            )
            .unwrap();
        assert_eq!(core.ctx.category, Category::Distraction);
        for s in 1..=240 {
            let _ = core.handle(s as f64, &Event::Tick).unwrap();
        }
        assert_eq!(core.ctx.level, 1);
    }

    #[test]
    fn idle_suppresses_escalation() {
        let mut core = make_core();
        core.ctx.category = Category::Distraction;
        core.ctx.category_secs = 200;
        core.ctx.idle_secs = 5;
        let actions = core.handle(10.0, &Event::IdleFor { secs: 5 }).unwrap();
        assert_eq!(core.ctx.level, 0);
        assert!(actions.is_empty());
    }

    #[test]
    fn button_done_deescalates() {
        let mut core = make_core();
        core.ctx.category = Category::Distraction;
        core.ctx.category_secs = 480;
        core.ctx.level = 2;
        let _ = core.handle(10.0, &Event::Ui(UiEvent::ButtonDone)).unwrap();
        assert_eq!(core.ctx.level, 1);
    }

    #[test]
    fn button_this_is_work_resets() {
        let mut core = make_core();
        core.ctx.category = Category::Distraction;
        core.ctx.category_secs = 500;
        core.ctx.level = 4;
        let _ = core
            .handle(10.0, &Event::Ui(UiEvent::ButtonThisIsWork))
            .unwrap();
        assert_eq!(core.ctx.category, Category::Work);
        assert_eq!(core.ctx.category_secs, 0);
        assert_eq!(core.ctx.level, 0);
    }

    #[test]
    fn mercy_on_caps_level() {
        let mut core = make_core();
        core.ctx.category = Category::Distraction;
        core.ctx.category_secs = 5000;
        let _ = core.handle(10.0, &Event::Ctl(CtlCommand::MercyOn)).unwrap();
        assert!(core.ctx.mercy);
        let _ = core.handle(20.0, &Event::Tick).unwrap();
        assert!(core.ctx.level <= 2);
    }
}
