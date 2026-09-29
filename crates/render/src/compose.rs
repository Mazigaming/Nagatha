//! Put the pet and (optionally) a speech bubble into one picture.

use crate::bubble::BubbleFrame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Above,
    Below,
}

#[derive(Debug, Clone)]
pub struct Composed {
    /// Premultiplied ARGB8888.
    pub pixels: Vec<u32>,
    pub width: u32,
    pub height: u32,
    /// Top-left of the sprite inside the picture, in pixels.
    pub pet_offset: (u32, u32),
}

/// `pet` is `pw`x`ph` premultiplied ARGB. The bubble is centred horizontally on the pet.
pub fn compose(
    pet: &[u32],
    pw: u32,
    ph: u32,
    bubble: Option<(&BubbleFrame, Placement)>,
) -> Composed {
    let Some((b, placement)) = bubble else {
        return Composed {
            pixels: pet.to_vec(),
            width: pw,
            height: ph,
            pet_offset: (0, 0),
        };
    };
    let w = pw.max(b.width);
    let h = ph + b.height;
    let mut out = vec![0u32; (w * h) as usize];

    let pet_x = (w - pw) / 2;
    let bub_x = (w - b.width) / 2;
    let (pet_y, bub_y) = match placement {
        Placement::Above => (b.height, 0),
        Placement::Below => (0, ph),
    };
    blit(&mut out, w, pet, pw, ph, pet_x, pet_y);
    blit(&mut out, w, &b.pixels, b.width, b.height, bub_x, bub_y);
    Composed {
        pixels: out,
        width: w,
        height: h,
        pet_offset: (pet_x, pet_y),
    }
}

fn blit(dst: &mut [u32], dst_w: u32, src: &[u32], sw: u32, sh: u32, x0: u32, y0: u32) {
    for y in 0..sh {
        for x in 0..sw {
            let s = src[(y * sw + x) as usize];
            if s >> 24 == 0 {
                continue;
            }
            let d = &mut dst[((y0 + y) * dst_w + x0 + x) as usize];
            *d = over(*d, s);
        }
    }
}

/// Premultiplied source-over.
fn over(dst: u32, src: u32) -> u32 {
    let sa = src >> 24;
    if sa == 255 || dst == 0 {
        return src;
    }
    let ch = |shift: u32| {
        let (s, d) = ((src >> shift) & 255, (dst >> shift) & 255);
        (s + (d * (255 - sa) + 127) / 255).min(255) << shift
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, argb: u32) -> Vec<u32> {
        vec![argb; (w * h) as usize]
    }

    fn bubble(w: u32, h: u32) -> BubbleFrame {
        BubbleFrame {
            pixels: solid(w, h, 0xFF11_2233),
            width: w,
            height: h,
            button_rects: vec![],
        }
    }

    #[test]
    fn without_a_bubble_the_pet_is_unchanged() {
        let pet = solid(4, 4, 0xFFFF_0000);
        let c = compose(&pet, 4, 4, None);
        assert_eq!((c.width, c.height, c.pet_offset), (4, 4, (0, 0)));
        assert_eq!(c.pixels, pet);
    }

    #[test]
    fn bubble_above_pushes_the_pet_down_and_centres_both() {
        let pet = solid(10, 10, 0xFFFF_0000);
        let b = bubble(20, 6);
        let c = compose(&pet, 10, 10, Some((&b, Placement::Above)));
        assert_eq!((c.width, c.height), (20, 16));
        assert_eq!(c.pet_offset, (5, 6));
        assert_eq!(c.pixels[0], 0xFF11_2233); // bubble at the top-left
        assert_eq!(c.pixels[(6 * 20 + 5) as usize], 0xFFFF_0000); // pet's first pixel
        assert_eq!(c.pixels[(6 * 20) as usize], 0); // left of the pet stays transparent
    }

    #[test]
    fn bubble_below_keeps_the_pet_at_the_top() {
        let pet = solid(10, 10, 0xFFFF_0000);
        let b = bubble(8, 6);
        let c = compose(&pet, 10, 10, Some((&b, Placement::Below)));
        assert_eq!((c.width, c.height, c.pet_offset), (10, 16, (0, 0)));
        assert_eq!(c.pixels[(10 * 10 + 1) as usize], 0xFF11_2233);
    }

    #[test]
    fn source_over_blends_premultiplied() {
        // 50% white over opaque black stays premultiplied 50% grey, opaque.
        assert_eq!(over(0xFF00_0000, 0x8080_8080), 0xFF80_8080);
        assert_eq!(over(0, 0x8080_8080), 0x8080_8080);
    }
}
