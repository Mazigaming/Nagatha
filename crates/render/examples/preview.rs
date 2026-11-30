//! Render a skin's animations to a contact sheet, without a compositor.
//!
//!     cargo run --release -p nagatha-render --example preview -- assets/skins/fox out.png
//!
//! Prints the model's clip names (handy when writing `[animations.*]`) and how long a
//! frame takes to draw. Each row of the PNG is one animation, 8 evenly spaced frames.
//! Add `--bench` to time uncached renders of the default animation (set `cache_mb = 0`).

use std::path::Path;
use std::time::Instant;

use nagatha_render::pet::PetSkin;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().collect();
    let bench = args.iter().any(|a| a == "--bench");
    args.retain(|a| a != "--bench");
    let dir = Path::new(args.get(1).map_or("assets/skins/fox", String::as_str));
    let out = args.get(2).map_or("preview.png", String::as_str);

    let t = Instant::now();
    let mut skin = PetSkin::load(dir)?;
    println!(
        "loaded {:?} in {:.1} ms",
        skin.name(),
        t.elapsed().as_secs_f64() * 1e3
    );
    if let PetSkin::Model(m) = &skin {
        println!("{}x{} px; clips in the model:", m.width, m.height);
        for (name, secs) in m.clip_names() {
            println!("  {name:<24} {secs:.2} s");
        }
    }

    if bench {
        let frames = skin
            .anims()
            .get(skin.default_anim())
            .map(|d| d.frames.clone())
            .unwrap_or_default();
        let mut times: Vec<f64> = Vec::new();
        for _ in 0..5 {
            for &idx in &frames {
                let t = Instant::now();
                let _ = skin.frame(idx);
                times.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "bench: {} renders, min {:.3} ms, median {:.3} ms",
            times.len(),
            times[0],
            times[times.len() / 2]
        );
    }

    let mut names: Vec<String> = skin.anims().defs.keys().cloned().collect();
    names.sort();
    const COLS: usize = 8;
    let mut rows = Vec::new();
    let (mut renders, mut spent) = (0u32, 0.0f64);
    for name in &names {
        let frames = skin
            .anims()
            .get(name)
            .map(|d| d.frames.clone())
            .unwrap_or_default();
        let mut row = Vec::new();
        for c in 0..COLS {
            let idx = frames[c * frames.len() / COLS];
            let t = Instant::now();
            if let Some(f) = skin.frame(idx) {
                spent += t.elapsed().as_secs_f64();
                renders += 1;
                row.push(f);
            }
        }
        rows.push(row);
    }
    println!(
        "{renders} frames, {:.3} ms per frame on average (cache hits included)",
        spent * 1e3 / renders.max(1) as f64
    );

    let (fw, fh) = rows
        .iter()
        .flatten()
        .fold((0, 0), |(w, h), f| (w.max(f.width), h.max(f.height)));
    let (w, h) = (fw * COLS as u32, fh * rows.len() as u32);
    // Checkerboard so transparency is visible.
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let g = if (x / 8 + y / 8) % 2 == 0 { 200 } else { 230 };
            let i = ((y * w + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[g, g, g, 255]);
        }
    }
    for (r, row) in rows.iter().enumerate() {
        for (c, f) in row.iter().enumerate() {
            for y in 0..f.height {
                for x in 0..f.width {
                    let p = f.pixels[(y * f.width + x) as usize];
                    let a = p >> 24;
                    let (ox, oy) = (c as u32 * fw + x, r as u32 * fh + y);
                    let i = ((oy * w + ox) * 4) as usize;
                    for (k, shift) in [16u32, 8, 0].into_iter().enumerate() {
                        let src = (p >> shift) & 0xFF;
                        let dst = rgba[i + k] as u32;
                        rgba[i + k] = (src + dst * (255 - a) / 255).min(255) as u8;
                    }
                }
            }
        }
    }
    let file = std::fs::File::create(out)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgba)?;
    println!("rows (top to bottom): {}", names.join(", "));
    println!("wrote {out}");
    Ok(())
}
