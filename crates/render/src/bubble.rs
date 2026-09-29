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

    pub fn render(&self, bubble: &Bubble) -> Result<BubbleFrame, BubbleError> {
        let font = self
            .font
            .as_ref()
            .ok_or_else(|| BubbleError::FontLoad("no font loaded".into()))?;
        let scale = self.font_size;
        let max_text_w = bubble.max_width.saturating_sub(bubble.padding * 2 + 20);
        let lines = wrap_text(font, scale, &bubble.text, max_text_w);
        let font_x = font.metrics('X', scale);
        let line_h = font_x.height;
        let ascent = -font_x.ymin;
        let text_h = lines.len() * line_h;
        let button_h = if bubble.buttons.is_empty() { 0 } else { 24 };
        let content_h = text_h + button_h;
        let bubble_w = bubble.max_width.min(280);
        let bubble_h = (content_h + bubble.padding as usize * 2 + 8) as u32;

        let mut pixels = vec![0u32; (bubble_w * bubble_h) as usize];
        let mut button_rects = Vec::new();

        for (li, line) in lines.iter().enumerate() {
            let y = bubble.padding + 4 + li as u32 * line_h as u32 + ascent as u32;
            let x = render_line(font, scale, line, &mut pixels, bubble_w, bubble_h, y);
            let _ = x;
        }

        let btn_y = bubble.padding + 4 + text_h as u32;
        for (bi, btn) in bubble.buttons.iter().enumerate() {
            let btn_w = 60;
            let btn_x = bubble.padding + bi as u32 * (btn_w + 4);
            fill_rect(
                &mut pixels,
                bubble_w,
                bubble_h,
                Rect {
                    x: btn_x,
                    y: btn_y,
                    w: btn_w,
                    h: button_h as u32,
                },
                0xFF333333,
            );
            let _ = render_line(
                font,
                scale,
                &btn.label,
                &mut pixels,
                bubble_w,
                bubble_h,
                btn_y + 8,
            );
            button_rects.push((btn.kind, btn_x, btn_y, btn_w, button_h as u32));
        }

        Ok(BubbleFrame {
            pixels,
            width: bubble_w,
            height: bubble_h,
            button_rects,
        })
    }
}

fn text_width(font: &fontdue::Font, scale: f32, text: &str) -> u32 {
    let mut width = 0.0f32;
    for ch in text.chars() {
        let m = font.metrics(ch, scale);
        width += m.advance_width;
    }
    width as u32
}

fn wrap_text(font: &fontdue::Font, scale: f32, text: &str, max_w: u32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split_inclusive('\n') {
        let mut current = String::new();
        for ch in paragraph.chars() {
            if ch == '\n' {
                lines.push(current.clone());
                current.clear();
                continue;
            }
            let test = current.clone() + ch.to_string().as_str();
            let tw = text_width(font, scale, &test);
            if tw > max_w && !current.is_empty() {
                lines.push(current.clone());
                current.clear();
            }
            current.push(ch);
        }
        if !current.is_empty() || paragraph.ends_with('\n') {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn render_line(
    font: &fontdue::Font,
    scale: f32,
    text: &str,
    pixels: &mut [u32],
    w: u32,
    h: u32,
    baseline_y: u32,
) -> u32 {
    let mut cursor_x = 0u32;
    for ch in text.chars() {
        let (metrics, bitmap) = font.rasterize(ch, scale);
        let ox = metrics.xmin;
        let oy = metrics.ymin;
        for (i, pixel) in bitmap.iter().enumerate() {
            let px = (i % metrics.width) as i32;
            let py = (i / metrics.width) as i32;
            let x = cursor_x as i32 + px - ox;
            let y = baseline_y as i32 + py + oy;
            if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
                let idx = (y as u32 * w + x as u32) as usize;
                let a = (*pixel as u32) << 24;
                let white = 0x00FFFFFF;
                pixels[idx] = (a & 0xFF000000) | white;
            }
        }
        cursor_x += metrics.advance_width as u32;
    }
    cursor_x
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
