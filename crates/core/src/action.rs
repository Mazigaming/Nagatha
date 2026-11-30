use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Say {
    pub text: String,
    pub level: u8,
    pub buttons: Vec<Button>,
    /// Which coach wants this said ("" for anything else). The app may rephrase coach
    /// lines in the pet's own voice; `text` is then the draft.
    #[serde(default)]
    pub coach: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Done,
    Snooze5,
    ThisIsWork,
    Break,
    Mercy,
    Pause1h,
    Task,
}

impl Button {
    pub fn as_str(self) -> &'static str {
        match self {
            Button::Done => "done",
            Button::Snooze5 => "snooze5",
            Button::ThisIsWork => "this_is_work",
            Button::Break => "break",
            Button::Mercy => "mercy",
            Button::Pause1h => "pause1h",
            Button::Task => "task",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spot {
    Corner,
    Center,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tint {
    pub kelvin: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prompt {
    pub kind: PromptKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromptKind {
    TaskEntry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Action {
    Say(Box<Say>),
    Anim(String),
    MoveTo(Spot),
    Tint(Tint),
    Persist,
    Spawn(Prompt),
}
