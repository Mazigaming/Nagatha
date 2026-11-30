/// One picture for the overlay surface.
///
/// `pixels` are **premultiplied ARGB8888** (`0xAARRGGBB` per `u32`), which is what
/// `wl_shm::Format::Argb8888` expects. `width`/`height` are in *buffer* pixels; the
/// logical (layout) size is `width / scale` x `height / scale`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub pixels: Vec<u32>,
    pub width: u32,
    pub height: u32,
    /// Integer buffer scale (the output's scale factor).
    pub scale: i32,
    /// Where the pet sprite's top-left sits inside the frame, in logical pixels.
    /// The overlay keeps the sprite fixed on screen when a speech bubble makes
    /// the frame grow around it.
    pub pet_offset: (i32, i32),
    /// Logical size of the sprite; used to keep the whole pet on screen when dragging.
    pub pet_size: (i32, i32),
}

impl Frame {
    pub fn new(pixels: Vec<u32>, width: u32, height: u32) -> Self {
        Self {
            pixels,
            width,
            height,
            scale: 1,
            pet_offset: (0, 0),
            pet_size: (width as i32, height as i32),
        }
    }

    pub fn logical_size(&self) -> (u32, u32) {
        let s = self.scale.max(1) as u32;
        (self.width.div_ceil(s), self.height.div_ceil(s))
    }

    /// Tight bounding box of every pixel with alpha > 0, in logical pixels:
    /// `(x, y, w, h)`. Used as the input region so the transparent margin
    /// around the pet is click-through.
    pub fn opaque_bbox(&self) -> Option<(i32, i32, i32, i32)> {
        let (w, h) = (self.width as usize, self.height as usize);
        if w == 0 || h == 0 || self.pixels.len() < w * h {
            return None;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        for y in 0..h {
            for x in 0..w {
                if self.pixels[y * w + x] >> 24 != 0 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        if x0 == usize::MAX {
            return None;
        }
        let s = self.scale.max(1) as usize;
        let (lx0, ly0) = (x0 / s, y0 / s);
        let (lx1, ly1) = (x1 / s + 1, y1 / s + 1);
        Some((
            lx0 as i32,
            ly0 as i32,
            (lx1 - lx0) as i32,
            (ly1 - ly0) as i32,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bbox_ignores_transparent_margin() {
        let mut px = vec![0u32; 8 * 8];
        px[2 * 8 + 3] = 0xFF00_0000;
        px[5 * 8 + 6] = 0x8000_0000;
        let f = Frame::new(px, 8, 8);
        assert_eq!(f.opaque_bbox(), Some((3, 2, 4, 4)));
    }

    #[test]
    fn bbox_of_empty_frame_is_none() {
        assert_eq!(Frame::new(vec![0; 16], 4, 4).opaque_bbox(), None);
    }

    #[test]
    fn bbox_and_size_are_logical_when_scaled() {
        let mut px = vec![0u32; 8 * 8];
        px[4 * 8 + 4] = 0xFF00_0000;
        let mut f = Frame::new(px, 8, 8);
        f.scale = 2;
        assert_eq!(f.logical_size(), (4, 4));
        assert_eq!(f.opaque_bbox(), Some((2, 2, 1, 1)));
    }
}
