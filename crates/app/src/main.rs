use std::io::{Read, Write};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use clap::{Parser, Subcommand};
use nagatha_core::*;
use nagatha_platform_linux::{overlay::Overlay, window::WindowWatcher};
use nagatha_render::{anim::AnimPlayer, skin::Skin};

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
    let _ = queue.blocking_dispatch(&mut overlay);

    let mut window_watcher = WindowWatcher::new()?;

    let mut player = skin
        .as_ref()
        .map(|s| AnimPlayer::new(s.default_anim.clone(), true));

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

    loop {
        let now = start.elapsed().as_secs_f64();
        overlay.dispatch_pending(&mut queue);
        for ev in overlay.drain_idle_events() {
            let _ = core.handle(now, &ev);
        }
        for ev in window_watcher.events() {
            let _ = core.handle(now, &ev);
        }
        if let Some(ref mut p) = player {
            if let Some(ref skin) = skin {
                let defs = &skin.anims;
                let frame_idx = p.advance(now, defs);
                if let Some(idx) = frame_idx {
                    if let Some(frame) = skin.sheet.frame(idx) {
                        let pixels: Vec<u32> = frame
                            .pixels
                            .chunks(4)
                            .map(|c| {
                                let r = c[0] as u32;
                                let g = c[1] as u32;
                                let b = c[2] as u32;
                                let a = c[3] as u32;
                                (a << 24) | (r << 16) | (g << 8) | b
                            })
                            .collect();
                        let overlay_frame = nagatha_platform_linux::overlay::frame::Frame {
                            pixels,
                            width: frame.width,
                            height: frame.height,
                        };
                        overlay.present(overlay_frame);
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
                        let _ = core.handle(now, &ev);
                    }
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => eprintln!("ctl accept: {}", e),
        }

        thread::sleep(Duration::from_millis(50));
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
