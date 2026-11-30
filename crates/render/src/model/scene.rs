//! A glTF 2.0 file boiled down to what a desktop pet needs: triangles, a node tree,
//! skins and animation clips. Everything is decoded once at load time; posing a frame
//! is a few matrix multiplies per joint and vertex.

use std::path::Path;

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use gltf::animation::{Interpolation, Property};

use crate::sprite::RenderError;

/// Textures larger than this are downscaled at load; the pet is a couple of hundred
/// pixels tall, so anything bigger only costs memory.
const MAX_TEXTURE: u32 = 512;

#[derive(Debug, Clone)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major.
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Material {
    pub base_color: Vec4,
    pub texture: Option<usize>,
    pub double_sided: bool,
    /// Texels with alpha below this are not drawn (glTF `MASK`).
    pub alpha_cutoff: Option<f32>,
    /// glTF `BLEND`: drawn after everything else, mixed over what is behind it.
    pub blend: bool,
    /// `KHR_materials_unlit` (all VRoid models): the shading is painted into the
    /// texture, so lighting stays subtle.
    pub unlit: bool,
}

/// One glTF primitive, as an indexed triangle list.
#[derive(Debug, Clone)]
pub struct Draw {
    pub node: usize,
    /// glTF mesh index (VRM expressions address morph targets by mesh).
    pub mesh: usize,
    pub skin: Option<usize>,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    /// Per-vertex colour (glTF `COLOR_0`); empty = white.
    pub colors: Vec<Vec4>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material: Material,
    /// Morph target position offsets, one Vec per target (may be empty).
    pub targets: Vec<Vec<Vec3>>,
}

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub(crate) t: Vec3,
    pub(crate) r: Quat,
    pub(crate) s: Vec3,
    pub(crate) children: Vec<usize>,
}

#[derive(Debug, Clone)]
struct SkinData {
    joints: Vec<usize>,
    inverse_bind: Vec<Mat4>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Path3 {
    Translation,
    Rotation,
    Scale,
}

#[derive(Debug, Clone)]
pub(crate) struct Channel {
    pub(crate) node: usize,
    pub(crate) path: Path3,
    pub(crate) interp: Interpolation,
    pub(crate) times: Vec<f32>,
    /// xyz(w); cubic-spline samplers store (in-tangent, value, out-tangent) triples.
    pub(crate) values: Vec<Vec4>,
}

/// Linear keyframes for one morph target weight of one glTF mesh.
#[derive(Debug, Clone)]
pub(crate) struct MorphChannel {
    pub(crate) mesh: usize,
    pub(crate) target: usize,
    pub(crate) times: Vec<f32>,
    pub(crate) values: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    pub(crate) channels: Vec<Channel>,
    pub(crate) morphs: Vec<MorphChannel>,
}

#[derive(Debug, Clone)]
pub struct Scene {
    pub(crate) nodes: Vec<Node>,
    pub(crate) parents: Vec<Option<usize>>,
    roots: Vec<usize>,
    skins: Vec<SkinData>,
    pub draws: Vec<Draw>,
    pub clips: Vec<Clip>,
    pub textures: Vec<Texture>,
    /// Humanoid bones and expressions, for VRM avatars.
    pub vrm: Option<super::vrm::VrmInfo>,
}

/// Every vertex of every draw, posed: world-space positions and normals.
#[derive(Debug, Clone, Default)]
pub struct Posed {
    pub positions: Vec<Vec<Vec3>>,
    pub normals: Vec<Vec<Vec3>>,
}

fn err(path: &Path, msg: impl std::fmt::Display) -> RenderError {
    RenderError::Skin(format!("{}: {msg}", path.display()))
}

impl Scene {
    pub fn load(path: &Path) -> Result<Self, RenderError> {
        let bytes = std::fs::read(path)
            .map_err(|e| RenderError::Io(format!("cannot read {}: {e}", path.display())))?;
        let gltf = gltf::Gltf::from_slice(&bytes).map_err(|e| err(path, e))?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));

