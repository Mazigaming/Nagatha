//! VRM avatars (VRoid Studio, VRoid Hub, VTuber models): humanoid bones, facial
//! expressions, and a built-in library of animations, because VRM files ship with none.
//!
//! The built-in clips are named `@idle`, `@talk`, `@wave`... (see [`BUILTIN`]) and are
//! written once against the humanoid skeleton, so they work on any VRM. They are baked
//! into ordinary keyframe clips at load time, which means they go through the same
//! sampler and frame cache as clips stored in a model.

use std::collections::HashMap;
use std::f32::consts::TAU;

use glam::{EulerRot, Quat, Vec3, Vec4};
use gltf::animation::Interpolation;
use serde_json::Value;

use super::scene::{Channel, Clip, MorphChannel, Path3, Scene};

#[derive(Debug, Clone, Default)]
pub struct VrmInfo {
    /// VRM 0.x: the model faces -Z and its bone axes are mirrored relative to 1.0.
    pub v0: bool,
    /// Humanoid bone name (VRM 1.0 spelling, e.g. `leftUpperArm`) -> node index.
    pub bones: HashMap<String, usize>,
    /// Expression name (VRM 1.0 spelling: `happy`, `aa`, `blink`...) ->
    /// (glTF mesh, morph target, weight 0..1).
    pub expressions: HashMap<String, Vec<(usize, usize, f32)>>,
    pub title: String,
    pub author: String,
    pub license: String,
}

/// VRM 0.x preset names -> VRM 1.0 names.
fn v0_expression(preset: &str) -> &str {
    match preset {
        "joy" => "happy",
        "sorrow" => "sad",
        "fun" => "relaxed",
        "a" => "aa",
        "i" => "ih",
        "u" => "ou",
        "e" => "ee",
        "o" => "oh",
        "blink_l" => "blinkLeft",
        "blink_r" => "blinkRight",
        other => other,
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

impl VrmInfo {
    /// `None` for plain glTF files.
    pub fn parse(bytes: &[u8], doc: &gltf::Document) -> Option<Self> {
        let json: &[u8] = if bytes.starts_with(b"glTF") && bytes.len() >= 20 {
            let len = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
            bytes.get(20..20 + len)?
        } else {
            bytes
        };
        let root: Value = serde_json::from_slice(json).ok()?;
        let ext = root.get("extensions")?;
        let node_mesh = |node: usize| {
            doc.nodes()
                .nth(node)
                .and_then(|n| n.mesh())
                .map(|m| m.index())
        };

        if let Some(v) = ext.get("VRMC_vrm") {
            let mut info = VrmInfo::default();
            if let Some(bones) = v.pointer("/humanoid/humanBones").and_then(Value::as_object) {
                for (name, b) in bones {
                    if let Some(n) = b.get("node").and_then(Value::as_u64) {
                        info.bones.insert(name.clone(), n as usize);
                    }
                }
            }
            for group in ["preset", "custom"] {
                let Some(map) = v
                    .pointer(&format!("/expressions/{group}"))
                    .and_then(Value::as_object)
                else {
                    continue;
                };
                for (name, e) in map {
                    let binds = e
                        .get("morphTargetBinds")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|b| {
                                    let mesh = node_mesh(b.get("node")?.as_u64()? as usize)?;
                                    let idx = b.get("index")?.as_u64()? as usize;
                                    let w = b.get("weight").and_then(Value::as_f64).unwrap_or(1.0);
                                    Some((mesh, idx, w as f32))
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    info.expressions.insert(name.clone(), binds);
                }
            }
            if let Some(m) = v.get("meta") {
                info.title = s(m, "name");
                info.author = m
                    .get("authors")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                info.license = s(m, "licenseUrl");
            }
            return Some(info);
        }

        let v = ext.get("VRM")?;
        let mut info = VrmInfo {
            v0: true,
            ..Default::default()
        };
        for b in v
            .pointer("/humanoid/humanBones")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let (Some(name), Some(n)) = (
                b.get("bone").and_then(Value::as_str),
                b.get("node").and_then(Value::as_u64),
            ) {
                info.bones.insert(name.to_string(), n as usize);
            }
        }
        for g in v
            .pointer("/blendShapeMaster/blendShapeGroups")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let binds: Vec<(usize, usize, f32)> = g
                .get("binds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|b| {
                    Some((
                        b.get("mesh")?.as_u64()? as usize,
                        b.get("index")?.as_u64()? as usize,
                        (b.get("weight").and_then(Value::as_f64).unwrap_or(100.0) / 100.0) as f32,
                    ))
                })
                .collect();
            let preset = s(g, "presetName");
            let name = s(g, "name").to_lowercase();
            if !preset.is_empty() && preset != "unknown" {
                info.expressions
                    .insert(v0_expression(&preset).to_string(), binds.clone());
            }
            if !name.is_empty() {
                info.expressions.entry(name).or_insert(binds);
            }
        }
        if let Some(m) = v.get("meta") {
            info.title = s(m, "title");
            info.author = s(m, "author");
            info.license = match s(m, "otherLicenseUrl") {
                u if !u.is_empty() => u,
                _ => s(m, "licenseName"),
            };
        }
        Some(info)
    }
}

