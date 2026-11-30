//! Her sense of the day: how long you were at the computer and in which apps, what you
//! talked about, and which daily rituals (morning hello, evening recap) already happened.
//! Kept as small files in `~/.local/state/nagatha/days/` so she remembers yesterday.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Day {
    pub date: String,
    /// Active seconds per app (window class).
    pub apps: BTreeMap<String, u64>,
    pub active_secs: u64,
    pub greeted: bool,
    pub recapped: bool,
    /// Chat session to resume, so today's conversation carries on across restarts.
    pub session: Option<String>,
}

/// Owner-only directory: this is a diary of what you did and said.
fn dir() -> PathBuf {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let d = dirs::state_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("nagatha")
        .join("days");
    let _ = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&d);
    let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    d
}

/// Open for writing, owner-only, refusing to follow a planted symlink.
fn private_file(path: &std::path::Path, append: bool) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NOFOLLOW: i32 = 0o400000;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .append(append)
        .truncate(!append)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(path)
}

/// Local (date "YYYY-MM-DD", hour, minute, weekday name).
pub fn now_local() -> (String, u32, u32, String) {
    let out = std::process::Command::new("date")
        .arg("+%F %H %M %A")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let mut p = out.split_whitespace();
    let date = p.next().unwrap_or("1970-01-01").to_string();
    let h = p.next().and_then(|s| s.parse().ok()).unwrap_or(12);
    let m = p.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let wd = p.next().unwrap_or_default().to_string();
    (date, h, m, wd)
}

impl Day {
    pub fn load(date: &str) -> Self {
        std::fs::read_to_string(dir().join(format!("{date}.json")))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| Day {
                date: date.to_string(),
                ..Default::default()
            })
    }

    pub fn save(&self) {
        if let Ok(t) = serde_json::to_string_pretty(self) {
            use std::io::Write;
            if let Ok(mut f) = private_file(&dir().join(format!("{}.json", self.date)), false) {
                let _ = f.write_all(t.as_bytes());
            }
        }
    }

    pub fn add(&mut self, app: &str, secs: u64) {
        self.active_secs += secs;
        if !app.is_empty() {
            *self.apps.entry(app.to_string()).or_default() += secs;
        }
    }

    /// "4h 10m przy komputerze; najwięcej: firefox 2h 5m, Code 1h 40m, ..."
    pub fn summary(&self) -> String {
        if self.active_secs < 60 {
            return "prawie nic przy komputerze".into();
        }
        let mut top: Vec<(&String, &u64)> = self.apps.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1));
        let apps: Vec<String> = top
            .iter()
            .take(5)
            .filter(|(_, s)| **s >= 60)
            .map(|(a, s)| format!("{a} {}", hm(**s)))
            .collect();
        format!(
            "{} przy komputerze; najwięcej: {}",
            hm(self.active_secs),
            apps.join(", ")
        )
    }
}

fn hm(secs: u64) -> String {
    let (h, m) = (secs / 3600, secs % 3600 / 60);
    if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

fn memory_file(date: &str) -> PathBuf {
    dir().join(format!("{date}.chat.txt"))
}

/// Remember one exchange.
pub fn remember(date: &str, time: &str, user: &str, pet: &str) {
    use std::io::Write;
    if let Ok(mut f) = private_file(&memory_file(date), true) {
        let one = |s: &str| {
            let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            s.chars().take(300).collect::<String>()
        };
        let _ = writeln!(f, "{time} ty: {}\n{time} ona: {}", one(user), one(pet));
    }
}

/// The tail of a day's conversation, at most `max` characters.
pub fn recall(date: &str, max: usize) -> String {
    let text = std::fs::read_to_string(memory_file(date)).unwrap_or_default();
    let mut out: Vec<&str> = Vec::new();
    let mut len = 0;
    for line in text.lines().rev() {
        len += line.len() + 1;
        if len > max {
            break;
        }
        out.push(line);
    }
    out.reverse();
    out.join(" / ")
}

/// Yesterday's date for `date` ("YYYY-MM-DD").
pub fn yesterday(date: &str) -> String {
    std::process::Command::new("date")
        .args(["-d", &format!("{date} -1 day"), "+%F"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_lists_top_apps() {
        let mut d = Day::default();
        d.add("firefox", 7500);
        d.add("Code", 6000);
        d.add("", 300);
        d.add("tiny", 20);
        let s = d.summary();
        assert!(s.starts_with("3h 50m"), "{s}");
        assert!(
            s.contains("firefox 2h 5m") && s.contains("Code 1h 40m"),
            "{s}"
        );
        assert!(!s.contains("tiny"), "{s}");
    }

    #[test]
    fn yesterday_crosses_months() {
        assert_eq!(yesterday("2026-12-01"), "2026-11-30");
    }

    #[test]
    fn the_clock_reads() {
        let (date, h, m, _) = now_local();
        assert_eq!(date.len(), 10);
        assert!(h < 24 && m < 60);
    }
}
