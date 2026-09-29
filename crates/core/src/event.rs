use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Work,
    Neutral,
    Distraction,
    Meeting,
    Private,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Work => "work",
            Category::Neutral => "neutral",
            Category::Distraction => "distraction",
            Category::Meeting => "meeting",
            Category::Private => "private",
        }
    }

    pub fn from_category_str(s: &str) -> Option<Self> {
        match s {
            "work" => Some(Category::Work),
            "neutral" => Some(Category::Neutral),
            "distraction" => Some(Category::Distraction),
            "meeting" => Some(Category::Meeting),
            "private" => Some(Category::Private),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub name: String,
    pub est_secs: Option<u64>,
    pub started_at: Option<f64>,
    pub apps: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiEvent {
    PetClicked,
    ButtonTask,
    ButtonDone,
    ButtonSnooze5,
    ButtonThisIsWork,
    ButtonBreak,
    ButtonMercy,
    ButtonPause1h,
    DragEnd { x: i32, y: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DidThing {
    Water,
    Food,
    Stretch,
    Break,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CtlCommand {
    TaskSet { name: String, est_mins: Option<u32> },
    TaskDone,
    Remind { at_secs: u64, text: String },
    Did { what: DidThing },
    Pause { secs: Option<u64> },
    Resume,
    MercyOn,
    MercyOff,
    Tint { kelvin: Option<u32> },
    TintReset,
    Status,
    Purge,
    Report { day: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    ActiveWindow { app: String, title: String },
    TitleChanged { title: String },
    IdleFor { secs: u64 },
    Resumed,
    Fullscreen(bool),
    Ui(UiEvent),
    Ctl(CtlCommand),
    Tick,
}
