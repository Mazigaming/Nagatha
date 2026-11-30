//! A tiny CPU triangle rasterizer: orthographic camera, depth buffer, textured
//! triangles, toon or soft lighting, supersampled edges and an optional outline.
//! A low-poly pet at ~200 px renders in well under a millisecond, so a GPU context
//! (and the memory and wakeups that come with it) is not worth having.

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

use super::scene::{Material, Posed, Scene, Texture};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shading {
    /// Two flat bands plus a rim light: reads well at small sizes.
    Toon,
    /// Smooth diffuse lighting.
    Soft,
    /// Texture and base colour only.
    Flat,
}

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub shading: Shading,
    /// `0xRRGGBB` and width in output pixels; `None` = no outline.
    pub outline: Option<(u32, u32)>,
    pub linear_filter: bool,
}

/// Where the model sits in the picture: world -> output pixels.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    /// World -> view rotation (the camera looks down -Z, +Y is up).
    pub rot: Mat3,
    /// View-space point that lands on `anchor`.
    pub center: Vec3,
    /// Output pixels per world unit.
    pub zoom: f32,
    /// Output-pixel position of `center`.
    pub anchor: Vec2,
}

pub struct Raster {
    pub width: u32,
    pub height: u32,
    ss: u32,
    color: Vec<u32>,
    depth: Vec<f32>,
    screen: Vec<Vec3>,
    vnorm: Vec<Vec3>,
}

impl Raster {
    /// `ss` = supersampling factor per axis (1 = none, 2 = 4 samples per pixel).
    pub fn new(width: u32, height: u32, ss: u32) -> Self {
        let ss = ss.clamp(1, 4);
        let n = (width * ss * height * ss) as usize;
        Self {
            width,
            height,
            ss,
            color: vec![0; n],
            depth: vec![f32::INFINITY; n],
            screen: Vec::new(),
            vnorm: Vec::new(),
        }
    }

