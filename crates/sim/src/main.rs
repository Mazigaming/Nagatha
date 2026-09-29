use clap::Parser;
use nagatha_core::*;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "nagatha-sim")]
#[command(about = "Replay Nagatha event scripts at fast-forward")]
struct Args {
    #[arg(short, long, default_value = "60")]
    step_secs: u64,
    scenario: std::path::PathBuf,
}

fn parse_hhmm(s: &str) -> Option<u64> {
    let parts: Vec<_> = s.split(':').collect();
    if parts.len() != 2 {
        return None;
    }
    let h: u64 = parts[0].parse().ok()?;
    let m: u64 = parts[1].parse().ok()?;
    Some(h * 3600 + m * 60)
}

fn to_event(ev: SimEventType) -> Event {
    match ev {
        SimEventType::ActiveWindow { app, title } => Event::ActiveWindow { app, title },
        SimEventType::TitleChanged { title } => Event::TitleChanged { title },
        SimEventType::IdleFor { secs } => Event::IdleFor { secs },
        SimEventType::Resumed => Event::Resumed,
        SimEventType::Fullscreen(fs) => Event::Fullscreen(fs),
        SimEventType::Ui { button } => Event::Ui(match button.as_str() {
            "done" => UiEvent::ButtonDone,
            "snooze5" => UiEvent::ButtonSnooze5,
            "this_is_work" => UiEvent::ButtonThisIsWork,
            "break" => UiEvent::ButtonBreak,
            "mercy" => UiEvent::ButtonMercy,
            "pause1h" => UiEvent::ButtonPause1h,
            "task" => UiEvent::ButtonTask,
            _ => UiEvent::PetClicked,
        }),
        SimEventType::Tick => Event::Tick,
        SimEventType::Ctl { cmd } => Event::Ctl(to_ctl(cmd)),
    }
}

fn to_ctl(cmd: CtlCmdType) -> CtlCommand {
    match cmd {
        CtlCmdType::TaskSet { name, est_mins } => CtlCommand::TaskSet { name, est_mins },
        CtlCmdType::TaskDone => CtlCommand::TaskDone,
        CtlCmdType::MercyOn => CtlCommand::MercyOn,
        CtlCmdType::MercyOff => CtlCommand::MercyOff,
        CtlCmdType::Did { what } => CtlCommand::Did {
            what: match what.as_str() {
                "water" => DidThing::Water,
                "food" => DidThing::Food,
                "stretch" => DidThing::Stretch,
                "break" => DidThing::Break,
                _ => DidThing::Water,
            },
        },
        CtlCmdType::Pause { secs } => CtlCommand::Pause { secs },
        CtlCmdType::Resume => CtlCommand::Resume,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let content = std::fs::read_to_string(&args.scenario)?;
    let events: Vec<SimEvent> = serde_yaml::from_str(&content)?;

    let now = time::OffsetDateTime::now_utc();
    let tod = now.time().as_hms();
    let day_start =
        now - Duration::from_secs((tod.0 as u64 * 3600) + (tod.1 as u64 * 60) + (tod.2 as u64));
    let mut last_secs: u64 = 0;
    let mut core = Core::new(CoreConfig::default());
    core.rules = Some(RulesConfig {
        rules: vec![
            Rule {
                app: Some("firefox|chromium|chrome".into()),
                title: Some("(?i)youtube|reddit|twitter|x\\.com|tiktok|twitch".into()),
                category: Category::Distraction,
                permanent: false,
            },
            Rule {
                app: Some("code|nvim|alacritty|kitty|obsidian".into()),
                title: None,
                category: Category::Work,
                permanent: false,
            },
        ],
    });
    core.lines.distraction = crate::LinePool {
        levels: [
            vec![],
            vec!["Hey. {app}. Was that the plan?".into()],
            vec!["{mins} minutes on {app}. Taking notes.".into()],
            vec!["I'm in the middle of your screen.".into()],
            vec!["The logs are damning.".into()],
        ],
    };
    core.lines.initiation = crate::LinePool {
        levels: [
            vec![],
            vec!["'{task}'. You said it. Want a 2-minute deal?".into()],
            vec![],
            vec![],
            vec![],
        ],
    };
    core.lines.body = crate::LinePool {
        levels: [
            vec![],
            vec!["Water. now. I'll wait.".into()],
            vec!["Two hours in the same window. Legs exist.".into()],
            vec![],
            vec![],
        ],
    };
    core.lines.time = crate::LinePool {
        levels: [
            vec![],
            vec!["It's been {mins} minutes. What are you doing?".into()],
            vec![],
            vec![],
            vec![],
        ],
    };
    core.coaches = crate::lua::load_coaches(&core.lua, std::path::Path::new("coaches"))?;

    println!(
        "Simulating {} steps from {}",
        events.len(),
        args.scenario.display()
    );
    let mut passed = 0u32;
    let mut failed = 0u32;

    for ev in &events {
        if let Some(secs) = ev.at.as_ref().and_then(|s| parse_hhmm(s)) {
            last_secs = secs;
        }
        let ts = day_start + Duration::from_secs(last_secs);
        let ts_f = ts.unix_timestamp() as f64;

        let event = to_event(ev.event.clone().unwrap_or(SimEventType::Tick));
        let actions = core.handle(ts_f, &event)?;

        if let Some(expect) = &ev.expect {
            if let Some(coach) = expect.coach.as_ref() {
                let found = actions.iter().any(|a| match a {
                    Action::Say(s) => {
                        let text = s.text.to_lowercase();
                        let coach_lower = coach.to_lowercase();
                        text.contains(&coach_lower) || s.level == expect.level.unwrap_or(0)
                    }
                    _ => false,
                });
                if !found {
                    eprintln!(
                        "FAIL at {}: expected coach={} level={:?}, got {} actions",
                        ev.at.as_deref().unwrap_or("?"),
                        coach,
                        expect.level,
                        actions.len()
                    );
                    failed += 1;
                } else {
                    passed += 1;
                }
            }
            if let Some(level_le) = expect.level_le {
                let max_level = actions
                    .iter()
                    .filter_map(|a| match a {
                        Action::Say(s) => Some(s.level),
                        _ => None,
                    })
                    .max()
                    .unwrap_or(0);
                if max_level > level_le {
                    eprintln!(
                        "FAIL at {}: expected level <= {}, got max={}",
                        ev.at.as_deref().unwrap_or("?"),
                        level_le,
                        max_level
                    );
                    failed += 1;
                } else {
                    passed += 1;
                }
            }
        }
    }

    println!("Results: {} passed, {} failed", passed, failed);
    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}

#[derive(Debug, Clone, serde::Deserialize)]
struct SimExpect {
    coach: Option<String>,
    level: Option<u8>,
    level_le: Option<u8>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum SimEventType {
    ActiveWindow { app: String, title: String },
    TitleChanged { title: String },
    IdleFor { secs: u64 },
    Resumed,
    Fullscreen(bool),
    Ui { button: String },
    Ctl { cmd: CtlCmdType },
    Tick,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum CtlCmdType {
    TaskSet { name: String, est_mins: Option<u32> },
    TaskDone,
    MercyOn,
    MercyOff,
    Did { what: String },
    Pause { secs: Option<u64> },
    Resume,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct SimEvent {
    at: Option<String>,
    #[serde(rename = "event")]
    event: Option<SimEventType>,
    expect: Option<SimExpect>,
}
