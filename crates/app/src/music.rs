//! What is playing (Spotify, mpv, a browser... anything MPRIS), via `playerctl`.
//!
//! A background thread asks every few seconds and tells the daemon over its socket
//! only when something changes, so the event loop never waits on it.

use std::path::PathBuf;
use std::time::Duration;

use crate::claude::{send, PetMsg};

const POLL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Track {
    pub player: String,
    pub playing: bool,
    pub artist: String,
    pub title: String,
}

fn query() -> Option<Track> {
    let out = std::process::Command::new("playerctl")
        .args([
            "metadata",
            "--format",
            "{{playerName}}\t{{status}}\t{{artist}}\t{{title}}",
        ])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&out.stdout);
    let mut parts = line.trim_end().splitn(4, '\t');
    Some(Track {
        player: parts.next()?.to_string(),
        playing: parts.next()? == "Playing",
        artist: parts.next().unwrap_or_default().to_string(),
        title: parts.next().unwrap_or_default().to_string(),
    })
}

/// Start watching; does nothing if `playerctl` is not installed.
pub fn watch(sock: PathBuf) {
    if std::process::Command::new("playerctl")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    std::thread::spawn(move || {
        let mut last = Track::default();
        loop {
            let now = query().unwrap_or_default();
            if now != last {
                let _ = send(
                    &sock,
                    &PetMsg::Music {
                        playing: now.playing,
                        artist: now.artist.clone(),
                        title: now.title.clone(),
                        player: now.player.clone(),
                    },
                );
                last = now;
            }
            std::thread::sleep(POLL);
        }
    });
}

/// Fast, loud music gets a headbang instead of a sway.
pub fn is_heavy(artist: &str, title: &str) -> bool {
    let t = format!("{artist} {title}").to_lowercase();
    [
        "breakcore",
        "jungle",
        "dnb",
        "drum",
        "bass",
        "hardcore",
        "gabber",
        "speedcore",
        "metal",
        "core",
        "rage",
        "phonk",
        "digital",
        "glitch",
        "punk",
        "grind",
    ]
    .iter()
    .any(|w| t.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heavy_music_is_spotted() {
        assert!(is_heavy("Venetian Snares", "Breakcore Massacre"));
        assert!(is_heavy("someone", "Jungle Jungle 1994"));
        assert!(!is_heavy("Brian Eno", "An Ending (Ascent)"));
    }
}