        let mut buffers = Vec::new();
        for b in gltf.document.buffers() {
            let data = match b.source() {
                gltf::buffer::Source::Bin => gltf
                    .blob
                    .clone()
                    .ok_or_else(|| err(path, "the GLB binary chunk is missing"))?,
                gltf::buffer::Source::Uri(uri) => load_uri(dir, uri).map_err(|e| err(path, e))?,
            };
            buffers.push(data);
        }
        let get = |b: gltf::Buffer| buffers.get(b.index()).map(|v| v.as_slice());

        let nodes: Vec<Node> = gltf
            .document
            .nodes()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                Node {
                    t: Vec3::from(t),
                    r: Quat::from_array(r).normalize(),
                    s: Vec3::from(s),
                    children: n.children().map(|c| c.index()).collect(),
                }
            })
            .collect();
        let roots = gltf
            .document
            .default_scene()
            .or_else(|| gltf.document.scenes().next())
            .map(|s| s.nodes().map(|n| n.index()).collect())
            .unwrap_or_default();

        let skins = gltf
            .document
            .skins()
            .map(|s| {
                let joints: Vec<usize> = s.joints().map(|j| j.index()).collect();
                let inverse_bind = s
                    .reader(get)
                    .read_inverse_bind_matrices()
                    .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                    .unwrap_or_else(|| vec![Mat4::IDENTITY; joints.len()]);
                SkinData {
                    joints,
                    inverse_bind,
                }
            })
            .collect();

        // Only base-colour images are drawn; VRM files also carry normal maps, matcaps and
        // thumbnails that would cost seconds to decode and megabytes to keep.
        let mut used = vec![false; gltf.document.images().len()];
        for m in gltf.document.materials() {
            if let Some(t) = m.pbr_metallic_roughness().base_color_texture() {
                used[t.texture().source().index()] = true;
            }
        }
        let mut textures = Vec::new();
        for img in gltf.document.images() {
            if !used[img.index()] {
                textures.push(None);
                continue;
            }
            let tex = match img.source() {
                gltf::image::Source::View { view, .. } => {
                    let buf = buffers
                        .get(view.buffer().index())
                        .ok_or_else(|| err(path, "image points at a missing buffer"))?;
                    let start = view.offset();
                    let end = start + view.length();
                    let slice = buf
                        .get(start..end)
                        .ok_or_else(|| err(path, "image data is out of range"))?;
                    decode_image(slice)
                }
                gltf::image::Source::Uri { uri, .. } => {
                    load_uri(dir, uri).and_then(|b| decode_image(&b))
                }
            };
            // A broken texture should not kill the pet: draw that material untextured.
            match tex {
                Ok(t) => textures.push(Some(downscale(t, MAX_TEXTURE))),
                Err(e) => {
                    eprintln!("nagatha: {}: skipping texture: {e}", path.display());
                    textures.push(None);
                }
            }
        }
        let tex_index: Vec<Option<usize>> = {
            let mut next = 0;
            textures
                .iter()
                .map(|t| {
                    t.as_ref().map(|_| {
                        next += 1;
                        next - 1
                    })
                })
                .collect()
        };
        let textures: Vec<Texture> = textures.into_iter().flatten().collect();

        let mut draws = Vec::new();
        for node in gltf.document.nodes() {
            let Some(mesh) = node.mesh() else { continue };
            for prim in mesh.primitives() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let r = prim.reader(get);
                let Some(positions) = r.read_positions() else {
                    continue;
                };
                let positions: Vec<Vec3> = positions.map(Vec3::from).collect();
                let n = positions.len();
                let indices: Vec<u32> = r
                    .read_indices()
                    .map(|i| i.into_u32().collect())
                    .unwrap_or_else(|| (0..n as u32).collect());
                let indices: Vec<u32> = indices
                    .chunks_exact(3)
                    .filter(|t| t.iter().all(|&i| (i as usize) < n))
                    .flatten()
                    .copied()
                    .collect();

                let m = prim.material();
                let pbr = m.pbr_metallic_roughness();
                let tex_info = pbr.base_color_texture();
                let tex_coord = tex_info.as_ref().map_or(0, |t| t.tex_coord());
                let uvs: Vec<Vec2> = r
                    .read_tex_coords(tex_coord)
                    .map(|t| t.into_f32().map(Vec2::from).collect())
                    .unwrap_or_default();
                let texture = tex_info.filter(|_| uvs.len() == n).and_then(|t| {
                    tex_index
                        .get(t.texture().source().index())
                        .copied()
                        .flatten()
                });
                let material = Material {
                    base_color: Vec4::from(pbr.base_color_factor()),
                    texture,
                    double_sided: m.double_sided(),
                    alpha_cutoff: match m.alpha_mode() {
                        gltf::material::AlphaMode::Mask => Some(m.alpha_cutoff().unwrap_or(0.5)),
                        _ => None,
                    },
                    blend: m.alpha_mode() == gltf::material::AlphaMode::Blend,
                    unlit: m.unlit(),
                };

                let mut normals: Vec<Vec3> = r
                    .read_normals()
                    .map(|it| it.map(Vec3::from).collect())
                    .unwrap_or_default();
                if normals.len() != n {
                    normals = smooth_normals(&positions, &indices);
                }
                let colors: Vec<Vec4> = r
                    .read_colors(0)
                    .map(|c| c.into_rgba_f32().map(Vec4::from).collect())
                    .unwrap_or_default();

                let skin = node.skin().map(|s| s.index());
                let (joints, weights) = match (skin, r.read_joints(0), r.read_weights(0)) {
                    (Some(_), Some(j), Some(w)) => {
                        let j: Vec<[u16; 4]> = j.into_u16().collect();
                        let w: Vec<[f32; 4]> = w.into_f32().collect();
                        if j.len() == n && w.len() == n {
                            (j, w)
                        } else {
                            (Vec::new(), Vec::new())
                        }
                    }
                    _ => (Vec::new(), Vec::new()),
                };
                let skin = skin.filter(|_| !joints.is_empty());
                let targets: Vec<Vec<Vec3>> = r
                    .read_morph_targets()
                    .map(|(p, _, _)| {
                        p.map(|it| it.map(Vec3::from).collect::<Vec<_>>())
                            .filter(|v| v.len() == n)
                            .unwrap_or_default()
                    })
                    .collect();

                draws.push(Draw {
                    node: node.index(),
                    mesh: mesh.index(),
                    skin,
                    positions,
                    normals,
                    uvs,
                    colors: if colors.len() == n {
                        colors
                    } else {
                        Vec::new()
                    },
                    joints,
                    weights,
                    indices,
                    material,
                    targets,
                });
            }
        }
        if draws.is_empty() {
            return Err(err(path, "the model has no triangle meshes"));
        }

        let mut clips = Vec::new();
        for (i, anim) in gltf.document.animations().enumerate() {
            let mut channels = Vec::new();
            let mut duration = 0.0f32;
            for ch in anim.channels() {
                let path3 = match ch.target().property() {
                    Property::Translation => Path3::Translation,
                    Property::Rotation => Path3::Rotation,
                    Property::Scale => Path3::Scale,
                    Property::MorphTargetWeights => continue,
                };
                let r = ch.reader(get);
                let Some(times) = r.read_inputs() else {
                    continue;
                };
                let times: Vec<f32> = times.collect();
                let values: Vec<Vec4> = match r.read_outputs() {
                    Some(gltf::animation::util::ReadOutputs::Translations(it)) => {
                        it.map(|v| Vec3::from(v).extend(0.0)).collect()
                    }
                    Some(gltf::animation::util::ReadOutputs::Scales(it)) => {
                        it.map(|v| Vec3::from(v).extend(0.0)).collect()
                    }
                    Some(gltf::animation::util::ReadOutputs::Rotations(it)) => {
                        it.into_f32().map(Vec4::from).collect()
                    }
                    _ => continue,
                };
                let interp = ch.sampler().interpolation();
                let per_key = if interp == Interpolation::CubicSpline {
                    3
                } else {
                    1
                };
                if times.is_empty() || values.len() != times.len() * per_key {
                    continue;
                }
                duration = duration.max(*times.last().unwrap_or(&0.0));
                channels.push(Channel {
                    node: ch.target().node().index(),
                    path: path3,
                    interp,
                    times,
                    values,
                });
            }
            clips.push(Clip {
                name: anim
                    .name()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("clip{i}")),
                duration,
                channels,
                morphs: Vec::new(),
            });
        }

        let mut parents = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            for &c in &n.children {
                if let Some(p) = parents.get_mut(c) {
                    *p = Some(i);
                }
            }
        }
        let vrm = super::vrm::VrmInfo::parse(&bytes, &gltf.document);

        Ok(Self {
            nodes,
            parents,
            roots,
            skins,
            draws,
            clips,
            textures,
            vrm,
        })
    }

    pub fn clip_index(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }

    /// World matrix of every node with `clip` sampled at `t` seconds (rest pose if `None`).
    pub(crate) fn globals(&self, clip: Option<usize>, t: f32) -> Vec<Mat4> {
        let mut local: Vec<(Vec3, Quat, Vec3)> =
            self.nodes.iter().map(|n| (n.t, n.r, n.s)).collect();
        if let Some(c) = clip.and_then(|c| self.clips.get(c)) {
            for ch in &c.channels {
                let Some(l) = local.get_mut(ch.node) else {
                    continue;
                };
                let v = ch.sample(t);
                match ch.path {
                    Path3::Translation => l.0 = v.truncate(),
                    Path3::Rotation => l.1 = Quat::from_vec4(v).normalize(),
                    Path3::Scale => l.2 = v.truncate(),
                }
            }
        }
        let mut out = vec![Mat4::IDENTITY; self.nodes.len()];
        let mut stack: Vec<(usize, Mat4)> =
            self.roots.iter().map(|&r| (r, Mat4::IDENTITY)).collect();
        let mut seen = vec![false; self.nodes.len()];
        while let Some((i, parent)) = stack.pop() {
            if i >= self.nodes.len() || seen[i] {
                continue;
            }
            seen[i] = true;
            let (t, r, s) = local[i];
            let m = parent * Mat4::from_scale_rotation_translation(s, r, t);
            out[i] = m;
            stack.extend(self.nodes[i].children.iter().map(|&c| (c, m)));
        }
        out
    }

    /// Pose every draw at `t` seconds into `clip`, reusing `out`'s allocations.
    pub fn pose_into(&self, clip: Option<usize>, t: f32, out: &mut Posed) {
        let g = self.globals(clip, t);
        let morphs: Vec<(usize, usize, f32)> = clip
            .and_then(|c| self.clips.get(c))
            .map(|c| {
                c.morphs
                    .iter()
                    .map(|m| (m.mesh, m.target, sample_linear(&m.times, &m.values, t)))
                    .filter(|m| m.2.abs() > 1e-3)
                    .collect()
            })
            .unwrap_or_default();
        let mut base: Vec<Vec3> = Vec::new();
        out.positions.resize_with(self.draws.len(), Vec::new);
        out.normals.resize_with(self.draws.len(), Vec::new);
        for (d, draw) in self.draws.iter().enumerate() {
            let pos = &mut out.positions[d];
            let nor = &mut out.normals[d];
            pos.clear();
            nor.clear();
            // Morph first (blink, mouth shapes), then skin the result.
            let mut src: &[Vec3] = &draw.positions;
            if morphs.iter().any(|m| m.0 == draw.mesh) {
                base.clear();
                base.extend_from_slice(&draw.positions);
                for &(_, target, w) in morphs.iter().filter(|m| m.0 == draw.mesh) {
                    if let Some(off) = draw.targets.get(target).filter(|o| !o.is_empty()) {
                        for (b, o) in base.iter_mut().zip(off) {
                            *b += *o * w;
                        }
                    }
                }
                src = &base;
            }
            match draw.skin.and_then(|s| self.skins.get(s)) {
                Some(skin) => {
                    let mats: Vec<Mat4> = skin
                        .joints
                        .iter()
                        .zip(&skin.inverse_bind)
                        .map(|(&j, ib)| g.get(j).copied().unwrap_or(Mat4::IDENTITY) * *ib)
                        .collect();
                    for ((&p, &n), (&js, &ws)) in src
                        .iter()
                        .zip(&draw.normals)
                        .zip(draw.joints.iter().zip(&draw.weights))
                    {
                        let mut m = Mat4::ZERO;
                        let mut total = 0.0;
                        for k in 0..4 {
                            if ws[k] > 0.0 {
                                if let Some(jm) = mats.get(js[k] as usize) {
                                    m += *jm * ws[k];
                                    total += ws[k];
                                }
                            }
                        }
                        if total <= 0.0 {
                            m = Mat4::IDENTITY;
                        } else if (total - 1.0).abs() > 1e-3 {
                            m *= 1.0 / total;
                        }
                        pos.push(m.transform_point3(p));
                        nor.push(m.transform_vector3(n).normalize_or_zero());
                    }
                }
                None => {
                    let m = g.get(draw.node).copied().unwrap_or(Mat4::IDENTITY);
                    pos.extend(src.iter().map(|&p| m.transform_point3(p)));
                    nor.extend(
                        draw.normals
                            .iter()
                            .map(|&n| m.transform_vector3(n).normalize_or_zero()),
                    );
                }
            }
        }
    }
}

