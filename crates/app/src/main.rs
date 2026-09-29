use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand};
use nagatha_core::*;
use nagatha_platform_linux::overlay::Overlay;
use nagatha_platform_linux::window::WindowWatcher;
use nagatha_render::{
    anim::AnimPlayer,
    bubble::{Bubble, BubbleRenderer, TailSide},
    compose::{compose, Placement},
    skin::Skin,
};

const BUBBLE_SECS: f64 = 5.0;

#[derive(Parser)]
#[command(name = "nagatha")]
#[command(about = "Nagatha: a tiny, judgy desktop pet")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    Ctl {
        #[command(subcommand)]
        cmd: CtlCommands,
    },
}

#[derive(Subcommand)]
enum CtlCommands {
    Task {
        name: String,
        #[arg(short, long)]
        est_mins: Option<u32>,
    },
    Done,
    Remind {
        at: String,
        text: String,
    },
    Did {
        what: String,
    },
    Pause {
        secs: Option<u64>,
    },
    Resume,
    MercyOn,
    MercyOff,
    Status,
    Purge,
    Report {
        day: bool,
    },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Ctl { cmd }) => handle_ctl(cmd),
        None => run_daemon(),
    }
}

fn handle_ctl(cmd: CtlCommands) -> Result<(), Box<dyn std::error::Error>> {
    let cmd_event = match cmd {
        CtlCommands::Task { name, est_mins } => CtlCommand::TaskSet { name, est_mins },
        CtlCommands::Done => CtlCommand::TaskDone,
        CtlCommands::Remind { at, text } => {
            let at_secs = parse_hhmm(&at).unwrap_or(0);
            CtlCommand::Remind { at_secs, text }
        }
        CtlCommands::Did { what } => {
            let thing = match what.as_str() {
                "water" => DidThing::Water,
                "food" => DidThing::Food,
                "stretch" => DidThing::Stretch,
                "break" => DidThing::Break,
                _ => DidThing::Water,
            };
            CtlCommand::Did { what: thing }
        }
        CtlCommands::Pause { secs } => CtlCommand::Pause { secs },
        CtlCommands::Resume => CtlCommand::Resume,
        CtlCommands::MercyOn => CtlCommand::MercyOn,
        CtlCommands::MercyOff => CtlCommand::MercyOff,
        CtlCommands::Status => CtlCommand::Status,
        CtlCommands::Purge => CtlCommand::Purge,
        CtlCommands::Report { day } => CtlCommand::Report { day },
    };

    let sock_path = ctl_socket_path();
    let cmd_bytes = serde_json::to_vec(&cmd_event)?;
    let mut socket = std::os::unix::net::UnixStream::connect(&sock_path)?;
    socket.write_all(&cmd_bytes)?;
    let mut buf = [0u8; 4096];
    let n = socket.read(&mut buf)?;
    let resp = String::from_utf8_lossy(&buf[..n]);
    print!("{}", resp);
    Ok(())
}

