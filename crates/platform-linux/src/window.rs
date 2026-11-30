use nagatha_core::Event;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WindowError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("window error: {0}")]
    Window(String),
}

pub struct WindowWatcher {
    socket_path: Option<PathBuf>,
    stream: Option<UnixStream>,
}

impl WindowWatcher {
    pub fn new() -> Result<Self, WindowError> {
        let socket_path = std::env::var("XDG_RUNTIME_DIR").ok().and_then(|d| {
            std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
                .ok()
                .map(|sig| {
                    PathBuf::from(d)
                        .join("hypr")
                        .join(sig)
                        .join(".socket2.sock")
                })
        });
        Ok(Self {
            socket_path,
            stream: None,
        })
    }

    /// The window focused right now (Hyprland only), to start from before any event.
    pub fn current() -> Option<Event> {
        let out = std::process::Command::new("hyprctl")
            .args(["activewindow", "-j"])
            .output()
            .ok()?;
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
        Some(Event::ActiveWindow {
            app: v["class"].as_str()?.to_string(),
            title: v["title"].as_str().unwrap_or_default().to_string(),
        })
    }

    pub fn events(&mut self) -> Vec<Event> {
        let path = match &self.socket_path {
            Some(p) => p,
            None => return Vec::new(),
        };

        if self.stream.is_none() {
            match UnixStream::connect(path) {
                Ok(stream) => {
                    stream.set_nonblocking(true).ok();
                    self.stream = Some(stream);
                }
                Err(_) => return Vec::new(),
            }
        }

        let stream = match self.stream.as_mut() {
            Some(s) => s,
            None => return Vec::new(),
        };

        let mut events = Vec::new();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        line.clear();
                        continue;
                    }
                    if let Some(ev) = parse_event(trimmed) {
                        events.push(ev);
                    }
                    line.clear();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    self.stream = None;
                    break;
                }
            }
        }
        events
    }
}

fn parse_event(line: &str) -> Option<Event> {
    let mut parts = line.split(">>");
    let event = parts.next()?;
    match event {
        "activewindow" => {
            let app = parts.next().unwrap_or("").to_string();
            let title = parts.next().unwrap_or("").to_string();
            Some(Event::ActiveWindow { app, title })
        }
        "fullscreen" => {
            let val = parts.next().unwrap_or("0");
            let fs = val == "1" || val == "true";
            Some(Event::Fullscreen(fs))
        }
        // `windowtitle>>ADDRESS` carries no title and no app; reporting it as an active
        // window wiped the current app. `windowtitlev2>>ADDRESS,TITLE` has the title.
        "windowtitlev2" => {
            let title = parts.next()?.split_once(',')?.1.to_string();
            Some(Event::TitleChanged { title })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_events_never_wipe_the_app() {
        assert!(parse_event("windowtitle>>56050a").is_none());
        assert!(matches!(
            parse_event("windowtitlev2>>56050a,main.rs - Code"),
            Some(Event::TitleChanged { title }) if title == "main.rs - Code"
        ));
        assert!(matches!(
            parse_event("activewindow>>firefox>>YouTube"),
            Some(Event::ActiveWindow { app, .. }) if app == "firefox"
        ));
    }
}
