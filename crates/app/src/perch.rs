//! Sitting on windows: find one with a free top edge, hop onto it, ride along when it
//! moves, fall off when it goes away. Window geometry comes from `hyprctl` (Hyprland);
//! elsewhere there are simply no windows to sit on.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Win {
    pub addr: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
}

fn hyprctl(args: &[&str]) -> Option<serde_json::Value> {
    let out = std::process::Command::new("hyprctl")
        .args(args)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

fn parse(c: &serde_json::Value) -> Option<Win> {
    if c["hidden"].as_bool() == Some(true) || c["mapped"].as_bool() == Some(false) {
        return None;
    }
    if c["fullscreen"].as_i64().unwrap_or(0) != 0 {
        return None;
    }
    Some(Win {
        addr: c["address"].as_str()?.to_string(),
        x: c["at"][0].as_i64()? as i32,
        y: c["at"][1].as_i64()? as i32,
        w: c["size"][0].as_i64()? as i32,
    })
}

/// Windows on the current workspace, front-most last.
pub fn windows() -> Vec<Win> {
    let ws = hyprctl(&["activeworkspace", "-j"]).and_then(|w| w["id"].as_i64());
    let Some(clients) = hyprctl(&["clients", "-j"]) else {
        return Vec::new();
    };
    let mut v: Vec<(i64, Win)> = clients
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| ws.is_some() && c["workspace"]["id"].as_i64() == ws)
        .filter_map(|c| Some((c["focusHistoryID"].as_i64().unwrap_or(0), parse(c)?)))
        .collect();
    v.sort_by_key(|(focus, _)| -focus);
    v.into_iter().map(|(_, w)| w).collect()
}

/// A window she can sit on: its top edge leaves room for her above it, and it is wide
/// enough. `pet` is her (width, height).
pub fn pick(wins: &[Win], pet: (u32, u32), roll: f64) -> Option<Win> {
    let ok: Vec<&Win> = wins
        .iter()
        .filter(|w| w.y >= (pet.1 as f64 * 0.75) as i32 && w.w >= pet.0 as i32)
        .collect();
    if ok.is_empty() {
        return None;
    }
    Some(ok[((roll * ok.len() as f64) as usize).min(ok.len() - 1)].clone())
}

/// Where her picture goes to sit on `w`, `dx` pixels from its left edge: the bottom of the
/// picture rests on the window's top edge, so her legs disappear behind it.
pub fn seat(w: &Win, dx: i32, pet: (u32, u32)) -> (i32, i32) {
    (w.x + dx, w.y - pet.1 as i32 + 6)
}

/// A short hop (or a fall) between two points, `t` in 0..=1.
pub fn arc(from: (i32, i32), to: (i32, i32), t: f64, lift: f64) -> (i32, i32) {
    let t = t.clamp(0.0, 1.0);
    let x = from.0 as f64 + (to.0 - from.0) as f64 * t;
    let y = from.1 as f64 + (to.1 - from.1) as f64 * t - lift * 4.0 * t * (1.0 - t);
    (x.round() as i32, y.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(y: i32, w: i32) -> Win {
        Win {
            addr: format!("0x{y}"),
            x: 100,
            y,
            w,
        }
    }

    #[test]
    fn only_windows_with_room_above_and_enough_width() {
        let wins = [win(40, 800), win(500, 100), win(400, 900)];
        assert_eq!(pick(&wins, (200, 240), 0.0).unwrap().y, 400);
        assert!(pick(&[win(40, 800)], (200, 240), 0.5).is_none());
    }

    #[test]
    fn seat_puts_her_on_the_top_edge() {
        assert_eq!(seat(&win(400, 900), 50, (200, 240)), (150, 166));
    }

    #[test]
    fn arc_starts_ends_and_lifts() {
        assert_eq!(arc((0, 100), (100, 100), 0.0, 40.0), (0, 100));
        assert_eq!(arc((0, 100), (100, 100), 1.0, 40.0), (100, 100));
        assert_eq!(arc((0, 100), (100, 100), 0.5, 40.0), (50, 60));
    }
}
