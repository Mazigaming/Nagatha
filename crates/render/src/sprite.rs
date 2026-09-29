use std::io::Cursor;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct SpriteSheet {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub frame_w: u32,
    pub frame_h: u32,
    pub cols: u32,
    pub rows: u32,
}

impl SpriteSheet {
    pub fn load(path: &Path) -> Result<Self, RenderError> {
        let bytes = std::fs::read(path).map_err(|e| RenderError::Io(e.to_string()))?;
        let cursor = Cursor::new(bytes);
        let decoder = png::Decoder::new(cursor);
        let mut reader = decoder
            .read_info()
            .map_err(|e| RenderError::Png(e.to_string()))?;
        let buf_size = reader.output_buffer_size().expect("png output buffer size");
        let mut buf = vec![0u8; buf_size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| RenderError::Png(e.to_string()))?;
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
            png::ColorType::Rgb => {
                let rgb = &buf[..info.buffer_size()];
                let mut rgba = Vec::with_capacity(rgb.len() * 4 / 3);
                for chunk in rgb.chunks_exact(3) {
                    rgba.push(chunk[0]);
                    rgba.push(chunk[1]);
                    rgba.push(chunk[2]);
                    rgba.push(255);
                }
                rgba
            }
            _ => {
                return Err(RenderError::Png(format!(
                    "unsupported color type: {:?}",
                    info.color_type
                )))
            }
        };
        Ok(Self {
            rgba,
            width: info.width,
            height: info.height,
            frame_w: info.width,
            frame_h: info.height,
            cols: 1,
            rows: 1,
        })
    }

    pub fn frame(&self, index: u32) -> Option<Frame> {
        if self.cols == 0 || self.rows == 0 {
            return None;
        }
        let col = index % self.cols;
        let row = index / self.cols;
        if col >= self.cols || row >= self.rows {
            return None;
        }
        let x0 = (col * self.frame_w) as usize;
        let y0 = (row * self.frame_h) as usize;
        let w = self.frame_w as usize;
        let h = self.frame_h as usize;
        let stride = self.width as usize * 4;
        let mut pixels = Vec::with_capacity(w * h * 4);
        for y in y0..y0 + h {
            let row_start = y * stride + x0 * 4;
            let row_end = row_start + w * 4;
            pixels.extend_from_slice(&self.rgba[row_start..row_end]);
        }
        Some(Frame {
            pixels,
            width: self.frame_w,
            height: self.frame_h,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("io error: {0}")]
    Io(String),
    #[error("png error: {0}")]
    Png(String),
}