// --- built-in animation library ----------------------------------------------------------

/// Built-in clips, with what Nagatha uses them for and whether they loop.
pub const BUILTIN: &[(&str, &str, bool)] = &[
    ("idle", "@idle", true),
    ("blink", "@blink", false),
    ("talk", "@talk", true),
    ("sleep", "@sleep", true),
    ("disappointed", "@disappointed", true),
    ("meltdown", "@meltdown", true),
    ("happy", "@happy", false),
    ("wave", "@wave", false),
    ("think", "@think", true),
    ("surprised", "@surprised", false),
    ("walk_left", "@walk_left", true),
    ("walk_right", "@walk_right", true),
    ("dance", "@dance", true),
    ("stretch", "@stretch", false),
    ("yawn", "@yawn", false),
    ("nod", "@nod", false),
    ("shake", "@shake", false),
    ("laugh", "@laugh", false),
    ("cry", "@cry", true),
    ("shrug", "@shrug", false),
    ("sit", "@sit", true),
    ("look_around", "@look_around", false),
    ("headbang", "@headbang", true),
    ("dangle", "@dangle", true),
];

/// One instant of a humanoid animation, in VRM 1.0 conventions: the character faces
/// +Z, +X is its left, +Y is up. Rotations are degrees, applied Z then Y then X in the
/// rest pose's world axes (so `leftUpperArm z = -70` lowers the left arm from T-pose).
#[derive(Default)]
struct Pose {
    rot: HashMap<&'static str, Vec3>,
    /// Hips offset as a fraction of the hips' rest height.
    hips: Vec3,
    expr: HashMap<&'static str, f32>,
}

impl Pose {
    fn r(&mut self, bone: &'static str, x: f32, y: f32, z: f32) -> &mut Self {
        *self.rot.entry(bone).or_default() += Vec3::new(x, y, z);
        self
    }
    fn e(&mut self, name: &'static str, w: f32) -> &mut Self {
        let v = self.expr.entry(name).or_default();
        *v = (*v + w).clamp(0.0, 1.0);
        self
    }
}

fn wave(t: f32, period: f32) -> f32 {
    (t / period * TAU).sin()
}