fn run_daemon() -> Result<(), Box<dyn std::error::Error>> {
    eprintln!(
        "WAYLAND_DISPLAY={}",
        std::env::var("WAYLAND_DISPLAY").unwrap_or_default()
    );
    eprintln!(
        "XDG_SESSION_TYPE={}",
        std::env::var("XDG_SESSION_TYPE").unwrap_or_default()
    );
    let _cfg = nagatha_core::load_config(&nagatha_core::default_config_path())?;
    let core_cfg = CoreConfig::default();
    let mut core = Core::new(core_cfg);
    core.init()?;

    let skin_dir_user = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("nagatha")
        .join("skins")
        .join("blob");
    let skin_dir = if skin_dir_user.exists() {
        skin_dir_user
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("assets")
            .join("skins")
            .join("blob")
    };
    let skin = match Skin::load(&skin_dir) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("Skin load error: {}", e);
            None
        }
    };

    let (mut overlay, mut queue) = Overlay::new()?;

    let mut window_watcher = WindowWatcher::new()?;

    let mut player = skin
        .as_ref()
        .map(|s| AnimPlayer::new(s.default_anim.clone()));

    let mut bubble_renderer = BubbleRenderer::new();
    let font_path = PathBuf::from("/usr/share/fonts/TTF/DejaVuSans.ttf");
    if let Err(e) = bubble_renderer.load_font(&font_path) {
        eprintln!("Font load error: {}", e);
    }

    println!("Nagatha v{} starting...", env!("CARGO_PKG_VERSION"));
    println!("Config loaded, core initialized.");
    println!(
        "Skin: {}",
        skin.as_ref().map(|s| s.name.as_str()).unwrap_or("none")
    );

    let start = std::time::Instant::now();
    let _ = std::fs::remove_file(ctl_socket_path());
    let listener = std::os::unix::net::UnixListener::bind(ctl_socket_path())?;
    listener.set_nonblocking(true)?;

    let mut pending_bubble: Option<Bubble> = None;
    let mut bubble_until: f64 = 0.0;

    const CLICK_PHRASES: &[&str] = &[
        "hi.",
        "pay attention to me.",
        "I'm right here.",
        "don't ignore me.",
        "pet me.",
        "I see you.",
        "you're doing great... said no one.",
    ];

    loop {
        let now = start.elapsed().as_secs_f64();

        for ev in overlay.drain_events() {
            let actions = core.handle(now, &ev)?;
            process_actions(
                &mut core,
                &mut player,
                &mut pending_bubble,
                &mut bubble_until,
                now,
                actions,
                &mut overlay,
            );
        }
        for ev in overlay.drain_ui_events() {
            let actions = core.handle(now, &nagatha_core::Event::Ui(ev))?;
            process_actions(
                &mut core,
                &mut player,
                &mut pending_bubble,
                &mut bubble_until,
                now,
                actions,
                &mut overlay,
            );
        }
        for ev in window_watcher.events() {
            let actions = core.handle(now, &ev)?;
            process_actions(
                &mut core,
                &mut player,
                &mut pending_bubble,
                &mut bubble_until,
                now,
                actions,
                &mut overlay,
            );
        }
        for ev in overlay.drain_ui_events() {
            if let nagatha_core::UiEvent::PetClicked = ev {
                let idx = ((now * 7.0) as usize) % CLICK_PHRASES.len();
                let text = CLICK_PHRASES[idx];
                pending_bubble = Some(Bubble {
                    text: text.to_string(),
                    level: 0,
                    buttons: vec![],
                    tail_side: TailSide::Top,
                    max_width: 240,
                    padding: 8,
                });
                bubble_until = now + BUBBLE_SECS;
            }
            let actions = core.handle(now, &nagatha_core::Event::Ui(ev))?;
            process_actions(
                &mut core,
                &mut player,
                &mut pending_bubble,
                &mut bubble_until,
                now,
                actions,
                &mut overlay,
            );
        }

        if pending_bubble.is_none() || now > bubble_until {
            pending_bubble = None;
        }

        if let Some(ref mut p) = player {
            if let Some(ref skin) = skin {
                let defs = &skin.anims;
                if let Some(idx) = p.advance(now, defs) {
                    if let Some(frame) = skin.sheet.frame(idx) {
                        let pixels = frame.to_argb_premul(skin.scale);
                        let pet_w = frame.width * skin.scale;
                        let pet_h = frame.height * skin.scale;
                        let composed = if let Some(ref bubble) = pending_bubble {
                            if let Ok(bf) = bubble_renderer.render(bubble) {
                                let c =
                                    compose(&pixels, pet_w, pet_h, Some((&bf, Placement::Above)));
                                let mut f = nagatha_platform_linux::overlay::frame::Frame::new(
                                    c.pixels, c.width, c.height,
                                );
                                f.pet_offset = (c.pet_offset.0 as i32, c.pet_offset.1 as i32);
                                f.pet_size = (pet_w as i32, pet_h as i32);
                                f
                            } else {
                                nagatha_platform_linux::overlay::frame::Frame::new(
                                    pixels, pet_w, pet_h,
                                )
                            }
                        } else {
                            nagatha_platform_linux::overlay::frame::Frame::new(pixels, pet_w, pet_h)
                        };
                        overlay.present(composed);
                    }
                }
            }
        }

        match listener.accept() {
            Ok((mut conn, _)) => {
                let mut buf = [0u8; 4096];
                let n = conn.read(&mut buf)?;
                if n > 0 {
                    if let Ok(cmd) = serde_json::from_slice::<CtlCommand>(&buf[..n]) {
                        let ev = Event::Ctl(cmd);
                        let actions = core.handle(now, &ev)?;
                        process_actions(
                            &mut core,
                            &mut player,
                            &mut pending_bubble,
                            &mut bubble_until,
                            now,
                            actions,
                            &mut overlay,
                        );
                    }
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => eprintln!("ctl accept: {}", e),
        }

        let timeout = player
            .as_ref()
            .and_then(|p| {
                let skin = skin.as_ref()?;
                p.next_wakeup(now, &skin.anims)
            })
            .map(|t| Duration::from_secs_f64((t - now).max(0.01)));

        let _ = overlay.wait(&mut queue, &[], timeout);
    }
}

fn process_actions(
    _core: &mut Core,
    player: &mut Option<AnimPlayer>,
    pending_bubble: &mut Option<Bubble>,
    bubble_until: &mut f64,
    now: f64,
    actions: Vec<Action>,
    overlay: &mut Overlay,
) {
    for action in actions {
        match action {
            Action::Say(say) => {
                let bubble = Bubble {
                    text: say.text,
                    level: say.level,
                    buttons: say
                        .buttons
                        .into_iter()
                        .map(|b| nagatha_render::bubble::Button {
                            label: b.as_str().to_string(),
                            kind: match b {
                                nagatha_core::action::Button::Done => {
                                    nagatha_render::bubble::ButtonKind::Done
                                }
                                nagatha_core::action::Button::Snooze5 => {
                                    nagatha_render::bubble::ButtonKind::Snooze5
                                }
                                nagatha_core::action::Button::ThisIsWork => {
                                    nagatha_render::bubble::ButtonKind::ThisIsWork
                                }
                                nagatha_core::action::Button::Break => {
                                    nagatha_render::bubble::ButtonKind::Break
                                }
                                nagatha_core::action::Button::Mercy => {
                                    nagatha_render::bubble::ButtonKind::Mercy
                                }
                                nagatha_core::action::Button::Pause1h => {
                                    nagatha_render::bubble::ButtonKind::Pause1h
                                }
                                nagatha_core::action::Button::Task => {
                                    nagatha_render::bubble::ButtonKind::Task
                                }
                            },
                        })
                        .collect(),
                    tail_side: TailSide::Top,
                    max_width: 240,
                    padding: 8,
                };
                *pending_bubble = Some(bubble);
                *bubble_until = now + BUBBLE_SECS;
            }
            Action::Anim(name) => {
                if let Some(p) = player {
                    p.play_if_changed(&name, now);
                }
            }
            Action::MoveTo(spot) => {
                let (x, y) = match spot {
                    nagatha_core::action::Spot::Corner => (0, 0),
                    nagatha_core::action::Spot::Center => {
                        let ow = overlay.output_size().map(|(w, _)| w).unwrap_or(1920);
                        let oh = overlay.output_size().map(|(_, h)| h).unwrap_or(1080);
                        let pw = overlay.pet_position().0;
                        let ph = overlay.pet_position().1;
                        (
                            (ow / 2).saturating_sub(pw / 2),
                            (oh / 2).saturating_sub(ph / 2),
                        )
                    }
                };
                overlay.set_pet_position(x, y);
            }
            _ => {}
        }
    }
}

fn ctl_socket_path() -> PathBuf {
    std::env::var("XDG_RUNTIME_DIR")
        .map(|d| PathBuf::from(d).join("nagatha.sock"))
        .unwrap_or_else(|_| PathBuf::from("/tmp/nagatha.sock"))
}

fn parse_hhmm(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() == 2 {
        let h: u64 = parts[0].parse().ok()?;
        let m: u64 = parts[1].parse().ok()?;
        Some(h * 3600 + m * 60)
    } else {
        None
    }
}