    /// Render one posed frame. Returns `width * height` premultiplied ARGB pixels.
    pub fn render(&mut self, scene: &Scene, posed: &Posed, cam: &Camera, look: &Look) -> Vec<u32> {
        self.color.fill(0);
        self.depth.fill(f32::INFINITY);
        let ss = self.ss as f32;
        let to_view = Mat4::from_mat3(cam.rot);

        // Opaque and cut-out draws first, then blended ones over them.
        let order = (0..scene.draws.len())
            .filter(|&d| !scene.draws[d].material.blend)
            .chain((0..scene.draws.len()).filter(|&d| scene.draws[d].material.blend));
        for d in order {
            let draw = &scene.draws[d];
            let (Some(pos), Some(nor)) = (posed.positions.get(d), posed.normals.get(d)) else {
                continue;
            };
            self.screen.clear();
            self.vnorm.clear();
            for &p in pos {
                let v = to_view.transform_point3(p) - cam.center;
                self.screen.push(Vec3::new(
                    (cam.anchor.x + v.x * cam.zoom) * ss,
                    (cam.anchor.y - v.y * cam.zoom) * ss,
                    -v.z,
                ));
            }
            // Light terms once per vertex; back faces only flip the diffuse sign.
            self.vnorm
                .extend(nor.iter().map(|&n| light_terms(cam.rot * n).extend(0.0)));
            let (fw, fh) = (
                (self.width * self.ss) as f32,
                (self.height * self.ss) as f32,
            );

            let mat = &draw.material;
            let tex = mat.texture.and_then(|t| scene.textures.get(t));
            let has_uv = tex.is_some() && draw.uvs.len() == pos.len();
            let has_col = draw.colors.len() == pos.len();

            for tri in draw.indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                let (a, b, c) = (self.screen[i0], self.screen[i1], self.screen[i2]);
                // Cheap rejects before any setup: off the picture (the legs in a waist-up
                // view), or too small to cover a single sample centre.
                let (x0, x1) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
                let (y0, y1) = (a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y));
                if x1 < 0.0 || y1 < 0.0 || x0 > fw || y0 > fh {
                    continue;
                }
                if (x0 - 0.5).ceil() > (x1 - 0.5).floor() || (y0 - 0.5).ceil() > (y1 - 0.5).floor()
                {
                    continue;
                }
                let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                if area.abs() < 1e-8 {
                    continue;
                }
                // glTF front faces are counter-clockwise; the screen's Y points down.
                let back = area > 0.0;
                if back && !mat.double_sided {
                    continue;
                }
                let light = |i: usize| {
                    let v = self.vnorm[i];
                    Vec2::new(if back { -v.x } else { v.x }, v.y)
                };
                let l = [light(i0), light(i1), light(i2)];
                let uv = if has_uv {
                    [draw.uvs[i0], draw.uvs[i1], draw.uvs[i2]]
                } else {
                    [Vec2::ZERO; 3]
                };
                let col = if has_col {
                    [draw.colors[i0], draw.colors[i1], draw.colors[i2]]
                } else {
                    [Vec4::ONE; 3]
                };
                let tri = Tri {
                    v: [a, b, c],
                    area,
                    light: l,
                    uv,
                    col,
                    has_col,
                };
                self.fill(&tri, tex.filter(|_| has_uv), mat, look);
            }
        }

        let mut out = self.downsample();
        if let Some((rgb, w)) = look.outline {
            outline(&mut out, self.width, self.height, rgb, w);
        }
        out
    }

    fn fill(&mut self, t: &Tri, tex: Option<&Texture>, mat: &Material, look: &Look) {
        let blend = mat.blend;
        let (w, h) = (
            (self.width * self.ss) as i32,
            (self.height * self.ss) as i32,
        );
        let [a, b, c] = t.v;
        let x0 = (a.x.min(b.x).min(c.x).floor() as i32).max(0);
        let x1 = (a.x.max(b.x).max(c.x).ceil() as i32).min(w - 1);
        let y0 = (a.y.min(b.y).min(c.y).floor() as i32).max(0);
        let y1 = (a.y.max(b.y).max(c.y).ceil() as i32).min(h - 1);
        if x0 > x1 || y0 > y1 {
            return;
        }
        // Edge functions, normalised so "inside" is >= 0 for either winding.
        let inv = 1.0 / t.area;
        let edge = |p: Vec3, q: Vec3| {
            let (dx, dy) = ((q.y - p.y) * -inv, (q.x - p.x) * inv);
            let at = move |x: f32, y: f32| dx * (x - p.x) + dy * (y - p.y);
            (dx, at)
        };
        let (d0, e0) = edge(b, c);
        let (d1, e1) = edge(c, a);
        let (d2, e2) = edge(a, b);

        for y in y0..=y1 {
            let py = y as f32 + 0.5;
            // Solve each edge for the x range where it is >= 0, so only pixels inside
            // the triangle are visited (the bounding box is mostly empty for thin ones).
            let (mut lo, mut hi) = (x0 as f32 + 0.5, x1 as f32 + 0.5);
            for (d, e) in [(d0, &e0), (d1, &e1), (d2, &e2)] {
                let at_lo = e(lo, py);
                if d.abs() < 1e-12 {
                    if at_lo < 0.0 {
                        hi = lo - 1.0;
                    }
                } else {
                    let cross = lo - at_lo / d;
                    if d > 0.0 {
                        lo = lo.max(cross);
                    } else {
                        hi = hi.min(cross);
                    }
                }
            }
            if lo > hi {
                continue;
            }
            // Back to pixel indices: first/last pixel centre inside [lo, hi].
            let xs = ((lo - 0.5).ceil() as i32).max(x0);
            let xe = ((hi - 0.5).floor() as i32).min(x1);
            let px = xs as f32 + 0.5;
            let (mut w0, mut w1, mut w2) = (e0(px, py), e1(px, py), e2(px, py));
            let row = (y * w) as usize;
            for x in xs..=xe {
                // Guard against rounding at the span ends.
                if w0 >= -1e-6 && w1 >= -1e-6 && w2 >= -1e-6 {
                    let z = w0 * a.z + w1 * b.z + w2 * c.z;
                    let i = row + x as usize;
                    if z < self.depth[i] {
                        if let Some((px, a)) = shade(t, [w0, w1, w2], tex, mat, look) {
                            if !blend {
                                self.depth[i] = z;
                                self.color[i] = px;
                            } else if a > 0.004 {
                                // Premultiplied "over"; blended surfaces do not write depth.
                                self.color[i] = over(px, a, self.color[i]);
                            }
                        }
                    }
                }
                w0 += d0;
                w1 += d1;
                w2 += d2;
            }
        }
    }

    /// Box-filter the supersampled buffer down to premultiplied ARGB.
    fn downsample(&self) -> Vec<u32> {
        let ss = self.ss as usize;
        let (w, h) = (self.width as usize, self.height as usize);
        let sw = w * ss;
        let n = (ss * ss) as u32;
        let mut out = vec![0u32; w * h];
        for y in 0..h {
            for x in 0..w {
                let (mut a, mut r, mut g, mut b) = (0u32, 0u32, 0u32, 0u32);
                for sy in 0..ss {
                    let row = (y * ss + sy) * sw + x * ss;
                    for &p in &self.color[row..row + ss] {
                        a += p >> 24;
                        r += (p >> 16) & 0xFF;
                        g += (p >> 8) & 0xFF;
                        b += p & 0xFF;
                    }
                }
                out[y * w + x] = ((a / n) << 24) | ((r / n) << 16) | ((g / n) << 8) | (b / n);
            }
        }
        out
    }
}