/// 0 -> 1 -> 0 eyelid curve for a blink starting at `at`.
fn blink_at(t: f32, at: f32) -> f32 {
    let d = t - at;
    if !(0.0..0.22).contains(&d) {
        0.0
    } else if d < 0.06 {
        d / 0.06
    } else if d < 0.09 {
        1.0
    } else {
        1.0 - (d - 0.09) / 0.13
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

const FINGERS: [[&str; 3]; 4] = [
    ["IndexProximal", "IndexIntermediate", "IndexDistal"],
    ["MiddleProximal", "MiddleIntermediate", "MiddleDistal"],
    ["RingProximal", "RingIntermediate", "RingDistal"],
    ["LittleProximal", "LittleIntermediate", "LittleDistal"],
];

fn finger_bone(left: bool, seg: &str) -> &'static str {
    // Leaked once per name; there are 24 of them.
    let name = format!("{}{seg}", if left { "left" } else { "right" });
    Box::leak(name.into_boxed_str())
}

/// Arms down, relaxed hands, breathing. Every clip starts from this.
fn base(p: &mut Pose, t: f32, breathe: f32, fingers: &[(&'static str, &'static str, f32)]) {
    let b = wave(t, breathe);
    p.r("leftUpperArm", -4.0, 0.0, -71.0 + 1.2 * b)
        .r("rightUpperArm", -4.0, 0.0, 71.0 - 1.2 * b)
        .r("leftLowerArm", 0.0, -14.0, 0.0)
        .r("rightLowerArm", 0.0, 14.0, 0.0)
        .r("leftHand", 0.0, -6.0, 0.0)
        .r("rightHand", 0.0, 6.0, 0.0)
        .r("chest", -1.2 * b, 0.0, 0.0)
        .r("upperChest", -0.8 * b, 0.0, 0.0)
        .r("leftShoulder", 0.0, 0.0, 1.0 * b)
        .r("rightShoulder", 0.0, 0.0, -b);
    for &(l, r, a) in fingers {
        p.r(l, 0.0, 0.0, -a).r(r, 0.0, 0.0, a);
    }
}

fn relaxed_fingers() -> Vec<(&'static str, &'static str, f32)> {
    let mut v = Vec::new();
    for (i, f) in FINGERS.iter().enumerate() {
        for (j, seg) in f.iter().enumerate() {
            let a = [10.0 + 4.0 * i as f32, 18.0, 10.0][j];
            v.push((finger_bone(true, seg), finger_bone(false, seg), a));
        }
    }
    v
}

fn fist_fingers() -> Vec<(&'static str, &'static str, f32)> {
    let mut v = Vec::new();
    for f in FINGERS.iter() {
        for seg in f.iter() {
            v.push((finger_bone(true, seg), finger_bone(false, seg), 70.0));
        }
    }
    v
}

type PoseFn = fn(&mut Pose, f32, &Hands);

struct Hands {
    relaxed: Vec<(&'static str, &'static str, f32)>,
    fist: Vec<(&'static str, &'static str, f32)>,
}

fn idle(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    p.r(
        "head",
        2.0 * wave(t + 1.0, 4.0),
        7.0 * wave(t, 8.0),
        1.5 * wave(t, 8.0),
    )
    .r("neck", 0.0, 3.0 * wave(t, 8.0), 0.0)
    .r("hips", 0.0, 0.0, 1.2 * wave(t, 8.0))
    .r("spine", 0.0, 0.0, -1.2 * wave(t, 8.0))
    .e("relaxed", 0.25);
    let bl = blink_at(t, 1.6)
        .max(blink_at(t, 4.9))
        .max(blink_at(t, 5.25));
    p.e("blink", bl);
}

fn blink(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    p.e("relaxed", 0.25).e("blink", blink_at(t, 0.0));
}

fn talk(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    // Syllables: a vowel shape every 0.2 s, opening and closing.
    const VOWELS: [&str; 7] = ["aa", "oh", "ih", "aa", "ee", "ou", "aa"];
    let syl = (t / 0.2) as usize;
    let phase = (t / 0.2).fract();
    let open = (phase * std::f32::consts::PI).sin() * if syl % 5 == 4 { 0.3 } else { 0.85 };
    p.e(VOWELS[syl % VOWELS.len()], open);
    let gesture = 0.5 + 0.5 * wave(t, 2.0);
    p.r(
        "head",
        3.0 * wave(t, 1.0).abs() - 1.0,
        4.0 * wave(t, 4.0),
        2.0 * wave(t, 2.0),
    )
    .r("rightUpperArm", -14.0 * gesture, 0.0, -6.0 * gesture)
    .r("rightLowerArm", 0.0, 30.0 * gesture, 0.0)
    .e("relaxed", 0.35)
    .e("blink", blink_at(t, 2.3));
}

fn sleep(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 6.0, &h.relaxed);
    let b = wave(t, 6.0);
    p.r("head", 18.0 + 2.0 * b, 0.0, 12.0)
        .r("neck", 8.0, 0.0, 3.0)
        .r("spine", 4.0, 0.0, 0.0)
        .r("leftShoulder", 0.0, 0.0, -3.0)
        .r("rightShoulder", 0.0, 0.0, 3.0)
        .e("blink", 1.0)
        .e("oh", 0.12 + 0.06 * b);
}

fn disappointed(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    p.r("head", 14.0, 12.0 * wave(t, 2.0), 0.0)
        .r("neck", 5.0, 0.0, 0.0)
        .r("spine", 6.0, 0.0, 0.0)
        .r("leftShoulder", 0.0, 0.0, -6.0)
        .r("rightShoulder", 0.0, 0.0, 6.0)
        .e("sad", 0.85)
        .e("blink", blink_at(t, 3.0) * 0.6);
}

