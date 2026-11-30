//! 3D skins: a glTF/GLB model plus a `skin.toml` that maps Nagatha's animation
//! names onto the model's clips.
//!
//! ```toml
//! name = "fox"
//! model = "Fox.glb"            # .glb or .gltf, next to skin.toml
//! height = 150                 # picture height in pixels; width follows the model
//! fps = 24                     # how smoothly clips play (and how often we redraw)
//! yaw = -40.0                  # turn the model (degrees, around the vertical axis)
//! pitch = 10.0                 # look down at it (degrees)
//! zoom = 1.0                   # >1 crops in, <1 leaves more room
//! shading = "toon"             # "toon", "soft" or "flat"
//! outline = "#201820"          # colour, or "none"
//! outline_width = 1
//! default_anim = "idle"
//!
//! [animations.idle]
//! clip = "Survey"              # a clip name from the model (omit = same as the animation name)
//! looping = true
//!
//! [animations.happy]
//! clip = "Run"
//! speed = 1.3                  # playback speed multiplier
//! loops = 2                    # one-shots: play the clip this many times...
//! then = "idle"                # ...then go here (default: default_anim)
//! ```
//!
//! Clips are sampled at `fps` and every sampled frame is cached (up to `cache_mb`), so
//! once a loop has played through, showing it again costs a memcpy, not a render.

pub mod raster;
pub mod scene;
pub mod vrm;

use std::collections::HashMap;
use std::path::Path;

use glam::{EulerRot, Mat3, Vec2, Vec3};
use serde::Deserialize;

use crate::anim::{AnimDef, AnimDefs};
use crate::idle::IdleEvent;
use crate::skin::SkinIdleEvent;
use crate::sprite::RenderError;
use raster::{Camera, Look, Raster, Shading};
use scene::{Posed, Scene};

fn d_height() -> u32 {
    150
}
fn d_fps() -> f64 {
    24.0
}
fn d_yaw() -> f32 {
    -35.0
}
fn d_pitch() -> f32 {
    10.0
}
fn d_one() -> f32 {
    1.0
}
fn d_outline() -> String {
    "#1c1820".into()
}
fn d_outline_width() -> u32 {
    1
}
fn d_shading() -> String {
    "toon".into()
}
fn d_quality() -> u32 {
    2
}
fn d_cache() -> u32 {
    24
}
fn d_idle() -> String {
    "idle".into()
}
fn d_view() -> String {
    "full".into()
}
fn d_loops() -> u32 {
    1
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelConfig {
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
    pub model: String,
    #[serde(default = "d_height")]
    pub height: u32,
    #[serde(default = "d_fps")]
    pub fps: f64,
    #[serde(default = "d_yaw")]
    pub yaw: f32,
    #[serde(default = "d_pitch")]
    pub pitch: f32,
    #[serde(default = "d_one")]
    pub zoom: f32,
    /// How much of the model to show: "full", "upper" (waist up) or "bust".
    #[serde(default = "d_view")]
    pub view: String,
    #[serde(default = "d_shading")]
    pub shading: String,
    #[serde(default = "d_outline")]
    pub outline: String,
    #[serde(default = "d_outline_width")]
    pub outline_width: u32,
    /// Supersampling per axis: 1 = jaggy and cheapest, 2 = smooth edges (default).
    #[serde(default = "d_quality")]
    pub quality: u32,
    #[serde(default)]
    pub pixelated: bool,
    #[serde(default = "d_cache")]
    pub cache_mb: u32,
    /// Who the pet is when you chat with her (her character, in your words).
    #[serde(default)]
    pub persona: Option<String>,
    #[serde(default = "d_idle")]
    pub default_anim: String,
    /// Optional for VRM avatars: every Nagatha animation then uses the built-in clip.
    #[serde(default)]
    pub animations: HashMap<String, ModelAnim>,
    #[serde(default)]
    pub idle_events: Vec<SkinIdleEvent>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelAnim {
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default = "d_one")]
    pub speed: f32,
    #[serde(default)]
    pub looping: bool,
    #[serde(default = "d_loops")]
    pub loops: u32,
    #[serde(default)]
    pub then: Option<String>,
}