struct Tri {
    v: [Vec3; 3],
    area: f32,
    /// Per-vertex (diffuse N.L, rim).
    light: [Vec2; 3],
    uv: [Vec2; 3],
    col: [Vec4; 3],
    has_col: bool,
}

/// Key light from the upper left, slightly in front.
fn light_terms(n: Vec3) -> Vec2 {
    const L: Vec3 = Vec3::new(-0.45, 0.65, 0.61);
    let rim = (1.0 - n.z.abs().min(1.0)).powi(3);
    Vec2::new(n.dot(L), rim)
}

fn shade(
    t: &Tri,
    w: [f32; 3],
    tex: Option<&Texture>,
    mat: &Material,
    look: &Look,
) -> Option<(u32, f32)> {
    let mut c = mat.base_color;
    if let Some(tex) = tex {
        let uv = t.uv[0] * w[0] + t.uv[1] * w[1] + t.uv[2] * w[2];
        c *= sample(tex, uv, look.linear_filter);
    }
    if t.has_col {
        c *= t.col[0] * w[0] + t.col[1] * w[1] + t.col[2] * w[2];
    }
    if let Some(cut) = mat.alpha_cutoff {
        if c.w < cut {
            return None;
        }
    }
    let l = t.light[0] * w[0] + t.light[1] * w[1] + t.light[2] * w[2];
    let k = match look.shading {
        // Unlit (anime) materials already carry their shading: one soft shadow band.
        Shading::Toon if mat.unlit => {
            if l.x > -0.25 {
                1.0
            } else {
                0.86
            }
        }
        Shading::Soft if mat.unlit => 0.88 + 0.12 * l.x.max(0.0),
        Shading::Toon => {
            let band = if l.x > 0.15 {
                1.0
            } else if l.x > -0.35 {
                0.78
            } else {
                0.62
            };
            band + if l.y > 0.45 { 0.18 } else { 0.0 }
        }
        Shading::Soft => 0.55 + 0.5 * l.x.max(0.0) + 0.2 * l.y,
        Shading::Flat => 1.0,
    };
    let to8 = |v: f32| ((v * k).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    Some((
        0xFF00_0000 | (to8(c.x) << 16) | (to8(c.y) << 8) | to8(c.z),
        c.w.clamp(0.0, 1.0),
    ))
}

/// `src` (opaque colour, coverage `a`) over premultiplied `dst`.
fn over(src: u32, a: f32, dst: u32) -> u32 {
    let k = (a * 256.0) as u32;
    let inv = 256 - k;
    let ch =
        |shift: u32| ((((src >> shift) & 0xFF) * k + ((dst >> shift) & 0xFF) * inv) >> 8) & 0xFF;
    (ch(24).max(dst >> 24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

fn sample(t: &Texture, uv: Vec2, linear: bool) -> Vec4 {
    let (w, h) = (t.width as usize, t.height as usize);
    // Wrap with floats once per sample; integer modulo in the fetches was the hot spot.
    let wrap = |v: f32, n: usize| {
        let i = (v - v.floor()) * n as f32;
        (i as usize).min(n - 1)
    };
    let fetch = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        let p = &t.rgba[i..i + 4];
        Vec4::new(p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32) * (1.0 / 255.0)
    };
    if !linear {
        return fetch(wrap(uv.x, w), wrap(uv.y, h));
    }
    let (u, v) = (uv.x * w as f32 - 0.5, uv.y * h as f32 - 0.5);
    let (fx, fy) = (u - u.floor(), v - v.floor());
    let x0 = wrap(u.floor() / w as f32, w);
    let y0 = wrap(v.floor() / h as f32, h);
    let x1 = if x0 + 1 == w { 0 } else { x0 + 1 };
    let y1 = if y0 + 1 == h { 0 } else { y0 + 1 };
    let top = fetch(x0, y0).lerp(fetch(x1, y0), fx);
    let bot = fetch(x0, y1).lerp(fetch(x1, y1), fx);
    top.lerp(bot, fy)
}

/// Draw a `width`-pixel outline behind the pet: dilate its alpha and composite the
/// pet over a solid layer of that shape.
fn outline(px: &mut [u32], w: u32, h: u32, rgb: u32, width: u32) {
    let (w, h, r) = (w as i32, h as i32, width.min(4) as i32);
    if r == 0 {
        return;
    }
    let alpha: Vec<u32> = px.iter().map(|p| p >> 24).collect();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let own = alpha[i];
            if own == 255 {
                continue;
            }
            let mut grown = 0;
            for dy in -r..=r {
                for dx in -r..=r {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx >= 0 && ny >= 0 && nx < w && ny < h && dx * dx + dy * dy <= r * r + r {
                        grown = grown.max(alpha[(ny * w + nx) as usize]);
                    }
                }
            }
            if grown <= own {
                continue;
            }
            // pet OVER outline, both premultiplied.
            let k = grown * (255 - own) / 255;
            let p = px[i];
            let ch = |shift: u32| ((p >> shift) & 0xFF) + ((rgb >> shift) & 0xFF) * k / 255;
            px[i] = ((own + k) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_surrounds_an_opaque_pixel() {
        let mut px = vec![0u32; 9];
        px[4] = 0xFFFF_FFFF;
        outline(&mut px, 3, 3, 0x000000, 1);
        assert_eq!(px[4], 0xFFFF_FFFF);
        for i in [1, 3, 5, 7] {
            assert_eq!(px[i], 0xFF00_0000, "pixel {i}");
        }
    }

    #[test]
    fn nearest_sampling_wraps() {
        let t = Texture {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        assert_eq!(sample(&t, Vec2::new(0.25, 0.5), false).x, 1.0);
        assert_eq!(sample(&t, Vec2::new(1.75, 0.5), false).z, 1.0);
        assert_eq!(sample(&t, Vec2::new(-0.25, 0.5), false).z, 1.0);
    }
}