fn meltdown(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 1.0, &h.fist);
    let flail = wave(t, 0.4);
    p.r("leftUpperArm", 0.0, 0.0, 85.0 + 20.0 * flail)
        .r("rightUpperArm", 0.0, 0.0, -85.0 + 20.0 * flail)
        .r("leftLowerArm", 0.0, 0.0, 60.0 + 20.0 * flail)
        .r("rightLowerArm", 0.0, 0.0, -60.0 + 20.0 * flail)
        .r("head", -6.0, 12.0 * wave(t, 0.25), 0.0)
        .r("hips", 0.0, 0.0, 3.0 * wave(t, 0.2))
        .r("spine", 0.0, 0.0, -3.0 * wave(t, 0.2))
        .e("angry", 1.0)
        .e("aa", 0.55 + 0.3 * wave(t, 0.2).abs());
}

fn happy(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.fist);
    let hop = wave(t, 0.8).max(0.0);
    let up = smooth(t / 0.2) * smooth((1.6 - t) / 0.2);
    p.hips = Vec3::new(0.0, 0.07 * hop, 0.0);
    p.r("leftUpperArm", 0.0, 0.0, 30.0 * up)
        .r("rightUpperArm", 0.0, 0.0, -30.0 * up)
        .r("leftLowerArm", 0.0, 0.0, 100.0 * up)
        .r("rightLowerArm", 0.0, 0.0, -100.0 * up)
        .r("head", -5.0 * hop, 0.0, 4.0 * wave(t, 1.6))
        .r("leftUpperLeg", -10.0 * hop, 0.0, 0.0)
        .r("rightUpperLeg", -10.0 * hop, 0.0, 0.0)
        .r("leftLowerLeg", 20.0 * hop, 0.0, 0.0)
        .r("rightLowerLeg", 20.0 * hop, 0.0, 0.0)
        .e("happy", 1.0);
}

fn wave_hello(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    let up = smooth(t / 0.35) * smooth((2.4 - t) / 0.35);
    let sway = wave(t, 0.6);
    // Release the relaxed curl so the waving hand is open.
    for &(_, r, a) in &h.relaxed {
        p.r(r, 0.0, 0.0, -a * up);
    }
    p.r("rightUpperArm", -10.0 * up, 0.0, -95.0 * up)
        .r("rightLowerArm", 0.0, -14.0 * up, (-75.0 + 18.0 * sway) * up)
        // Twist the wrist so the open palm faces the viewer, not its edge.
        .r("rightHand", -90.0 * up, 0.0, 0.0)
        .r("head", 0.0, -6.0 * up, 6.0 * up)
        .e("happy", 0.0)
        .e("relaxed", 0.7)
        .e("aa", 0.25 * up);
}

fn think(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    p.r("rightUpperArm", -40.0, 0.0, -10.0)
        .r("rightLowerArm", 0.0, 125.0, 0.0)
        .r("rightHand", 0.0, 0.0, 20.0)
        .r("head", -8.0 + 1.5 * wave(t, 4.0), 6.0, 10.0)
        .r("leftEye", -10.0, 8.0 * wave(t, 4.0), 0.0)
        .r("rightEye", -10.0, 8.0 * wave(t, 4.0), 0.0)
        .e("ou", 0.25)
        .e("blink", blink_at(t, 2.8));
}

fn surprised(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    let k = smooth(t / 0.12) * smooth((1.0 - t) / 0.3);
    p.hips = Vec3::new(0.0, 0.03 * k, -0.02 * k);
    p.r("leftUpperArm", -10.0 * k, 0.0, 25.0 * k)
        .r("rightUpperArm", -10.0 * k, 0.0, -25.0 * k)
        .r("leftLowerArm", 0.0, -40.0 * k, 0.0)
        .r("rightLowerArm", 0.0, 40.0 * k, 0.0)
        .r("leftShoulder", 0.0, 0.0, 8.0 * k)
        .r("rightShoulder", 0.0, 0.0, -8.0 * k)
        .r("head", -8.0 * k, 0.0, 0.0)
        .r("spine", -4.0 * k, 0.0, 0.0)
        .e("surprised", k)
        .e("oh", 0.4 * k);
}

/// Ease in over `fade_in` seconds and out over the last `fade_out` of `dur`.
fn envelope(t: f32, dur: f32, fade_in: f32, fade_out: f32) -> f32 {
    smooth(t / fade_in) * smooth((dur - t) / fade_out)
}

