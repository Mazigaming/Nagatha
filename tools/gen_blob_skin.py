#!/usr/bin/env python3
"""Generate the 'blob' skin's sprite sheet: a 16x16 pixel-art creature,
upscaled 2x (nearest-neighbour) to 32x32 frames, laid out left-to-right
then top-to-bottom to match SpriteSheet's frame indexing.

Run: python3 tools/gen_blob_skin.py
Writes: assets/skins/blob/sheet.png
"""
from PIL import Image

# ---- palette (RGBA) ---------------------------------------------------
OUTLINE = (0x2B, 0x2D, 0x42, 255)
BODY = (0x9B, 0xE1, 0x9B, 255)      # calm mint green
BODY_SHADE = (0x7B, 0xC7, 0x7B, 255)
BODY_SAD = (0x8F, 0xC4, 0xC9, 255)  # cooler tint for disappointed
BODY_MAD = (0xF0, 0xA6, 0x8F, 255)  # warm tint for meltdown
WHITE = (255, 255, 255, 255)
PUPIL = (0x22, 0x22, 0x2E, 255)
BLUSH = (0xF7, 0xB8, 0xC4, 200)
MOUTH = (0x2B, 0x2D, 0x42, 255)
ZZZ = (0x6B, 0x8A, 0xC4, 255)

N = 16  # base grid size


def blob_mask():
    """A round-topped, flat-bottomed blob silhouette. Returns a 16x16 bool grid."""
    mask = [[False] * N for _ in range(N)]
    for y in range(N):
        for x in range(N):
            cx, cy = 7.5, 8.0
            dx, dy = x - cx, y - cy
            # Egg-ish: narrower/rounder at top, wider base, flattened bottom.
            r = 6.6 - (y / N) * 0.6
            inside = (dx * dx) / (r * r) + (dy * dy) / ((r * 1.05) ** 2) <= 1.0
            if y >= 14:
                inside = inside and abs(dx) <= 6.0
            mask[y][x] = inside
    return mask


def outline_from_mask(mask):
    out = [[False] * N for _ in range(N)]
    for y in range(N):
        for x in range(N):
            if not mask[y][x]:
                continue
            for dy in (-1, 0, 1):
                for dx in (-1, 0, 1):
                    ny, nx = y + dy, x + dx
                    if not (0 <= ny < N and 0 <= nx < N) or not mask[ny][nx]:
                        out[y][x] = True
    return out


BASE_MASK = blob_mask()
BASE_OUTLINE = outline_from_mask(BASE_MASK)


def new_frame(body_color=BODY, shade=BODY_SHADE, bob=0, squash=0.0):
    """A blank blob body. `bob` shifts everything up/down (idle breathing).
    `squash` > 0 widens and shortens the blob (a little landing/bounce squash)."""
    px = [[(0, 0, 0, 0)] * N for _ in range(N)]
    for y in range(N):
        sy = y - bob
        for x in range(N):
            # squash: sample from a slightly different source row/col
            sx = 7.5 + (x - 7.5) * (1.0 - squash)
            syf = 8.0 + (sy - 8.0) * (1.0 + squash * 1.5)
            ix, iy = round(sx), round(syf)
            if 0 <= iy < N and 0 <= ix < N and BASE_MASK[iy][ix]:
                px[y][x] = shade if (ix + iy) % 5 == 0 and iy > 8 else body_color
            if 0 <= iy < N and 0 <= ix < N and BASE_OUTLINE[iy][ix]:
                px[y][x] = OUTLINE
    return px


def put(px, x, y, color):
    if 0 <= y < len(px) and 0 <= x < len(px[0]):
        px[y][x] = color


def draw_eyes(px, style, bob=0):
    ey = 6 - bob
    if style == "open":
        for ex in (5, 10):
            for dy in range(2):
                for dx in range(2):
                    put(px, ex + dx, ey + dy, WHITE)
            put(px, ex, ey, PUPIL)
    elif style == "closed":
        for ex in (5, 10):
            put(px, ex, ey + 1, OUTLINE)
            put(px, ex + 1, ey + 1, OUTLINE)
    elif style == "happy":
        for ex in (5, 10):
            put(px, ex, ey + 1, OUTLINE)
            put(px, ex + 1, ey, OUTLINE)
            put(px, ex - 1, ey, OUTLINE)
    elif style == "sad":
        for ex in (5, 10):
            for dy in range(2):
                for dx in range(2):
                    put(px, ex + dx, ey + 1 + dy, WHITE)
            put(px, ex, ey + 2, PUPIL)
        # lowered brows
        put(px, 5, ey - 1, OUTLINE)
        put(px, 6, ey - 1, OUTLINE)
        put(px, 10, ey - 1, OUTLINE)
        put(px, 9, ey - 1, OUTLINE)
    elif style == "x":
        for ex in (5, 10):
            put(px, ex, ey, OUTLINE)
            put(px, ex + 1, ey + 1, OUTLINE)
            put(px, ex, ey + 1, OUTLINE)
            put(px, ex + 1, ey, OUTLINE)


def draw_mouth(px, style, bob=0):
    my = 10 - bob
    if style == "flat":
        put(px, 6, my, MOUTH)
        put(px, 7, my, MOUTH)
        put(px, 8, my, MOUTH)
    elif style == "open":
        for x in (6, 7, 8):
            put(px, x, my, MOUTH)
            put(px, x, my + 1, MOUTH)
    elif style == "smile":
        put(px, 5, my, MOUTH)
        put(px, 6, my + 1, MOUTH)
        put(px, 7, my + 1, MOUTH)
        put(px, 8, my, MOUTH)
    elif style == "frown":
        put(px, 5, my + 1, MOUTH)
        put(px, 6, my, MOUTH)
        put(px, 7, my, MOUTH)
        put(px, 8, my + 1, MOUTH)
    elif style == "wavy":
        for i, x in enumerate((5, 6, 7, 8, 9)):
            put(px, x, my + (i % 2), MOUTH)