impl Channel {
    fn sample(&self, t: f32) -> Vec4 {
        let n = self.times.len();
        let cubic = self.interp == Interpolation::CubicSpline;
        let value = |k: usize| {
            if cubic {
                self.values[k * 3 + 1]
            } else {
                self.values[k]
            }
        };
        if n == 1 || t <= self.times[0] {
            return value(0);
        }
        if t >= self.times[n - 1] {
            return value(n - 1);
        }
        let k = self
            .times
            .partition_point(|&x| x <= t)
            .saturating_sub(1)
            .min(n - 2);
        let (t0, t1) = (self.times[k], self.times[k + 1]);
        let dt = (t1 - t0).max(1e-6);
        let u = ((t - t0) / dt).clamp(0.0, 1.0);
        let rotation = matches!(self.path, Path3::Rotation);
        match self.interp {
            Interpolation::Step => value(k),
            Interpolation::Linear => {
                let (a, b) = (value(k), value(k + 1));
                if rotation {
                    let (qa, qb) = (Quat::from_vec4(a), Quat::from_vec4(b));
                    Vec4::from(qa.slerp(qb, u))
                } else {
                    a.lerp(b, u)
                }
            }
            Interpolation::CubicSpline => {
                let p0 = self.values[k * 3 + 1];
                let m0 = self.values[k * 3 + 2] * dt;
                let p1 = self.values[(k + 1) * 3 + 1];
                let m1 = self.values[(k + 1) * 3] * dt;
                let (u2, u3) = (u * u, u * u * u);
                let v = p0 * (2.0 * u3 - 3.0 * u2 + 1.0)
                    + m0 * (u3 - 2.0 * u2 + u)
                    + p1 * (-2.0 * u3 + 3.0 * u2)
                    + m1 * (u3 - u2);
                if rotation {
                    v.normalize_or_zero()
                } else {
                    v
                }
            }
        }
    }
}