/// Walking in place, turned toward the screen edge she is heading for (`dir` +1 = right).
fn walk(p: &mut Pose, t: f32, h: &Hands, dir: f32) {
    base(p, t, 1.0, &h.relaxed);
    let s = wave(t, 1.0);
    p.hips = Vec3::new(0.0, 0.025 * wave(t, 0.5).abs(), 0.0);
    p.r("hips", 0.0, 62.0 * dir, 0.0)
        // ...but she keeps an eye on you.
        .r("head", 0.0, -22.0 * dir, 0.0)
        .r("leftUpperLeg", -26.0 * s, 0.0, 0.0)
        .r("rightUpperLeg", 26.0 * s, 0.0, 0.0)
        .r("leftLowerLeg", 8.0 + 34.0 * (-s).max(0.0), 0.0, 0.0)
        .r("rightLowerLeg", 8.0 + 34.0 * s.max(0.0), 0.0, 0.0)
        .r("leftUpperArm", 18.0 * s, 0.0, 0.0)
        .r("rightUpperArm", -18.0 * s, 0.0, 0.0)
        .r("spine", 0.0, -6.0 * s * dir, 0.0)
        .e("relaxed", 0.3);
}

fn walk_left(p: &mut Pose, t: f32, h: &Hands) {
    walk(p, t, h, -1.0);
}

fn walk_right(p: &mut Pose, t: f32, h: &Hands) {
    walk(p, t, h, 1.0);
}

fn dance(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 1.2, &h.fist);
    let (sway, beat) = (wave(t, 1.2), wave(t, 0.6));
    p.hips = Vec3::new(0.0, 0.02 * beat.abs(), 0.0);
    p.r("hips", 0.0, 10.0 * wave(t, 2.4), 6.0 * sway)
        .r("spine", 0.0, 0.0, -4.0 * sway)
        .r("leftUpperArm", 0.0, 0.0, 70.0 * sway.max(0.0))
        .r("rightUpperArm", 0.0, 0.0, -70.0 * (-sway).max(0.0))
        .r("leftLowerArm", 0.0, 0.0, 60.0 * sway.max(0.0))
        .r("rightLowerArm", 0.0, 0.0, -60.0 * (-sway).max(0.0))
        .r("head", 5.0 * beat, 0.0, 7.0 * sway)
        .r("leftUpperLeg", -8.0 * sway.max(0.0), 0.0, 0.0)
        .r("rightUpperLeg", -8.0 * (-sway).max(0.0), 0.0, 0.0)
        .r("leftLowerLeg", 14.0 * sway.max(0.0), 0.0, 0.0)
        .r("rightLowerLeg", 14.0 * (-sway).max(0.0), 0.0, 0.0)
        .e("relaxed", 0.8)
        .e("aa", 0.15 + 0.15 * beat.abs());
}

fn stretch(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    let k = envelope(t, 2.6, 0.6, 0.6);
    p.r("leftUpperArm", -10.0 * k, 0.0, 118.0 * k)
        .r("rightUpperArm", -10.0 * k, 0.0, -118.0 * k)
        .r("leftLowerArm", 0.0, 0.0, 30.0 * k)
        .r("rightLowerArm", 0.0, 0.0, -30.0 * k)
        .r("spine", -7.0 * k, 0.0, 0.0)
        .r("chest", -5.0 * k, 0.0, 0.0)
        .r("head", -12.0 * k, 0.0, 0.0)
        .e("blink", k)
        .e("oh", 0.6 * k);
}

fn yawn(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    let k = envelope(t, 2.2, 0.4, 0.5);
    p.r("rightUpperArm", -42.0 * k, 0.0, -14.0 * k)
        .r("rightLowerArm", 0.0, 132.0 * k, 0.0)
        .r("rightHand", 0.0, 0.0, 15.0 * k)
        .r("head", -10.0 * k, 0.0, 6.0 * k)
        .r("spine", -3.0 * k, 0.0, 0.0)
        .e("oh", 0.9 * k)
        .e("blink", 0.85 * k);
}

fn nod(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    let k = envelope(t, 1.2, 0.1, 0.25);
    p.r("head", 12.0 * wave(t, 0.4).max(0.0) * k, 0.0, 0.0)
        .r("neck", 4.0 * wave(t, 0.4).max(0.0) * k, 0.0, 0.0)
        .e("relaxed", 0.6);
}

