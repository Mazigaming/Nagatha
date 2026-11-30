use std::path::Path;

#[derive(Debug, Clone)]
pub struct Bubble {
    pub text: String,
    pub level: u8,
    pub buttons: Vec<Button>,
    pub tail_side: TailSide,
    pub max_width: u32,
    pub padding: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TailSide {
    Left,
    Right,
    Top,
    None,
}

#[derive(Debug, Clone)]
pub struct Button {
    pub label: String,
    pub kind: ButtonKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Done,
    Snooze5,
    ThisIsWork,
    Break,
    Mercy,
    Pause1h,
    Task,
    PetClicked,
}

#[derive(Debug, Clone)]
pub struct BubbleFrame {
    pub pixels: Vec<u32>,
    pub width: u32,
    pub height: u32,
    pub button_rects: Vec<(ButtonKind, u32, u32, u32, u32)>,
}

#[derive(Debug, thiserror::Error)]
pub enum BubbleError {
    #[error("font load error: {0}")]
    FontLoad(String),
    #[error("render error: {0}")]
    Render(String),
}

pub struct BubbleRenderer {
    font: Option<fontdue::Font>,
    font_size: f32,
}

impl Default for BubbleRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl BubbleRenderer {
    pub fn new() -> Self {
        Self {
            font: None,
            font_size: 14.0,
        }
    }

    pub fn load_font(&mut self, path: &Path) -> Result<(), BubbleError> {
        let bytes = std::fs::read(path).map_err(|e| BubbleError::FontLoad(e.to_string()))?;
        let settings = fontdue::FontSettings {
            scale: self.font_size,
            ..Default::default()
        };
        let font = fontdue::Font::from_bytes(bytes, settings)
            .map_err(|e| BubbleError::FontLoad(e.to_string()))?;
        self.font = Some(font);
        Ok(())
    }

    /// Draw the bubble: a rounded, outlined box sized to its text, with a tail pointing
    /// at the pet (`TailSide::Top` = the bubble sits on top of the pet, tail down).
    /// Pixels are premultiplied ARGB, like everything else that reaches the overlay.
    pub fn render(&self, bubble: &Bubble) -> Result<BubbleFrame, BubbleError> {
        let font = self
            .font
            .as_ref()
            .ok_or_else(|| BubbleError::FontLoad("no font loaded".into()))?;
        let scale = self.font_size;
        let (ascent, line_h) = font
            .horizontal_line_metrics(scale)
            .map_or((scale * 0.8, scale * 1.25), |m| (m.ascent, m.new_line_size));
        let pad = bubble.padding.max(6);
        let max_w = bubble.max_width.max(60);
        let max_text_w = max_w.saturating_sub(pad * 2 + BORDER * 2);
        let lines = wrap_text(font, scale, &bubble.text, max_text_w);
        let text_w = lines
            .iter()
            .map(|l| text_width(font, scale, l))
            .max()
            .unwrap_or(0);

        const BTN_H: u32 = 22;
        const BTN_GAP: u32 = 4;
        let btn_widths: Vec<u32> = bubble
            .buttons
            .iter()
            .map(|b| text_width(font, scale, &b.label) + 14)
            .collect();
        let buttons_w =
            btn_widths.iter().sum::<u32>() + BTN_GAP * btn_widths.len().saturating_sub(1) as u32;
        let button_h = if bubble.buttons.is_empty() {
            0
        } else {
            BTN_H + 6
        };

        let text_h = (lines.len() as f32 * line_h).ceil() as u32;
        let width = (text_w.max(buttons_w) + pad * 2 + BORDER * 2).clamp(40, max_w);
        let body_h = text_h + button_h + pad * 2 + BORDER * 2;
        let tail_h = if bubble.tail_side == TailSide::None {
            0
        } else {
            TAIL
        };
        let height = body_h + tail_h;
        let mut pixels = vec![0u32; (width * height) as usize];

        let (border, fill) = if bubble.level >= 2 {
            (ALERT, BG)
        } else {
            (INK, BG)
        };
        round_rect(&mut pixels, width, body_h, RADIUS, border, fill);
        if tail_h > 0 {
            let cx = match bubble.tail_side {
                TailSide::Left => (RADIUS + TAIL) as f32,
                TailSide::Right => width.saturating_sub(RADIUS + TAIL) as f32,
                _ => width as f32 / 2.0,
            };
            tail(&mut pixels, width, body_h, tail_h, cx, border, fill);
        }

        let x0 = (pad + BORDER) as i32;
        for (li, line) in lines.iter().enumerate() {
            let baseline = (pad + BORDER) as f32 + ascent + li as f32 * line_h;
            draw_text(
                font,
                scale,
                line,
                &mut pixels,
                width,
                height,
                x0,
                baseline.round() as i32,
                INK,
            );
        }

        let mut button_rects = Vec::new();
        let btn_y = pad + BORDER + text_h + 6;
        let mut bx = pad + BORDER;
        for (btn, &bw) in bubble.buttons.iter().zip(&btn_widths) {
            fill_rect(
                &mut pixels,
                width,
                height,
                Rect {
                    x: bx,
                    y: btn_y,
                    w: bw,
                    h: BTN_H,
                },
                0xFF00_0000 | INK,
            );
            let baseline = btn_y as f32 + (BTN_H as f32 + ascent) / 2.0 - 1.0;
            draw_text(
                font,
                scale,
                &btn.label,
                &mut pixels,
                width,
                height,
                (bx + 7) as i32,
                baseline as i32,
                BG,
            );
            button_rects.push((btn.kind, bx, btn_y, bw, BTN_H));
            bx += bw + BTN_GAP;
        }

        Ok(BubbleFrame {
            pixels,
            width,
            height,
            button_rects,
        })
    }
}

/// Bubble colours (`0xRRGGBB`).
const INK: u32 = 0x1a0f24;
const BG: u32 = 0xfbf8fd;
const ALERT: u32 = 0xc0303a;
const BORDER: u32 = 2;
const RADIUS: u32 = 10;
const TAIL: u32 = 9;

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 0xFF) as f32, ((b >> s) & 0xFF) as f32);
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Premultiplied pixel from an RGB colour and coverage.
fn premul(rgb: u32, a: f32) -> u32 {
    let a = a.clamp(0.0, 1.0);
    let ch = |s: u32| ((((rgb >> s) & 0xFF) as f32 * a).round() as u32) << s;
    (((a * 255.0).round() as u32) << 24) | ch(16) | ch(8) | ch(0)
}