fn sample_linear(times: &[f32], values: &[f32], t: f32) -> f32 {
    let n = times.len().min(values.len());
    if n == 0 {
        return 0.0;
    }
    if n == 1 || t <= times[0] {
        return values[0];
    }
    if t >= times[n - 1] {
        return values[n - 1];
    }
    let k = times
        .partition_point(|&x| x <= t)
        .saturating_sub(1)
        .min(n - 2);
    let u = ((t - times[k]) / (times[k + 1] - times[k]).max(1e-6)).clamp(0.0, 1.0);
    values[k] + (values[k + 1] - values[k]) * u
}

fn smooth_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut n = vec![Vec3::ZERO; positions.len()];
    for t in indices.chunks_exact(3) {
        let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
        let f = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        n[a] += f;
        n[b] += f;
        n[c] += f;
    }
    n.into_iter().map(|v| v.normalize_or(Vec3::Y)).collect()
}

fn load_uri(dir: &Path, uri: &str) -> Result<Vec<u8>, String> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (_, data) = rest
            .split_once(";base64,")
            .ok_or("only base64 data: URIs are supported")?;
        return base64_decode(data);
    }
    // Model files come from the internet: only relative paths inside the skin directory.
    let rel = percent_decode(uri);
    let rel_path = Path::new(&rel);
    if uri.contains("://")
        || rel_path.is_absolute()
        || rel_path.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return Err(format!(
            "refusing to read {uri:?}: files must sit next to the model"
        ));
    }
    let file = dir.join(rel_path);
    let real = file
        .canonicalize()
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let root = dir.canonicalize().map_err(|e| e.to_string())?;
    if !real.starts_with(&root) || !real.is_file() {
        return Err(format!(
            "refusing to read {uri:?}: it leaves the skin directory"
        ));
    }
    const MAX: u64 = 256 * 1024 * 1024;
    if real.metadata().map_err(|e| e.to_string())?.len() > MAX {
        return Err(format!("{uri:?} is larger than 256 MB"));
    }
    std::fs::read(&real).map_err(|e| format!("cannot read {}: {e}", real.display()))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for &c in s.as_bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        acc = (acc << 6) | val(c).ok_or("invalid base64 in data: URI")?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