fn parse_hex(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#')?;
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok())?
}

/// Every problem with a model skin config, phrased so an artist can fix it. Empty = valid.
pub fn validate(cfg: &ModelConfig, clips: &[String]) -> Vec<String> {
    let mut p = Vec::new();
    if cfg.name.trim().is_empty() {
        p.push("`name` must not be empty".into());
    }
    if !(16..=1024).contains(&cfg.height) {
        p.push(format!("`height` is {}; it must be 16 to 1024", cfg.height));
    }
    if !(cfg.fps >= 1.0 && cfg.fps <= 60.0) {
        p.push(format!("`fps` is {}; it must be 1 to 60", cfg.fps));
    }
    if !(cfg.zoom > 0.05 && cfg.zoom <= 20.0) {
        p.push(format!(
            "`zoom` is {}; it must be above 0.05 and at most 20",
            cfg.zoom
        ));
    }
    if !["toon", "soft", "flat"].contains(&cfg.shading.as_str()) {
        p.push(format!(
            "`shading` is {:?}; use \"toon\", \"soft\" or \"flat\"",
            cfg.shading
        ));
    }
    if cfg.outline != "none" && parse_hex(&cfg.outline).is_none() {
        p.push(format!(
            "`outline` is {:?}; use a colour like \"#1c1820\" or \"none\"",
            cfg.outline
        ));
    }
    if !["full", "upper", "bust"].contains(&cfg.view.as_str()) {
        p.push(format!(
            "`view` is {:?}; use \"full\", \"upper\" or \"bust\"",
            cfg.view
        ));
    }
    if !(1..=4).contains(&cfg.quality) {
        p.push(format!("`quality` is {}; it must be 1 to 4", cfg.quality));
    }
    if !cfg.animations.contains_key(&cfg.default_anim) {
        p.push(format!(
            "`default_anim` is {:?} but there is no [animations.{}]",
            cfg.default_anim, cfg.default_anim
        ));
    }
    let available = if clips.is_empty() {
        "the model has no animation clips".to_string()
    } else {
        format!("the model has: {}", clips.join(", "))
    };
    let mut names: Vec<_> = cfg.animations.keys().collect();
    names.sort();
    for name in names {
        let a = &cfg.animations[name];
        let clip = a.clip.as_deref().unwrap_or(name);
        if !clip.is_empty() && !clips.iter().any(|c| c == clip) {
            p.push(format!(
                "animations.{name}: clip {clip:?} is not in the model ({available}); \
                 use clip = \"\" for a still pose"
            ));
        }
        if !(a.speed > 0.0 && a.speed <= 10.0) {
            p.push(format!(
                "animations.{name}: `speed` is {}; it must be above 0 and at most 10",
                a.speed
            ));
        }
        if a.loops == 0 {
            p.push(format!("animations.{name}: `loops` must be at least 1"));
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

pub struct ModelSkin {
    pub name: String,
    pub author: String,
    pub description: String,
    pub persona: Option<String>,
    pub anims: AnimDefs,
    pub default_anim: String,
    pub idle_events: Vec<IdleEvent>,
    pub width: u32,
    pub height: u32,
    scene: Scene,
    camera: Camera,
    look: Look,
    raster: Raster,
    posed: Posed,
    /// Global frame index -> (clip, seconds into the clip).
    frames: Vec<(Option<usize>, f32)>,
    cache: HashMap<u32, Packed>,
    cache_budget: usize,
    cache_bytes: usize,
}

impl ModelSkin {
    pub fn load(dir: &Path, text: &str) -> Result<Self, RenderError> {
        let toml_path = dir.join("skin.toml");
        let mut cfg: ModelConfig = toml::from_str(text)
            .map_err(|e| RenderError::Skin(format!("{}: {e}", toml_path.display())))?;
        let mut scene = Scene::load(&dir.join(&cfg.model))?;
        let mut yaw = cfg.yaw;
        if let Some(info) = scene.vrm.clone() {
            let built = vrm::builtin_clips(&scene, &info);
            scene.clips.extend(built);
            // Any Nagatha animation the skin does not map plays the built-in one.
            for &(anim, clip, looping) in vrm::BUILTIN {
                cfg.animations.entry(anim.to_string()).or_insert(ModelAnim {
                    clip: Some(clip.to_string()),
                    speed: 1.0,
                    looping,
                    loops: 1,
                    then: None,
                });
            }
            // VRM 0.x avatars face -Z; turn them toward the camera.
            if info.v0 {
                yaw += 180.0;
            }
        }
        let clip_names: Vec<String> = scene.clips.iter().map(|c| c.name.clone()).collect();
        let problems = validate(&cfg, &clip_names);
        if !problems.is_empty() {
            return Err(RenderError::Skin(format!(
                "skin {:?} ({}) has {} problem(s):\n  - {}",
                cfg.name,
                dir.display(),
                problems.len(),
                problems.join("\n  - ")
            )));
        }

        // Every animation becomes a run of global frame indices, one per 1/fps of
        // playback, so the existing frame-based AnimPlayer drives 3D unchanged.
        let fps = cfg.fps;
        let mut anims = AnimDefs::new();
        let mut frames = Vec::new();
        let mut names: Vec<_> = cfg.animations.keys().cloned().collect();
        names.sort();
        for name in names {
            let a = &cfg.animations[&name];
            let clip_name = a.clip.as_deref().unwrap_or(&name);
            let clip = scene.clip_index(clip_name);
            let duration = clip.map_or(0.0, |c| scene.clips[c].duration);
            let n = ((duration as f64 * fps / a.speed as f64).round() as usize).max(1);
            let base = frames.len() as u32;
            for i in 0..n {
                let t = if n == 1 {
                    0.0
                } else {
                    duration * i as f32 / n as f32
                };
                frames.push((clip, t));
            }
            let one: Vec<u32> = (base..base + n as u32).collect();
            let seq = if a.looping {
                one
            } else {
                let mut s = one.repeat(a.loops as usize);
                // End one-shots on the clip's final pose, not one step before it.
                if n > 1 {
                    frames.push((clip, duration));
                    s.push(base + n as u32);
                }
                s
            };
            let mut def = AnimDef::new(seq, fps, a.looping);
            def.then = a.then.clone();
            anims.add(name, def);
        }

        let rot = Mat3::from_euler(EulerRot::XYZ, cfg.pitch.to_radians(), yaw.to_radians(), 0.0);
        let keep = match cfg.view.as_str() {
            "upper" => 0.58,
            "bust" => 0.36,
            _ => 1.0,
        };
        // Avatars are framed on how they stand (plus headroom), so raised arms in one
        // animation do not shrink her in all the others; models without a humanoid are
        // framed on every pose.
        let stand: Vec<(Option<usize>, f32)> = match (&scene.vrm, anims.get(&cfg.default_anim)) {
            (Some(_), Some(def)) => def.frames.iter().map(|&i| frames[i as usize]).collect(),
            _ => Vec::new(),
        };
        let (camera, width) = fit_camera(&scene, rot, cfg.height, cfg.zoom, keep, &frames, &stand);
        let look = Look {
            shading: match cfg.shading.as_str() {
                "soft" => Shading::Soft,
                "flat" => Shading::Flat,
                _ => Shading::Toon,
            },
            outline: parse_hex(&cfg.outline).map(|c| (c, cfg.outline_width)),
            // Supersampling already averages texels; bilinear only pays off without it.
            linear_filter: !cfg.pixelated && cfg.quality == 1,
        };

        Ok(Self {
            name: cfg.name,
            author: cfg.author,
            description: cfg.description,
            persona: cfg.persona.filter(|p| !p.trim().is_empty()),
            anims,
            default_anim: cfg.default_anim,
            idle_events: cfg
                .idle_events
                .into_iter()
                .map(|e| IdleEvent {
                    anim: e.anim,
                    min_secs: e.every[0],
                    max_secs: e.every[1],
                })
                .collect(),
            width,
            height: cfg.height,
            raster: Raster::new(width, cfg.height, cfg.quality),
            scene,
            camera,
            look,
            posed: Posed::default(),
            frames,
            cache: HashMap::new(),
            cache_budget: cfg.cache_mb as usize * 1024 * 1024,
            cache_bytes: 0,
        })
    }

    /// Clip names in the model, for writing a skin.toml.
    pub fn clip_names(&self) -> Vec<(String, f32)> {
        self.scene
            .clips
            .iter()
            .map(|c| (c.name.clone(), c.duration))
            .collect()
    }

    /// Premultiplied ARGB pixels (`width` x `height`) for global frame `idx`.
    pub fn frame(&mut self, idx: u32) -> Option<Vec<u32>> {
        if let Some(p) = self.cache.get(&idx) {
            return Some(p.unpack(self.width, self.height));
        }
        let &(clip, t) = self.frames.get(idx as usize)?;
        self.scene.pose_into(clip, t, &mut self.posed);
        let px = self
            .raster
            .render(&self.scene, &self.posed, &self.camera, &self.look);
        let packed = Packed::pack(&px, self.width);
        let bytes = packed.bytes();
        if self.cache_bytes + bytes <= self.cache_budget {
            self.cache_bytes += bytes;
            self.cache.insert(idx, packed);
        }
        Some(px)
    }

    /// Bytes held by cached frames.
    pub fn cache_bytes(&self) -> usize {
        self.cache_bytes
    }
}

/// A cached frame without its transparent margins: per row, the first opaque column
/// and the pixels up to the last one. Pets are mostly empty space, so this roughly
/// halves the cache and unpacking is a fill plus a copy per row.
struct Packed {
    rows: Vec<(u32, u32)>,
    pixels: Vec<u32>,
}

impl Packed {
    fn pack(px: &[u32], width: u32) -> Self {
        let w = width as usize;
        let mut rows = Vec::with_capacity(px.len() / w.max(1));
        let mut pixels = Vec::new();
        for row in px.chunks_exact(w) {
            match (
                row.iter().position(|p| p >> 24 != 0),
                row.iter().rposition(|p| p >> 24 != 0),
            ) {
                (Some(a), Some(b)) => {
                    rows.push((a as u32, (b + 1 - a) as u32));
                    pixels.extend_from_slice(&row[a..=b]);
                }
                _ => rows.push((0, 0)),
            }
        }
        pixels.shrink_to_fit();
        Self { rows, pixels }
    }

    fn unpack(&self, width: u32, height: u32) -> Vec<u32> {
        let w = width as usize;
        let mut out = vec![0u32; w * height as usize];
        let mut src = 0;
        for (y, &(x, n)) in self.rows.iter().enumerate() {
            let (x, n) = (x as usize, n as usize);
            out[y * w + x..y * w + x + n].copy_from_slice(&self.pixels[src..src + n]);
            src += n;
        }
        out
    }

    fn bytes(&self) -> usize {
        self.pixels.len() * 4 + self.rows.len() * 8
    }
}

/// Frame the model so every pose of every animation fits. With `keep` < 1 only the top
/// `keep` of the model's height is shown (waist-up, bust) and the body runs off the
/// bottom edge; otherwise the feet stand on it. Returns the camera and picture width.
fn fit_camera(
    scene: &Scene,
    rot: Mat3,
    height: u32,
    zoom: f32,
    keep: f32,
    frames: &[(Option<usize>, f32)],
    stand: &[(Option<usize>, f32)],
) -> (Camera, u32) {
    // A few dozen samples across all clips are plenty to find the extremes.
    let step = (frames.len() / 32).max(1);
    let mut samples: Vec<(Option<usize>, f32)> = frames.iter().step_by(step).copied().collect();
    if samples.is_empty() {
        samples.push((None, 0.0));
    }
    let mut posed = Posed::default();
    // Height from the standing pose (avatars), with 12% headroom for waving hands and hops.
    let mut stand_y = None;
    if !stand.is_empty() {
        let (mut slo, mut shi) = (f32::INFINITY, f32::NEG_INFINITY);
        for &(clip, t) in stand.iter().step_by((stand.len() / 8).max(1)) {
            scene.pose_into(clip, t, &mut posed);
            for p in posed.positions.iter().flatten() {
                let y = (rot * *p).y;
                slo = slo.min(y);
                shi = shi.max(y);
            }
        }
        if slo.is_finite() && shi > slo {
            stand_y = Some((slo, shi + (shi - slo) * 0.12));
        }
    }
    // Pass 1: full extents. Pass 2 (cropped views): horizontal extents above the cut.
    let mut extents = |min_y: f32| {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for &(clip, t) in &samples {
            scene.pose_into(clip, t, &mut posed);
            for p in posed.positions.iter().flatten() {
                let v = rot * *p;
                if v.y >= min_y {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        }
        (lo, hi)
    };
    let (mut lo, mut hi) = extents(f32::NEG_INFINITY);
    if !lo.is_finite() || !hi.is_finite() {
        lo = Vec3::splat(-0.5);
        hi = Vec3::splat(0.5);
    }
    if let Some((y0, y1)) = stand_y {
        lo.y = y0;
        hi.y = y1;
    }
    let cropped = keep < 1.0;
    if cropped {
        let cut = hi.y - (hi.y - lo.y) * keep;
        let (l2, h2) = extents(cut);
        if l2.is_finite() && h2.is_finite() {
            lo = Vec3::new(l2.x, cut, l2.z);
            hi = Vec3::new(h2.x, hi.y, h2.z);
        }
    }
    let size = (hi - lo).max(Vec3::splat(1e-4));
    // Leave room for the outline and a little breathing space (not at a cropped bottom).
    let margin = 4.0;
    let bottom = if cropped { 0.0 } else { margin };
    let usable = (height as f32 - margin - bottom).max(1.0);
    let px_per_unit = usable / size.y * zoom;
    let width = ((size.x * px_per_unit + 2.0 * margin).ceil() as u32).clamp(16, height * 3);
    let center = Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5);
    let camera = Camera {
        rot,
        center,
        zoom: px_per_unit,
        anchor: Vec2::new(width as f32 * 0.5, height as f32 - bottom),
    };
    (camera, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fox_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins/fox")
    }

    fn cfg(extra: &str) -> ModelConfig {
        toml::from_str(&format!(
            "name='t'\nmodel='m.glb'\ndefault_anim='idle'\n[animations.idle]\nclip='Walk'\nlooping=true\n{extra}"
        ))
        .unwrap()
    }

    #[test]
    fn unknown_clip_lists_the_real_ones() {
        let c = cfg("[animations.happy]\nclip='Dance'\n");
        let p = validate(&c, &["Walk".into(), "Run".into()]);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(
            p[0].contains("\"Dance\"") && p[0].contains("Walk, Run"),
            "{p:?}"
        );
    }

    #[test]
    fn an_empty_clip_is_a_still_pose() {
        let c = cfg("[animations.sleep]\nclip=''\n");
        assert!(validate(&c, &["Walk".into()]).is_empty());
    }

    #[test]
    fn bad_values_are_reported() {
        let mut c = cfg("");
        c.shading = "glossy".into();
        c.outline = "black".into();
        c.fps = 0.0;
        let p = validate(&c, &["Walk".into()]);
        assert!(p.iter().any(|m| m.contains("shading")), "{p:?}");
        assert!(p.iter().any(|m| m.contains("outline")), "{p:?}");
        assert!(p.iter().any(|m| m.contains("fps")), "{p:?}");
    }

    #[test]
    fn the_fox_renders_something_and_caches_it() {
        let dir = fox_dir();
        let text = std::fs::read_to_string(dir.join("skin.toml")).unwrap();
        let mut skin = ModelSkin::load(&dir, &text).unwrap();
        let def = skin.anims.get("idle").unwrap().clone();
        let px = skin.frame(def.frames[0]).unwrap();
        assert_eq!(px.len(), (skin.width * skin.height) as usize);
        let opaque = px.iter().filter(|p| *p >> 24 == 255).count();
        assert!(opaque > px.len() / 10, "only {opaque} opaque pixels");
        // Corners stay transparent so the desktop shows through.
        assert_eq!(px[0] >> 24, 0);
        assert_eq!(skin.frame(def.frames[0]).unwrap(), px);
        assert!(skin.cache_bytes() < px.len() * 4, "packing saves space");
        assert_eq!(skin.cache.len(), 1);
    }
}