fn shake(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    let k = envelope(t, 1.2, 0.1, 0.25);
    p.r("head", 3.0 * k, 16.0 * wave(t, 0.4) * k, 0.0)
        .r("neck", 0.0, 5.0 * wave(t, 0.4) * k, 0.0)
        .e("sad", 0.35 * k)
        .e("angry", 0.2 * k);
}

fn laugh(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    let k = envelope(t, 1.6, 0.15, 0.4);
    let ha = wave(t, 0.2).abs();
    p.r("spine", -6.0 * k, 0.0, 0.0)
        .r("head", -10.0 * k, 0.0, 4.0 * k)
        .r("leftShoulder", 0.0, 0.0, 4.0 * ha * k)
        .r("rightShoulder", 0.0, 0.0, -4.0 * ha * k)
        .r("leftUpperArm", -20.0 * k, 0.0, 10.0 * k)
        .r("leftLowerArm", 0.0, -70.0 * k, 0.0)
        .e("happy", k)
        .e("aa", 0.7 * ha * k);
}

fn cry(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 3.0, &h.relaxed);
    let sob = wave(t, 0.3);
    p.r("leftUpperArm", -45.0, 0.0, 35.0)
        .r("rightUpperArm", -45.0, 0.0, -35.0)
        .r("leftLowerArm", 0.0, -140.0, 0.0)
        .r("rightLowerArm", 0.0, 140.0, 0.0)
        .r("head", 15.0, 0.0, 0.0)
        .r("spine", 8.0, 0.0, 0.0)
        .r("leftShoulder", 0.0, 0.0, 3.0 * sob)
        .r("rightShoulder", 0.0, 0.0, -3.0 * sob)
        .e("sad", 1.0)
        .e("blink", 0.6);
}

fn shrug(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 4.0, &h.relaxed);
    let k = envelope(t, 1.4, 0.25, 0.35);
    p.r("leftShoulder", 0.0, 0.0, 12.0 * k)
        .r("rightShoulder", 0.0, 0.0, -12.0 * k)
        .r("leftUpperArm", 0.0, 0.0, 18.0 * k)
        .r("rightUpperArm", 0.0, 0.0, -18.0 * k)
        .r("leftLowerArm", 0.0, -75.0 * k, 0.0)
        .r("rightLowerArm", 0.0, 75.0 * k, 0.0)
        .r("leftHand", 60.0 * k, 0.0, 0.0)
        .r("rightHand", 60.0 * k, 0.0, 0.0)
        .r("head", 0.0, 0.0, 10.0 * k)
        .e("relaxed", 0.4)
        .e("ou", 0.2 * k);
}

fn sit(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 6.0, &h.relaxed);
    p.hips = Vec3::new(0.0, -0.46, 0.0);
    p.r("leftUpperLeg", -82.0, 0.0, -4.0)
        .r("rightUpperLeg", -82.0, 0.0, 4.0)
        .r("leftLowerLeg", 84.0, 0.0, 0.0)
        .r("rightLowerLeg", 84.0, 0.0, 0.0)
        .r("leftUpperArm", -32.0, 0.0, 8.0)
        .r("rightUpperArm", -32.0, 0.0, -8.0)
        .r("leftLowerArm", 0.0, -30.0, 0.0)
        .r("rightLowerArm", 0.0, 30.0, 0.0)
        .r("spine", 4.0, 0.0, 0.0)
        .r("head", 3.0, 10.0 * wave(t, 6.0), 0.0)
        .e("relaxed", 0.3)
        .e("blink", blink_at(t, 2.0).max(blink_at(t, 4.4)));
}

fn look_around(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 3.0, &h.relaxed);
    let l = wave(t, 3.0);
    p.r("head", 0.0, 30.0 * l, 0.0)
        .r("neck", 0.0, 10.0 * l, 0.0)
        .r("leftEye", 0.0, 14.0 * l, 0.0)
        .r("rightEye", 0.0, 14.0 * l, 0.0)
        .e("blink", blink_at(t, 1.45));
}