fn decode_image(bytes: &[u8]) -> Result<Texture, String> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let s = crate::sprite::SpriteSheet::from_png_bytes(bytes).map_err(|e| e.to_string())?;
        return Ok(Texture {
            width: s.width,
            height: s.height,
            rgba: s.rgba,
        });
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut d = jpeg_decoder::Decoder::new(bytes);
        let px = d.decode().map_err(|e| e.to_string())?;
        let info = d.info().ok_or("JPEG has no header")?;
        let rgba = match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => px
                .chunks_exact(3)
                .flat_map(|c| [c[0], c[1], c[2], 255])
                .collect(),
            jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            other => return Err(format!("unsupported JPEG pixel format {other:?}")),
        };
        return Ok(Texture {
            width: info.width as u32,
            height: info.height as u32,
            rgba,
        });
    }
    Err("unsupported image format (PNG and JPEG work)".into())
}

/// Box-filter halving until the texture fits in `max` x `max`.
fn downscale(mut t: Texture, max: u32) -> Texture {
    while t.width > max || t.height > max {
        let (w, h) = ((t.width / 2).max(1), (t.height / 2).max(1));
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                for c in 0..4 {
                    let mut sum = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let sx = (x * 2 + dx).min(t.width - 1);
                        let sy = (y * 2 + dy).min(t.height - 1);
                        sum += t.rgba[((sy * t.width + sx) * 4 + c) as usize] as u32;
                    }
                    rgba[((y * w + x) * 4 + c) as usize] = (sum / 4) as u8;
                }
            }
        }
        t = Texture {
            width: w,
            height: h,
            rgba,
        };
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGk").unwrap(), b"hi");
    }

    #[test]
    fn model_files_cannot_reach_outside_their_directory() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins/fox");
        for uri in [
            "../blob/sheet.png",
            "/etc/passwd",
            "file:///etc/passwd",
            "%2e%2e/blob/skin.toml",
        ] {
            assert!(load_uri(&dir, uri).is_err(), "{uri} was allowed");
        }
        assert!(load_uri(&dir, "skin.toml").is_ok());
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("my%20model.bin"), "my model.bin");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn linear_rotation_is_slerped() {
        let q0 = Quat::IDENTITY;
        let q1 = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let ch = Channel {
            node: 0,
            path: Path3::Rotation,
            interp: Interpolation::Linear,
            times: vec![0.0, 1.0],
            values: vec![Vec4::from(q0), Vec4::from(q1)],
        };
        let mid = Quat::from_vec4(ch.sample(0.5));
        let want = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        assert!(mid.dot(want).abs() > 0.99999);
        // Clamped outside the key range.
        assert!(Quat::from_vec4(ch.sample(5.0)).dot(q1).abs() > 0.99999);
    }

    #[test]
    fn the_fox_loads_with_its_three_clips() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins/fox/Fox.glb");
        let s = Scene::load(&p).unwrap();
        for c in ["Survey", "Walk", "Run"] {
            assert!(s.clip_index(c).is_some(), "missing clip {c}");
        }
        assert!(!s.textures.is_empty());
        let mut posed = Posed::default();
        s.pose_into(s.clip_index("Run"), 0.3, &mut posed);
        assert_eq!(posed.positions[0].len(), s.draws[0].positions.len());
        assert!(posed.positions[0].iter().all(|p| p.is_finite()));
    }
}
