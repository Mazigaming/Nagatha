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
        let bytes = std::fs::read(path)
            .map_err(|e| RenderError::Io(format!("cannot read {}: {e}", path.display())))?;
        Self::from_png_bytes(&bytes)
    }

    /// Decode any 8/16-bit PNG (palette, gray, RGB, RGBA) into RGBA8.
    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self, RenderError> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|e| RenderError::Png(e.to_string()))?;
        let buf_size = reader
            .output_buffer_size()
            .ok_or_else(|| RenderError::Png("image too large".into()))?;
        let mut buf = vec![0u8; buf_size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| RenderError::Png(e.to_string()))?;
        let data = &buf[..info.buffer_size()];
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => data.to_vec(),
            png::ColorType::Rgb => data
                .chunks_exact(3)
                .flat_map(|c| [c[0], c[1], c[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => data
                .chunks_exact(2)
                .flat_map(|c| [c[0], c[0], c[0], c[1]])
                .collect(),
            png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            other => {
                return Err(RenderError::Png(format!(
                    "unsupported color type: {other:?}"
                )));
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

    /// Number of frames in the sheet (`cols * rows`).
    pub fn frame_count(&self) -> u32 {
        self.cols * self.rows
    }

    /// Frame `index`, counted left-to-right then top-to-bottom.
    pub fn frame(&self, index: u32) -> Option<Frame> {
        if self.cols == 0 || self.rows == 0 || index >= self.frame_count() {
            return None;
        }
        let col = index % self.cols;
        let row = index / self.cols;
        let x0 = (col * self.frame_w) as usize;
        let y0 = (row * self.frame_h) as usize;
        let w = self.frame_w as usize;
        let h = self.frame_h as usize;
        let stride = self.width as usize * 4;
        let mut pixels = Vec::with_capacity(w * h * 4);
        for y in y0..y0 + h {
            let row_start = y * stride + x0 * 4;
            pixels.extend_from_slice(&self.rgba[row_start..row_start + w * 4]);
        }
        Some(Frame {
            pixels,
            width: self.frame_w,
            height: self.frame_h,
        })
    }
}

/// One straight-alpha RGBA8 picture.
#[derive(Debug, Clone)]
pub struct Frame {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Frame {
    /// Integer nearest-neighbour upscale to **premultiplied ARGB8888** (`0xAARRGGBB`),
    /// the format `wl_shm` `Argb8888` and Windows layered windows want.
    pub fn to_argb_premul(&self, upscale: u32) -> Vec<u32> {
        let s = upscale.max(1) as usize;
        let (w, h) = (self.width as usize, self.height as usize);
        let mut out = vec![0u32; w * s * h * s];
        for y in 0..h {
            for x in 0..w {
                let p = &self.pixels[(y * w + x) * 4..(y * w + x) * 4 + 4];
                let argb = premul_argb(p[0], p[1], p[2], p[3]);
                if argb == 0 {
                    continue;
                }
                for dy in 0..s {
                    let row = (y * s + dy) * w * s + x * s;
                    out[row..row + s].fill(argb);
                }
            }
        }
        out
    }
}

/// Straight RGBA to premultiplied `0xAARRGGBB`, rounding to nearest.
pub fn premul_argb(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let m = |c: u8| (u32::from(c) * u32::from(a) + 127) / 255;
    (u32::from(a) << 24) | (m(r) << 16) | (m(g) << 8) | m(b)
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("io error: {0}")]
    Io(String),
    #[error("png error: {0}")]
    Png(String),
    #[error("{0}")]
    Skin(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiply_scales_colour_by_alpha() {
        assert_eq!(premul_argb(255, 255, 255, 255), 0xFFFF_FFFF);
        assert_eq!(premul_argb(255, 0, 0, 0), 0);
        assert_eq!(premul_argb(200, 100, 50, 128), 0x80_64_32_19);
    }

    #[test]
    fn upscale_is_nearest_neighbour() {
        let f = Frame {
            pixels: vec![255, 0, 0, 255, 0, 0, 0, 0],
            width: 2,
            height: 1,
        };
        let out = f.to_argb_premul(2);
        assert_eq!(out.len(), 8);
        assert_eq!(&out[0..4], &[0xFFFF_0000, 0xFFFF_0000, 0, 0]);
        assert_eq!(&out[4..8], &[0xFFFF_0000, 0xFFFF_0000, 0, 0]);
    }

    #[test]
    fn frame_indexing_is_row_major() {
        // 2x2 grid of 1x1 frames, each a different red value.
        let mut s = SpriteSheet {
            rgba: vec![10, 0, 0, 255, 20, 0, 0, 255, 30, 0, 0, 255, 40, 0, 0, 255],
            width: 2,
            height: 2,
            frame_w: 1,
            frame_h: 1,
            cols: 2,
            rows: 2,
        };
        assert_eq!(s.frame(2).unwrap().pixels[0], 30);
        assert!(s.frame(4).is_none());
        s.cols = 0;
        assert!(s.frame(0).is_none());
    }
}
