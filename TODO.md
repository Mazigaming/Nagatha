# Nagatha TODO

## Blocking (must fix before usable)

- [ ] **Layer surface not showing on Hyprland**
  - `hyprctl layers` shows no `nagatha` layer at all
  - Test binary `cargo run --bin test_layer` also doesn't appear
  - Wayland protocol trace shows surface created, configured, committed, but compositor doesn't map it
  - Suspect: missing `wl_surface.commit()` on initial empty surface, or Hyprland layer rule, or namespace issue
  - Need to: try empty initial commit, try different namespace, try `Layer::Overlay`, check `hyprctl layerrule list`

- [ ] **Skin TOML format mismatch**
  - `assets/skins/blob/skin.toml` uses flat `[animations.idle]` tables
  - Parser expected `[skin]` wrapper table, then `[skin.animations]`
  - Fixed by deserializing `SkinConfig` directly, but need to verify all skins load correctly

- [ ] **Daemon overlay doesn't actually render visible frame**
  - Even after fixing layer surface, need to verify first buffer is committed after configure
  - Currently `present()` calls `commit_frame()` immediately, but compositor may ignore before configure
  - Need to ensure `commit_frame()` is called from `configure()` handler after first configure

- [ ] **Config/rules path fallback crashes**
  - Fixed `Core::init()` to fall back to empty rules if `rules.toml` missing
  - But `Config::load()` still errors if config file missing; need to verify default path exists

- [ ] **`wayland-protocols` Cargo features**
  - `ext-idle-notify-v1` requires `wayland-protocols` with `features = ["staging", "unstable"]`
  - Currently only enabled in `platform-linux/Cargo.toml`
  - Need to verify this compiles on clean CI without system-installed wayland-protocols

- [ ] **`ext_idle_notifier_v1` binding may fail silently**
  - Currently `bind_one(...).ok().and_then(...)` — if global missing, no idle events
  - Need to log warning if idle notifier unavailable, so user knows why idle doesn't work

## High Priority (needed for first release)

- [ ] **Pointer events / drag**
  - Empty input region makes surface click-through, but also means no pointer events
  - Need to implement `PointerHandler` for drag-to-reposition
  - Need hit region that matches opaque pixels (not full surface)

- [ ] **Position persistence**
  - Save overlay position to config file
  - Restore on daemon start
  - Clamp to monitor bounds

- [ ] **Idle detection fallback**
  - `ext-idle-notify-v1` not available on all compositors
  - Need fallback: read `~/.local/state/idle_time` or parse `loginctl` on Linux
  - Need fallback on Windows: parse `powercfg` or use Win32 API

- [ ] **Hyprland IPC robustness**
  - `WindowWatcher` connects to `.socket2.sock` but doesn't reconnect on failure
  - Need exponential backoff, stream recovery
  - Parse `activewindow`, `fullscreen`, `windowtitlev2`, `workspace`

- [ ] **Error handling / daemon resilience**
  - Currently `Result<(), Box<dyn Error>>` in main — any error crashes daemon
  - Need to separate fatal vs recoverable errors
  - Fatal: Wayland disconnect, config parse error
  - Recoverable: IPC disconnect, skin load failure

- [ ] **Skinning system completeness**
  - Need `skin.toml` validation and helpful error messages
  - Need `assets/skins/` directory with default skin
  - Need skin hot-reload on file change (or `nagatha-ctl reload-skin`)
  - Need scale multiplier from config (`scale = 3` in default.toml)

## Medium Priority (polish)

- [ ] **Lua coach system**
  - Coaches load from `coaches/*.lua` but error handling is minimal
  - Need Lua stack trace on error, not just generic `LuaError`
  - Need coach reload without daemon restart
  - Need line wrapping for long Lua strings

- [ ] **Bubble / speech rendering**
  - `BubbleRenderer` exists but never called from daemon
  - Need to render bubble texture and present as separate layer or composite
  - Need bubble positioning relative to pet
  - Need bubble arrow/tail

- [ ] **Animation system**
  - `AnimPlayer` works but no blending between animations
  - Need crossfade when switching anims
  - Need additive overlays (blink over idle)
  - Need frame caching so `present()` doesn't re-encode every tick

- [ ] **Config file**
  - `config/default.toml` exists but never loaded by daemon
  - Need to load `~/.config/nagatha/config.toml` on start
  - Need `nagatha-ctl config-get/set` subcommands
  - Need config validation with helpful errors

- [ ] **Control socket**
  - `nagatha-ctl` subcommands parse but never send to daemon
  - Need `CtlServer::run()` to accept connections and deserialize JSON
  - Need `nagatha-ctl` client to connect and send
  - Need Unix socket permissions (`chmod 600`)

## Low Priority (nice to have)

- [ ] **Windows support**
  - `platform-windows` crate is stub-only
  - Need Win32 layered window (`WS_EX_LAYERED`, `UpdateLayeredWindow`)
  - Need click-through (`WS_EX_TRANSPARENT`)
  - Need system tray icon
  - Need power/idle detection via Win32 API

- [ ] **Binary size / compile time**
  - Currently debug build is ~20MB, release ~5MB
  - Need `lto = true`, `codegen-units = 1`, `panic = "abort"` in release profile
  - Need to audit dependencies: `png`, `fontdue`, `mlua` are large

- [ ] **Wayland compositor compatibility**
  - Test on Sway, Wayfire, River, not just Hyprland
  - Handle compositors without `zwlr_layer_shell_v1` (fallback to `xdg-shell`?)

- [ ] **Accessibility**
  - Need `atk`/`at-spi` on Linux for screen reader
  - Need UI Automation on Windows

- [ ] **Packaging**
  - Need `nagatha.desktop` file for XDG
  - Need `nagatha-ctl` man page
  - Need AUR package for Arch
  - Need Nix flake
  - Need `cargo-deb` for `.deb`

- [ ] **CI/CD**
  - Need GitHub Actions: `cargo check`, `cargo test`, `cargo clippy`, `cargo fmt`
  - Need binary release workflow with `cross` for musl
  - Need `cargo deny` for license compliance

## Known Bugs

- [ ] **`test_layer` binary not added to Cargo.toml** — added but need to verify builds
- [ ] **`overlay.rs` dead code warnings** — fixed with `_` prefix, but `idle_notifier`/`idle_notification` fields never read after binding
- [ ] **`core/lua.rs` `category_secs`/`idle_secs` type mismatch** — fixed cast from `u64` to `f64`
- [ ] **`BubbleRenderer` too many arguments** — fixed with `Rect` struct, but render not wired to daemon
- [ ] **`AnimPlayer::advance` receives `f64 now` but uses `now as u64`** — need to verify anim timing is correct
- [ ] **`WindowWatcher::events()` consumes line but doesn't reset on partial read** — need to test with fast IPC events
- [ ] **`CtlServer::start()` binds socket but never calls `listener.accept()`** — stub, not blocking anything yet

## Questions / Decisions Needed

- [ ] Should pet be click-through by default, or draggable? (Currently click-through)
- [ ] Should config be TOML or JSON? (Currently TOML for config, JSON for IPC)
- [ ] Should coaches be Lua or embedded Rust? (Currently Lua with `mlua`)
- [ ] Should idle threshold be configurable per-coach or global? (Currently global 60s)
- [ ] Should binary bundle assets or read from filesystem? (Currently reads from filesystem)
- [ ] Should overlay be single-layer or composite (pet + bubble + shadow)?
