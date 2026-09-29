//! Skins: a sprite sheet plus a `skin.toml` describing its animations.
//!
//! ```toml
//! name = "blob"
//! frame_width = 48
//! frame_height = 48
//! sheet = "sheet.png"          # frames are numbered left-to-right, then top-to-bottom
//! default_anim = "idle"
//!
//! [animations.idle]
//! frames = [0, 1, 2, 1]
//! fps = 3.0
//! looping = true
//!
//! [animations.blink]           # one-shot: returns to default_anim (or `then = "..."`)
//! frames = [8, 9, 8]
//! fps = 12.0
//!
//! [[idle_events]]              # random behaviours while idling
//! anim = "blink"
//! every = [3.0, 7.0]           # seconds, min and max
//! ```

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::anim::{AnimDef, AnimDefs};
use crate::idle::IdleEvent;
use crate::sprite::{RenderError, SpriteSheet};

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinConfig {
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
    /// The skin's preferred pixel scale; multiplied with `general.scale` from config.toml.
    #[serde(default = "one")]
    pub scale: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    pub sheet: String,
    pub default_anim: String,
    #[serde(default)]
    pub animations: HashMap<String, SkinAnim>,
    #[serde(default)]
    pub idle_events: Vec<SkinIdleEvent>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinAnim {
    pub frames: Vec<u32>,
    pub fps: f64,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub then: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinIdleEvent {
    pub anim: String,
    /// `[min, max]` seconds between occurrences.
    pub every: [f64; 2],
}

#[derive(Debug, Clone)]
pub struct Skin {
    pub name: String,
    pub author: String,
    pub description: String,
    pub scale: u32,
    pub sheet: SpriteSheet,
    pub anims: AnimDefs,
    pub default_anim: String,
    pub idle_events: Vec<IdleEvent>,
}

/// Every problem with a skin config, phrased so an artist can fix it. Empty = valid.
pub fn validate(cfg: &SkinConfig, sheet_w: u32, sheet_h: u32) -> Vec<String> {
    let mut p = Vec::new();

    if cfg.name.trim().is_empty() {
        p.push("`name` must not be empty".into());
    }
    if cfg.frame_width == 0 || cfg.frame_height == 0 {
        p.push("`frame_width` and `frame_height` must be above 0".into());
        return p;
    }
    if !(1..=8).contains(&cfg.scale) {
        p.push(format!("`scale` is {}; it must be 1 to 8", cfg.scale));
    }
    if !sheet_w.is_multiple_of(cfg.frame_width) || !sheet_h.is_multiple_of(cfg.frame_height) {
        p.push(format!(
            "sheet is {sheet_w}x{sheet_h}, which is not a whole number of {}x{} frames",
            cfg.frame_width, cfg.frame_height
        ));
    }
    let count = (sheet_w / cfg.frame_width) * (sheet_h / cfg.frame_height);

    if !cfg.animations.contains_key(&cfg.default_anim) {
        p.push(format!(
            "`default_anim` is {:?} but there is no [animations.{}]",
            cfg.default_anim, cfg.default_anim
        ));
    }

    let mut names: Vec<_> = cfg.animations.keys().collect();
    names.sort();
    for name in names {
        let a = &cfg.animations[name];
        if a.frames.is_empty() {
            p.push(format!("animations.{name}: `frames` is empty"));
        }
        for &f in &a.frames {
            if f >= count {
                p.push(format!(
                    "animations.{name}: frame {f} is outside the sheet (it has {count} frames, numbered 0 to {})",
                    count.saturating_sub(1)
                ));
                break;
            }
        }
        if !(a.fps > 0.0 && a.fps <= 60.0) {
            p.push(format!(
                "animations.{name}: `fps` is {}; it must be above 0 and at most 60",
                a.fps
            ));
        }
        if let Some(t) = &a.then {
            if !cfg.animations.contains_key(t) {
                p.push(format!(
                    "animations.{name}: `then` names {t:?}, which does not exist"
                ));
            }
            if a.looping {
                p.push(format!(
                    "animations.{name}: `then` has no effect on a looping animation"
                ));
            }
        }
    }

    for (i, e) in cfg.idle_events.iter().enumerate() {
        if !cfg.animations.contains_key(&e.anim) {
            p.push(format!(
                "idle_events[{i}]: animation {:?} does not exist",
                e.anim
            ));
        }
        if !(e.every[0] > 0.0 && e.every[0] <= e.every[1]) {
            p.push(format!(
                "idle_events[{i}]: `every` must be [min, max] with 0 < min <= max"
            ));
        }
    }
    p
}

impl Skin {
    pub fn load(dir: &Path) -> Result<Self, RenderError> {
        let toml_path = dir.join("skin.toml");
        let text = std::fs::read_to_string(&toml_path)
            .map_err(|e| RenderError::Io(format!("cannot read {}: {e}", toml_path.display())))?;
        let cfg: SkinConfig = toml::from_str(&text)
            .map_err(|e| RenderError::Skin(format!("{}: {e}", toml_path.display())))?;

        let mut sheet = SpriteSheet::load(&dir.join(&cfg.sheet))?;
        let problems = validate(&cfg, sheet.width, sheet.height);
        if !problems.is_empty() {
            return Err(RenderError::Skin(format!(
                "skin {:?} ({}) has {} problem(s):\n  - {}",
                cfg.name,
                dir.display(),
                problems.len(),
                problems.join("\n  - ")
            )));
        }

        sheet.frame_w = cfg.frame_width;
        sheet.frame_h = cfg.frame_height;
        sheet.cols = sheet.width / cfg.frame_width;
        sheet.rows = sheet.height / cfg.frame_height;

        let mut anims = AnimDefs::new();
        for (name, a) in cfg.animations {
            let mut def = AnimDef::new(a.frames, a.fps, a.looping);
            def.then = a.then;
            anims.add(name, def);
        }
        let idle_events = cfg
            .idle_events
            .into_iter()
            .map(|e| IdleEvent {
                anim: e.anim,
                min_secs: e.every[0],
                max_secs: e.every[1],
            })
            .collect();

        Ok(Self {
            name: cfg.name,
            author: cfg.author,
            description: cfg.description,
            scale: cfg.scale,
            sheet,
            anims,
            default_anim: cfg.default_anim,
            idle_events,
        })
    }

    /// Logical size of one frame at scale 1.
    pub fn frame_size(&self) -> (u32, u32) {
        (self.sheet.frame_w, self.sheet.frame_h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(extra: &str) -> SkinConfig {
        toml::from_str(&format!(
            "name='t'\nframe_width=8\nframe_height=8\nsheet='s.png'\ndefault_anim='idle'\n\
             [animations.idle]\nframes=[0,1]\nfps=2.0\nlooping=true\n{extra}"
        ))
        .unwrap()
    }

    #[test]
    fn a_good_skin_has_no_problems() {
        assert!(validate(&cfg(""), 32, 8).is_empty());
    }

    #[test]
    fn frame_outside_the_sheet_is_reported_with_the_count() {
        let p = validate(&cfg(""), 8, 8); // only 1 frame, idle uses frame 1
        assert_eq!(p.len(), 1);
        assert!(
            p[0].contains("frame 1 is outside the sheet") && p[0].contains("1 frames"),
            "{p:?}"
        );
    }

    #[test]
    fn sheet_not_a_multiple_of_the_frame_size() {
        let p = validate(&cfg(""), 30, 8);
        assert!(p.iter().any(|m| m.contains("not a whole number")), "{p:?}");
    }

    #[test]
    fn missing_default_animation() {
        let mut c = cfg("");
        c.default_anim = "nope".into();
        assert!(validate(&c, 32, 8)
            .iter()
            .any(|m| m.contains("default_anim")));
    }

    #[test]
    fn bad_fps_then_and_idle_events() {
        let c = cfg("[animations.bad]\nframes=[0]\nfps=0.0\nthen='ghost'\n\
             [[idle_events]]\nanim='ghost'\nevery=[5.0, 2.0]\n");
        let p = validate(&c, 32, 8);
        assert!(
            p.iter()
                .any(|m| m.contains("animations.bad") && m.contains("fps")),
            "{p:?}"
        );
        assert!(
            p.iter().any(|m| m.contains("`then` names \"ghost\"")),
            "{p:?}"
        );
        assert!(
            p.iter().any(|m| m.contains("idle_events[0]: animation")),
            "{p:?}"
        );
        assert!(
            p.iter().any(|m| m.contains("idle_events[0]: `every`")),
            "{p:?}"
        );
    }

    #[test]
    fn unknown_keys_are_typos() {
        let e = toml::from_str::<SkinConfig>(
            "name='t'\nframe_width=8\nframe_height=8\nsheet='s'\ndefault_anim='a'\nframe_widht=9\n",
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("frame_widht"), "{e}");
    }

    #[test]
    fn every_shipped_skin_loads_and_is_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins");
        let mut n = 0;
        for entry in std::fs::read_dir(&root).unwrap() {
            let dir = entry.unwrap().path();
            if dir.join("skin.toml").exists() {
                let skin = Skin::load(&dir).unwrap_or_else(|e| panic!("{e}"));
                for required in [
                    "idle",
                    "blink",
                    "talk",
                    "sleep",
                    "disappointed",
                    "meltdown",
                    "happy",
                ] {
                    assert!(
                        skin.anims.contains(required),
                        "{}: missing animation {required}",
                        skin.name
                    );
                }
                n += 1;
            }
        }
        assert!(n >= 1, "no skins found in {}", root.display());
    }
}