/// Antialiased rounded rectangle filling `w` x `h`, with a `BORDER`-wide outline.
fn round_rect(px: &mut [u32], w: u32, h: u32, r: u32, border: u32, fill: u32) {
    let (hw, hh, r) = (w as f32 / 2.0, h as f32 / 2.0, r as f32);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (
                (x as f32 + 0.5 - hw).abs() - (hw - r),
                (y as f32 + 0.5 - hh).abs() - (hh - r),
            );
            let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
            let d = outside + dx.max(dy).min(0.0) - r;
            let cover = 0.5 - d;
            if cover <= 0.0 {
                continue;
            }
            let c = mix(border, fill, -d - BORDER as f32 + 0.5);
            px[(y * w + x) as usize] = premul(c, cover);
        }
    }
}

/// A downward tail under the body, centred on `cx`, outlined like the body.
fn tail(px: &mut [u32], w: u32, body_h: u32, tail_h: u32, cx: f32, border: u32, fill: u32) {
    let b = BORDER as f32;
    // Open the body's bottom outline where the tail joins it.
    for y in body_h.saturating_sub(BORDER)..body_h {
        for x in 0..w {
            let hw = tail_h as f32 * 0.9 - b;
            if (x as f32 + 0.5 - cx).abs() < hw {
                px[(y * w + x) as usize] = premul(fill, 1.0);
            }
        }
    }
    for ty in 0..tail_h {
        let y = body_h + ty;
        let hw = (tail_h - ty) as f32 * 0.9;
        for x in 0..w {
            let d = (x as f32 + 0.5 - cx).abs() - hw;
            let cover = 0.5 - d;
            if cover <= 0.0 {
                continue;
            }
            let c = mix(border, fill, -d - b * 1.4 + 0.5);
            px[(y * w + x) as usize] = premul(c, cover);
        }
    }
}

fn text_width(font: &fontdue::Font, scale: f32, text: &str) -> u32 {
    let width: f32 = text
        .chars()
        .map(|ch| font.metrics(ch, scale).advance_width)
        .sum();
    width.ceil() as u32
}

/// Wrap on spaces; words longer than a line are split.
fn wrap_text(font: &fontdue::Font, scale: f32, text: &str, max_w: u32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if text_width(font, scale, &candidate) <= max_w {
                current = candidate;
                continue;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            // A single word wider than the bubble: break it by characters.
            for ch in word.chars() {
                let test = format!("{current}{ch}");
                if text_width(font, scale, &test) > max_w && !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                current.push(ch);
            }
        }
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Draw `text` with its baseline at `baseline`, blending `rgb` over what is there.
#[allow(clippy::too_many_arguments)]
fn draw_text(
    font: &fontdue::Font,
    scale: f32,
    text: &str,
    pixels: &mut [u32],
    w: u32,
    h: u32,
    x0: i32,
    baseline: i32,
    rgb: u32,
) {
    let mut cursor = x0 as f32;
    for ch in text.chars() {
        let (m, bitmap) = font.rasterize(ch, scale);
        // fontdue: `ymin` is the bitmap's bottom edge relative to the baseline (up = +).
        let left = cursor.round() as i32 + m.xmin;
        let top = baseline - m.height as i32 - m.ymin;
        for (i, &cov) in bitmap.iter().enumerate() {
            if cov == 0 {
                continue;
            }
            let x = left + (i % m.width) as i32;
            let y = top + (i / m.width) as i32;
            if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
                continue;
            }
            let idx = (y as u32 * w + x as u32) as usize;
            let dst = pixels[idx];
            let a = cov as f32 / 255.0;
            let da = (dst >> 24) as f32 / 255.0;
            // Text over a premultiplied pixel.
            let ch = |s: u32| {
                let src = ((rgb >> s) & 0xFF) as f32 * a;
                let d = ((dst >> s) & 0xFF) as f32;
                ((src + d * (1.0 - a)).round() as u32).min(255) << s
            };
            let out_a = ((a + da * (1.0 - a)) * 255.0).round() as u32;
            pixels[idx] = (out_a << 24) | ch(16) | ch(8) | ch(0);
        }
        cursor += m.advance_width;
    }
}

#[derive(Debug, Clone, Copy)]
struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

fn fill_rect(pixels: &mut [u32], w: u32, h: u32, rect: Rect, color: u32) {
    for dy in 0..rect.h {
        for dx in 0..rect.w {
            let px = rect.x + dx;
            let py = rect.y + dy;
            if px < w && py < h {
                let idx = (py * w + px) as usize;
                pixels[idx] = color;
            }
        }
    }
}
