use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Since {
    pub water_secs: u64,
    pub food_secs: u64,
    pub stretch_secs: u64,
    pub break_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CoachState {
    #[serde(flatten)]
    pub extra: serde_json::Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DayRollup {
    pub stats: crate::persistence::DayStats,
    pub date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Context {
    pub app: String,
    pub title: String,
    pub category: crate::event::Category,
    pub category_secs: u64,
    pub idle_secs: u64,
    pub task: Option<crate::event::Task>,
    pub since: Since,
    pub day: DayRollup,
    pub level: u8,
    pub mercy: bool,
    pub paused: bool,
    pub fullscreen: bool,
    pub state: HashMap<String, CoachState>,
    pub last_event_ts: f64,
    pub last_body_level: u8,
    pub grace_min: u32,
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

impl Context {
    pub fn new() -> Self {
        Self {
            app: String::new(),
            title: String::new(),
            category: crate::event::Category::Neutral,
            category_secs: 0,
            idle_secs: 0,
            task: None,
            since: Since::default(),
            day: DayRollup {
                stats: crate::persistence::DayStats::default(),
                date: String::new(),
            },
            level: 0,
            mercy: false,
            paused: false,
            fullscreen: false,
            state: HashMap::new(),
            last_event_ts: 0.0,
            last_body_level: 0,
            grace_min: 5,
        }
    }

    pub fn active(&self) -> bool {
        !self.paused && !self.fullscreen && self.idle_secs == 0
    }
}