fn headbang(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 0.7, &h.fist);
    // ~170 BPM: one bang every 0.35 s.
    let bang = wave(t, 0.35);
    let pump = wave(t, 0.7).max(0.0);
    p.hips = Vec3::new(0.0, 0.015 * bang.abs(), 0.0);
    p.r("head", 10.0 + 16.0 * bang, 0.0, 0.0)
        .r("neck", 6.0 * bang, 0.0, 0.0)
        .r("spine", 4.0 + 4.0 * bang, 0.0, 0.0)
        .r("chest", 3.0 * bang, 0.0, 0.0)
        .r("rightUpperArm", -30.0 * pump, 0.0, -100.0 * pump)
        .r("rightLowerArm", 0.0, 0.0, -50.0 * pump)
        .r("leftLowerArm", 0.0, -30.0, 0.0)
        .r("leftUpperLeg", -6.0 * bang.max(0.0), 0.0, 0.0)
        .r("leftLowerLeg", 10.0 * bang.max(0.0), 0.0, 0.0)
        .e("angry", 0.35)
        .e("aa", 0.25 + 0.2 * bang.abs());
}

/// Picked up by the scruff: limp arms, kicking legs, swinging.
fn dangle(p: &mut Pose, t: f32, h: &Hands) {
    base(p, t, 1.2, &h.relaxed);
    let swing = wave(t, 1.2);
    let kick = wave(t, 0.6);
    p.r("hips", 4.0, 0.0, 7.0 * swing)
        .r("spine", 3.0, 0.0, -3.0 * swing)
        .r("head", 12.0, 0.0, -6.0 * swing)
        .r("leftShoulder", 0.0, 0.0, 6.0)
        .r("rightShoulder", 0.0, 0.0, -6.0)
        .r("leftUpperArm", -12.0, 0.0, 4.0 * swing)
        .r("rightUpperArm", -12.0, 0.0, 4.0 * swing)
        .r("leftLowerArm", 0.0, -25.0, 0.0)
        .r("rightLowerArm", 0.0, 25.0, 0.0)
        .r("leftUpperLeg", -14.0 * kick, 0.0, -3.0)
        .r("rightUpperLeg", 14.0 * kick, 0.0, 3.0)
        .r("leftLowerLeg", 10.0 + 25.0 * kick.max(0.0), 0.0, 0.0)
        .r("rightLowerLeg", 10.0 + 25.0 * (-kick).max(0.0), 0.0, 0.0)
        .r("leftFoot", 25.0, 0.0, 0.0)
        .r("rightFoot", 25.0, 0.0, 0.0)
        .e("surprised", 0.45)
        .e("oh", 0.3);
}

const CLIPS: &[(&str, f32, PoseFn)] = &[
    ("@idle", 8.0, idle),
    ("@blink", 0.25, blink),
    ("@talk", 4.0, talk),
    ("@sleep", 6.0, sleep),
    ("@disappointed", 4.0, disappointed),
    ("@meltdown", 2.0, meltdown),
    ("@happy", 1.6, happy),
    ("@wave", 2.4, wave_hello),
    ("@think", 4.0, think),
    ("@surprised", 1.0, surprised),
    ("@walk_left", 1.0, walk_left),
    ("@walk_right", 1.0, walk_right),
    ("@dance", 2.4, dance),
    ("@stretch", 2.6, stretch),
    ("@yawn", 2.2, yawn),
    ("@nod", 1.2, nod),
    ("@shake", 1.2, shake),
    ("@laugh", 1.6, laugh),
    ("@cry", 3.0, cry),
    ("@shrug", 1.4, shrug),
    ("@sit", 6.0, sit),
    ("@look_around", 3.0, look_around),
    ("@headbang", 2.8, headbang),
    ("@dangle", 2.4, dangle),
];