def blush(px, bob=0):
    for ex in (4, 12):
        put(px, ex, 8 - bob, BLUSH)


def zzz(px, n):
    for i in range(n):
        put(px, 12 + i, 2 - i, ZZZ)


# ---- animations ---------------------------------------------------------
# Each returns a list of 16x16 RGBA frames.

def anim_idle():
    frames = []
    for bob in (0, 1, 1, 0):
        f = new_frame(bob=bob)
        draw_eyes(f, "open", bob)
        draw_mouth(f, "flat", bob)
        frames.append(f)
    return frames


def anim_blink():
    frames = []
    for style in ("closed", "open"):
        f = new_frame()
        draw_eyes(f, style)
        draw_mouth(f, "flat")
        frames.append(f)
    return frames


def anim_talk():
    frames = []
    for mouth in ("flat", "open", "wavy"):
        f = new_frame()
        draw_eyes(f, "open")
        draw_mouth(f, mouth)
        frames.append(f)
    return frames


def anim_sleep():
    frames = []
    for i, bob in enumerate((0, 1)):
        f = new_frame(bob=bob)
        draw_eyes(f, "closed", bob)
        draw_mouth(f, "flat", bob)
        zzz(f, 2 + i)
        frames.append(f)
    return frames


def anim_disappointed():
    frames = []
    for bob in (0, 0, 1, 0):
        f = new_frame(body_color=BODY_SAD, shade=BODY_SHADE, bob=0)
        draw_eyes(f, "sad")
        draw_mouth(f, "frown")
        frames.append(f)
    return frames


def anim_meltdown():
    frames = []
    for dx in (-1, 1, -1, 1):
        f = new_frame(body_color=BODY_MAD, shade=BODY_SHADE, squash=0.05)
        shifted = [[(0, 0, 0, 0)] * N for _ in range(N)]
        for y in range(N):
            for x in range(N):
                sx = x - dx
                if 0 <= sx < N:
                    shifted[y][x] = f[y][sx]
        draw_eyes(shifted, "x")
        draw_mouth(shifted, "open")
        frames.append(shifted)
    return frames


def anim_happy():
    frames = []
    for bob in (0, 2, 0):
        f = new_frame(bob=bob, squash=-0.05 if bob else 0.05)
        draw_eyes(f, "happy", bob)
        draw_mouth(f, "smile", bob)
        blush(f, bob)
        frames.append(f)
    return frames


ANIMS = {
    "idle": (anim_idle(), 2.0, True, None),
    "blink": (anim_blink(), 8.0, False, "idle"),
    "talk": (anim_talk(), 4.0, True, None),
    "sleep": (anim_sleep(), 1.0, True, None),
    "disappointed": (anim_disappointed(), 2.0, True, None),
    "meltdown": (anim_meltdown(), 7.0, True, None),
    "happy": (anim_happy(), 4.0, False, "idle"),
}


def main():
    scale = 2
    frame_px = N * scale
    all_frames = []
    toml_anims = []
    idx = 0
    for name, (frames, fps, looping, then) in ANIMS.items():
        indices = list(range(idx, idx + len(frames)))
        idx += len(frames)
        all_frames.extend(frames)
        toml_anims.append((name, indices, fps, looping, then))

    cols = 5
    rows = -(-len(all_frames) // cols)
    sheet = Image.new("RGBA", (cols * frame_px, rows * frame_px), (0, 0, 0, 0))
    for i, frame in enumerate(all_frames):
        img = Image.new("RGBA", (N, N), (0, 0, 0, 0))
        img.putdata([px for row in frame for px in row])
        img = img.resize((frame_px, frame_px), Image.NEAREST)
        cx, cy = (i % cols) * frame_px, (i // cols) * frame_px
        sheet.paste(img, (cx, cy))

    out_dir = "assets/skins/blob"
    import os
    os.makedirs(out_dir, exist_ok=True)
    sheet.save(f"{out_dir}/sheet.png")

    lines = [
        'name = "blob"',
        'author = "Nagatha"',
        'description = "The default pixel blob."',
        'license = "CC0-1.0"',
        "scale = 1",
        f"frame_width = {frame_px}",
        f"frame_height = {frame_px}",
        'sheet = "sheet.png"',
        'default_anim = "idle"',
        "",
    ]
    for name, indices, fps, looping, then in toml_anims:
        lines.append(f"[animations.{name}]")
        lines.append(f"frames = {indices}")
        lines.append(f"fps = {fps}")
        lines.append(f"looping = {str(looping).lower()}")
        if then:
            lines.append(f'then = "{then}"')
        lines.append("")
    lines += [
        "[[idle_events]]",
        'anim = "blink"',
        "every = [3.0, 7.0]",
        "",
    ]
    with open(f"{out_dir}/skin.toml", "w") as f:
        f.write("\n".join(lines))

    print(f"wrote {out_dir}/sheet.png ({sheet.size[0]}x{sheet.size[1]}, {len(all_frames)} frames)")
    print(f"wrote {out_dir}/skin.toml")


if __name__ == "__main__":
    main()
