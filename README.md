# Nagatha

A tiny, judgy, ADHD-focused desktop pet for **Linux (Hyprland)** and **Windows**.
It watches what you do (locally), nudges you with sass that escalates if you ignore it, and never blocks or locks anything.

## Status

Planning. See [ROADMAP.md](ROADMAP.md) for the full plan.

## 3D skins

Drop any rigged `.glb`/`.gltf` (Blender, Mixamo, Sketchfab...) into a skin folder and map
Nagatha's moods to the model's animation clips:

```toml
# ~/.config/nagatha/skins/mypet/skin.toml
name = "mypet"
model = "mypet.glb"
height = 150            # pixels; width follows the model
default_anim = "idle"

[animations.idle]
clip = "Idle"           # clip name inside the .glb
looping = true

[animations.happy]
clip = "Jump"
then = "idle"
```

Then set `skin = "mypet"` in `config.toml` (or run with `NAGATHA_SKIN=mypet`). The pet is
drawn by a small CPU rasterizer, no GPU, and every frame is cached once drawn. To list a
model's clips, check your config and preview all animations as a PNG:

```sh
cargo run --release -p nagatha-render --example preview -- ~/.config/nagatha/skins/mypet out.png
```

All options are documented in [`crates/render/src/model/mod.rs`](crates/render/src/model/mod.rs);
[`assets/skins/fox`](assets/skins/fox) is a complete example.

### VRM avatars

`.vrm` files (VRoid Studio, VRoid Hub) work too, and need no `[animations]` at all: Nagatha
ships a humanoid animation library (`@idle`, `@talk`, `@wave`, `@think`, `@happy`, `@sleep`,
`@disappointed`, `@meltdown`, `@surprised`, `@blink`) with blinking, breathing and lip-sync on
the avatar's own expressions. `view = "upper"` or `"bust"` frames just the top of the model.
Check the model's license before sharing it; keep it in `~/.config/nagatha/skins/`.

## Talking to her (Claude)

- **Click the pet**, type, Enter. She answers in her bubble via `claude -p` (your Claude Code
  login, Haiku, no tools; ~3 s, a fraction of a cent). Esc or 60 s idle releases the keyboard.
  `nagatha chat "..."` does the same from a terminal. `NAGATHA_CLAUDE_MODEL` picks the model.
- **She knows the context**: each message carries the time, the focused window (from
  Hyprland) and whether Claude Code is working. Windows matching `[privacy]` in config.toml
  are redacted. She can **search the web** (WebSearch only: no WebFetch, no file access beyond her own screenshot, since titles and pages can carry prompt injection), and when you ask her to look
  ("spójrz", "co widzisz", "look") she takes a half-size screenshot with `grim`, reads it, and
  deletes it after answering (never for private windows).
- **On her own**: when nobody needs her she wanders along the screen, sits down, stretches,
  yawns, looks around or dances. Mood tags let Claude's answers trigger `[dance]`, `[laugh]`,
  `[cry]`, `[yawn]`, `[shrug]`, `[nod]`, `[no]` as well.
- **Her day**: she tracks time per app (`~/.local/state/nagatha/days/`), says good morning
  and asks about your plan, recaps the day after 21:00, and from 1:00 tells you to go to
  bed. She remembers today's and yesterday's conversations ("you promised to finish X").
- **Music**: anything playing over MPRIS (`playerctl`) makes her dance, or headbang to heavy
  stuff, and now and then comment on the song (never for private players/windows).
- **Windows**: she sometimes hops onto a window with a free top edge, rides along when you
  move it and falls off when it closes.
- **Coaches** (`coaches/*.lua`) now run every 15 s and their lines are rephrased in her voice
  (at most every 3 min; `NAGATHA_COACH_VOICE=0` keeps the plain lines).
- **Little things**: double-click to pat her, she naps when you are away (idle) and wakes up
  yawning, `nagatha do dance|headbang|perch|wave|...` triggers a behaviour (keybinds!).
- **Claude Code hooks**: add `nagatha hook` (absolute path) as an async hook for
  `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `Notification` and `Stop` in
  `~/.claude/settings.json`. She thinks while Claude works, jumps when it needs you, and reads
  out the end of its answer when it is done. While Claude waits for you, clicking her focuses
  the terminal/editor Claude runs in.

## License

MIT OR Apache-2.0