/// Bake the built-in library into keyframe clips for `scene`'s humanoid.
pub fn builtin_clips(scene: &Scene, vrm: &VrmInfo) -> Vec<Clip> {
    const RATE: f32 = 30.0;
    let rest = scene.globals(None, 0.0);
    let rest_rot = |i: usize| rest[i].to_scale_rotation_translation().1;
    let parent_rot = |i: usize| scene.parents[i].map_or(Quat::IDENTITY, rest_rot);
    let hips_node = vrm.bones.get("hips").copied();
    let hips_height = hips_node.map_or(1.0, |h| rest[h].w_axis.y.abs().max(0.1));
    let hands = Hands {
        relaxed: relaxed_fingers(),
        fist: fist_fingers(),
    };

    let mirror = |q: Quat| {
        if vrm.v0 {
            Quat::from_xyzw(-q.x, q.y, -q.z, q.w)
        } else {
            q
        }
    };
    let mirror_v = |v: Vec3| {
        if vrm.v0 {
            Vec3::new(-v.x, v.y, -v.z)
        } else {
            v
        }
    };

    let mut out = Vec::new();
    for &(name, duration, f) in CLIPS {
        let n = (duration * RATE).round().max(1.0) as usize;
        let times: Vec<f32> = (0..=n).map(|k| duration * k as f32 / n as f32).collect();
        let poses: Vec<Pose> = times
            .iter()
            .map(|&t| {
                let mut p = Pose::default();
                f(&mut p, t, &hands);
                p
            })
            .collect();

        let mut bones: Vec<&'static str> =
            poses.iter().flat_map(|p| p.rot.keys().copied()).collect();
        bones.sort_unstable();
        bones.dedup();
        let mut channels = Vec::new();
        for bone in bones {
            let Some(&node) = vrm.bones.get(bone) else {
                continue;
            };
            let Some(rest_local) = scene.nodes.get(node).map(|n| n.r) else {
                continue;
            };
            let pr = parent_rot(node);
            let values = poses
                .iter()
                .map(|p| {
                    let e = p.rot.get(bone).copied().unwrap_or_default();
                    let delta = mirror(Quat::from_euler(
                        EulerRot::XYZ,
                        e.x.to_radians(),
                        e.y.to_radians(),
                        e.z.to_radians(),
                    ));
                    // Rotate in the rest pose's world axes, whatever the bone's own axes are.
                    Vec4::from((pr.inverse() * delta * pr * rest_local).normalize())
                })
                .collect();
            channels.push(Channel {
                node,
                path: Path3::Rotation,
                interp: Interpolation::Linear,
                times: times.clone(),
                values,
            });
        }
        if let Some(h) = hips_node.filter(|_| poses.iter().any(|p| p.hips != Vec3::ZERO)) {
            let rest_t = scene.nodes[h].t;
            let pr = parent_rot(h);
            channels.push(Channel {
                node: h,
                path: Path3::Translation,
                interp: Interpolation::Linear,
                times: times.clone(),
                values: poses
                    .iter()
                    .map(|p| (rest_t + pr.inverse() * mirror_v(p.hips * hips_height)).extend(0.0))
                    .collect(),
            });
        }

        let mut morph: HashMap<(usize, usize), Vec<f32>> = HashMap::new();
        for (k, p) in poses.iter().enumerate() {
            for (&expr, &w) in &p.expr {
                for &(mesh, target, bw) in vrm.expressions.get(expr).into_iter().flatten() {
                    let v = morph
                        .entry((mesh, target))
                        .or_insert_with(|| vec![0.0; poses.len()]);
                    v[k] = (v[k] + w * bw).clamp(0.0, 1.0);
                }
            }
        }
        let morphs = morph
            .into_iter()
            .map(|((mesh, target), values)| MorphChannel {
                mesh,
                target,
                times: times.clone(),
                values,
            })
            .collect();

        out.push(Clip {
            name: name.to_string(),
            duration,
            channels,
            morphs,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blink_closes_and_reopens() {
        assert_eq!(blink_at(0.0, 1.0), 0.0);
        assert_eq!(blink_at(1.07, 1.0), 1.0);
        assert!(blink_at(1.15, 1.0) > 0.0 && blink_at(1.15, 1.0) < 1.0);
        assert_eq!(blink_at(1.3, 1.0), 0.0);
    }

    #[test]
    fn looping_clips_end_where_they_start() {
        let hands = Hands {
            relaxed: relaxed_fingers(),
            fist: fist_fingers(),
        };
        for &(name, dur, f) in CLIPS {
            let looping = BUILTIN.iter().any(|b| b.1 == name && b.2);
            if !looping {
                continue;
            }
            let (mut a, mut b) = (Pose::default(), Pose::default());
            f(&mut a, 0.0, &hands);
            f(&mut b, dur, &hands);
            for (bone, ra) in &a.rot {
                let rb = b.rot.get(bone).copied().unwrap_or_default();
                assert!(
                    (*ra - rb).length() < 0.5,
                    "{name}: {bone} jumps {ra} -> {rb}"
                );
            }
        }
    }

    #[test]
    fn v0_presets_are_renamed() {
        assert_eq!(v0_expression("joy"), "happy");
        assert_eq!(v0_expression("a"), "aa");
        assert_eq!(v0_expression("angry"), "angry");
    }
}
