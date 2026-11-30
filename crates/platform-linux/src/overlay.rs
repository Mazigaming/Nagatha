//! The pet's window: a `wlr-layer-shell` surface driven with `wl_shm` buffers.
//!
//! Rules this module follows (each one was a real bug in the first version):
//!
//! 1. **Never attach a buffer before the first `configure`.** A layer surface only
//!    maps after the client acks a configure and then commits a buffer. Anything
//!    committed earlier is a protocol error on wlroots-based compositors.
//! 2. **Flush, then read the socket.** `dispatch_pending` alone neither sends our
//!    requests nor reads the compositor's events. [`Overlay::wait`] does both, and
//!    sleeps in `poll(2)` until something happens or a deadline passes.
//! 3. **Premultiplied ARGB.** `wl_shm` `Argb8888` is premultiplied; [`Frame`] is too.
//! 4. **Layer-shell margin order is (top, right, bottom, left).**
//! 5. **Match the protocol version.** `ext_idle_notifier_v1.get_input_idle_notification`
//!    only exists from version 2; sway 1.9 only offers version 1 and kills clients
//!    that call it. We check the bound version and fall back to `get_idle_notification`.

use std::os::fd::BorrowedFd;
use std::time::Duration;

use nagatha_core::{Event, UiEvent};
use rustix::event::{poll, PollFd, PollFlags};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_dispatch2, delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    reexports::client::{
        globals::registry_queue_init,
        protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
        Connection, EventQueue, Proxy, QueueHandle,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler, BTN_LEFT},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{
        slot::{Buffer, SlotPool},
        Shm, ShmHandler,
    },
};
use thiserror::Error;
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};

pub mod frame;
pub use frame::Frame;

/// Seconds without input before the compositor reports the user as idle.
pub const IDLE_TIMEOUT_SECS: u64 = 60;

/// `Top` sits above normal windows but below fullscreen ones, so the pet does not
/// cover a fullscreen video or game. (`Overlay` would.)
const LAYER: Layer = Layer::Top;
const NAMESPACE: &str = "nagatha";
/// A press that moves less than this many logical pixels is a click, not a drag.
const CLICK_SLOP: f64 = 4.0;

/// Keys typed while the pet is taking text (see [`Overlay::set_typing`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextInput {
    Text(String),
    Backspace,
    Enter,
    Escape,
}

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("wayland error: {0}")]
    Wayland(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("config error: {0}")]
    Config(String),
}

fn wl_err(e: impl std::fmt::Display) -> PlatformError {
    PlatformError::Wayland(e.to_string())
}

pub struct Overlay {
    compositor: CompositorState,
    shm: Shm,
    seat_state: SeatState,
    registry_state: RegistryState,
    output_state: OutputState,
    layer: LayerSurface,
    pool: SlotPool,
    /// Keeps the most recently attached buffer alive.
    buffer: Option<Buffer>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// True while the pet holds keyboard focus for a chat message.
    typing: bool,
    text: Vec<TextInput>,

    idle_notifier: Option<ext_idle_notifier_v1::ExtIdleNotifierV1>,
    idle_notification: Option<ext_idle_notification_v1::ExtIdleNotificationV1>,

    /// Output scale (integer). The app renders frames at `sprite_scale * scale`.
    scale: i32,
    /// True once the compositor has sent the first `configure` (which we ack).
    configured: bool,
    closed: bool,

    /// Latest frame from the app, and whether it still needs to reach the compositor.
    frame: Option<Frame>,
    dirty: bool,
    /// Logical size we asked the compositor for, and whether we're waiting for its answer.
    requested_size: (u32, u32),
    size_pending: bool,

    /// Screen position (logical px) of the sprite's top-left corner.
    pet_pos: (i32, i32),
    /// Drag state.
    grab: Option<Grab>,

    events: Vec<Event>,
    ui_events: Vec<UiEvent>,
}

#[derive(Debug, Clone, Copy)]
struct Grab {
    /// Surface-local pointer position at press time.
    start: (f64, f64),
    /// Last surface-local position we have already applied.
    last: (f64, f64),
    moved: bool,
}

impl Overlay {
    /// Connect, create the layer surface and wait for its first `configure`.
    pub fn new() -> Result<(Self, EventQueue<Overlay>), PlatformError> {
        let conn = Connection::connect_to_env()
            .map_err(|e| wl_err(format!("cannot connect to the Wayland compositor: {e}")))?;
        let (globals, mut queue) = registry_queue_init::<Overlay>(&conn).map_err(wl_err)?;
        let qh = queue.handle();

        let compositor = CompositorState::bind(&globals, &qh).map_err(wl_err)?;
        let shm = Shm::bind(&globals, &qh).map_err(wl_err)?;
        let layer_shell = LayerShell::bind(&globals, &qh).map_err(|e| {
            wl_err(format!(
                "zwlr_layer_shell_v1 is not available ({e}); this needs Hyprland, Sway or another wlroots-style compositor"
            ))
        })?;

        let surface = compositor.create_surface(&qh);
        let layer = layer_shell.create_layer_surface(&qh, surface, LAYER, Some(NAMESPACE), None);
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        // The pet must never steal keyboard focus.
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // -1: ignore other surfaces' exclusive zones (bars) so positions are absolute.
        layer.set_exclusive_zone(-1);
        let initial = (64u32, 64u32);
        layer.set_size(initial.0, initial.1);
        // Initial commit WITHOUT a buffer; the compositor answers with `configure`.
        layer.commit();

        let registry_state = RegistryState::new(&globals);
        let idle_notifier = registry_state.bind_one(&qh, 1..=2, ()).ok();
        if idle_notifier.is_none() {
            eprintln!(
                "nagatha: warning: compositor has no ext-idle-notify-v1; idle detection is disabled"
            );
        }

        let pool = SlotPool::new(64 * 64 * 4, &shm).map_err(wl_err)?;

        let mut overlay = Self {
            compositor,
            shm,
            seat_state: SeatState::new(&globals, &qh),
            registry_state,
            output_state: OutputState::new(&globals, &qh),
            layer,
            pool,
            buffer: None,
            pointer: None,
            keyboard: None,
            typing: false,
            text: Vec::new(),
            idle_notifier,
            idle_notification: None,
            scale: 1,
            configured: false,
            closed: false,
            frame: None,
            dirty: false,
            requested_size: initial,
            size_pending: false,
            pet_pos: (0, 0),
            grab: None,
            events: Vec::new(),
            ui_events: Vec::new(),
        };

        // Two roundtrips: globals/outputs/seats, then the first configure.
        queue.roundtrip(&mut overlay).map_err(wl_err)?;
        queue.roundtrip(&mut overlay).map_err(wl_err)?;
        Ok((overlay, queue))
    }

    // --- state accessors -----------------------------------------------------------------

    /// Integer scale of the output the pet is on (1 if unknown).
    pub fn scale(&self) -> i32 {
        self.scale.max(1)
    }

    pub fn is_configured(&self) -> bool {
        self.configured
    }

    /// True when the compositor closed our surface (e.g. the output went away).
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Logical size of the first output, if the compositor told us.
    pub fn output_size(&self) -> Option<(i32, i32)> {
        self.output_state
            .outputs()
            .filter_map(|o| self.output_state.info(&o))
            .find_map(|i| i.logical_size)
    }

    /// Screen position (logical px) of the sprite's top-left corner.
    pub fn pet_position(&self) -> (i32, i32) {
        self.pet_pos
    }

    /// Move the sprite, clamped to the output.
    pub fn set_pet_position(&mut self, x: i32, y: i32) {
        let pos = self.clamp_pet(x, y);
        if pos != self.pet_pos {
            self.pet_pos = pos;
            // Moving only changes the layer margins; no new buffer needed.
            self.commit_move();
        }
    }

    // --- drawing ---------------------------------------------------------------------------

    /// Hand the overlay a new picture. It is shown as soon as the surface is configured.
    pub fn present(&mut self, frame: Frame) {
        if self.frame.as_ref() == Some(&frame) {
            return;
        }
        self.frame = Some(frame);
        self.dirty = true;
        self.try_commit();
    }

    fn margins(&self) -> (i32, i32) {
        let off = self.frame.as_ref().map_or((0, 0), |f| f.pet_offset);
        (
            (self.pet_pos.1 - off.1).max(0),
            (self.pet_pos.0 - off.0).max(0),
        )
    }

    fn clamp_pet(&self, x: i32, y: i32) -> (i32, i32) {
        let (pw, ph) = self.frame.as_ref().map_or((0, 0), |f| f.pet_size);
        let (mut x, mut y) = (x.max(0), y.max(0));
        if let Some((ow, oh)) = self.output_size() {
            x = x.min((ow - pw).max(0));
            y = y.min((oh - ph).max(0));
        }
        (x, y)
    }

    /// Attach and commit the pending frame if (and only if) the protocol allows it.
    fn try_commit(&mut self) {
        if !self.configured || self.closed || !self.dirty {
            return;
        }
        let Some(frame) = self.frame.as_ref() else {
            return;
        };
        let (lw, lh) = frame.logical_size();
        if lw == 0 || lh == 0 || frame.pixels.len() < (frame.width * frame.height) as usize {
            return;
        }

        // A size change is a request; the compositor answers with a configure, and only
        // then do we attach a buffer of the new size.
        if (lw, lh) != self.requested_size {
            self.requested_size = (lw, lh);
            self.size_pending = true;
            self.layer.set_size(lw, lh);
            let (top, left) = self.margins();
            self.layer.set_margin(top, 0, 0, left);
            self.layer.commit();
            return;
        }
        if self.size_pending {
            return;
        }

        let (w, h) = (frame.width as i32, frame.height as i32);
        let Ok((buffer, canvas)) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
        else {
            eprintln!("nagatha: warning: could not allocate a wl_shm buffer");
            return;
        };
        for (dst, px) in canvas.chunks_exact_mut(4).zip(&frame.pixels) {
            dst.copy_from_slice(&px.to_le_bytes());
        }

        let bbox = frame.opaque_bbox();
        let scale = frame.scale.max(1);
        let (top, left) = self.margins();

        let surface = self.layer.wl_surface();
        surface.set_buffer_scale(scale);
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_err() {
            return;
        }

        // Only the opaque part of the picture receives pointer input.
        if let Some((x, y, bw, bh)) = bbox {
            if let Ok(region) = Region::new(&self.compositor) {
                region.add(x, y, bw, bh);
                surface.set_input_region(Some(region.wl_region()));
            }
        }

        self.layer.set_margin(top, 0, 0, left);
        self.layer.commit();
        self.buffer = Some(buffer);
        self.dirty = false;
    }

    // --- event loop ------------------------------------------------------------------------

    /// Dispatch, flush, sleep until the compositor (or one of `extra`) has data or
    /// `timeout` passes, read, dispatch again. Returns which of `extra` are readable.
    ///
    /// This is the whole reason the pet costs ~0 CPU when nothing is happening.
    pub fn wait(
        &mut self,
        queue: &mut EventQueue<Overlay>,
        extra: &[BorrowedFd<'_>],
        timeout: Option<Duration>,
    ) -> Result<Vec<bool>, PlatformError> {
        queue.dispatch_pending(self).map_err(wl_err)?;
        // A full socket buffer (WouldBlock) is fine: we retry on the next round.
        let _ = queue.flush();

        let mut ready = vec![false; extra.len()];
        let Some(guard) = queue.prepare_read() else {
            // Events were already queued; handle them without sleeping.
            queue.dispatch_pending(self).map_err(wl_err)?;
            return Ok(ready);
        };

        let wl_fd = guard.connection_fd();
        let mut fds = Vec::with_capacity(extra.len() + 1);
        fds.push(PollFd::new(&wl_fd, PollFlags::IN));
        for fd in extra {
            fds.push(PollFd::new(fd, PollFlags::IN));
        }
        let ts = timeout.map(|d| rustix::event::Timespec {
            tv_sec: d.as_secs() as _,
            tv_nsec: d.subsec_nanos() as _,
        });
        let polled = poll(&mut fds, ts.as_ref());

        let any = matches!(polled, Ok(n) if n > 0);
        let wl_ready = any && fds[0].revents().contains(PollFlags::IN);
        for (i, r) in ready.iter_mut().enumerate() {
            *r = any
                && fds[i + 1]
                    .revents()
                    .intersects(PollFlags::IN | PollFlags::HUP);
        }
        drop(fds);

        if wl_ready {
            // WouldBlock just means another reader got there first.
            let _ = guard.read();
        } else {
            drop(guard);
        }
        queue.dispatch_pending(self).map_err(wl_err)?;
        let _ = queue.flush();
        Ok(ready)
    }

    /// Idle/resume events collected since the last call.
    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Take (or give back) keyboard focus. The pet normally never has it; while typing
    /// it grabs the keyboard exclusively, so the caller must always turn this off again
    /// (Enter, Escape, or a timeout).
    pub fn set_typing(&mut self, on: bool) {
        if self.typing == on {
            return;
        }
        self.typing = on;
        self.layer.set_keyboard_interactivity(if on {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        });
        self.layer.commit();
    }

    /// True while she is being dragged around (held and moved past the click slop).
    pub fn is_dragging(&self) -> bool {
        self.grab.is_some_and(|g| g.moved)
    }

    pub fn is_typing(&self) -> bool {
        self.typing
    }

    /// Keys typed since the last call (only while typing).
    pub fn drain_text(&mut self) -> Vec<TextInput> {
        std::mem::take(&mut self.text)
    }

    /// Clicks and drags collected since the last call.
    pub fn drain_ui_events(&mut self) -> Vec<UiEvent> {
        std::mem::take(&mut self.ui_events)
    }

    /// Moving does not need a new buffer, only new margins.
    fn commit_move(&mut self) {
        if !self.configured || self.closed {
            return;
        }
        let (top, left) = self.margins();
        self.layer.set_margin(top, 0, 0, left);
        self.layer.commit();
    }
}

// --- Wayland plumbing -------------------------------------------------------------------------

impl CompositorHandler for Overlay {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        // The app notices `scale()` changed and presents a re-rendered frame.
        self.scale = new_factor.max(1);
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for Overlay {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for Overlay {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.closed = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        _configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        // sctk already acked this configure. We always request an explicit size, so the
        // compositor's answer matches `requested_size`.
        self.configured = true;
        self.size_pending = false;
        self.dirty = self.frame.is_some();
        self.try_commit();
    }
}

impl SeatHandler for Overlay {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if self.idle_notification.is_some() {
            return;
        }
        if let Some(notifier) = &self.idle_notifier {
            let ms = (IDLE_TIMEOUT_SECS * 1000) as u32;
            // get_input_idle_notification (ignores idle inhibitors, e.g. a playing video)
            // exists from version 2 only; version 1 has get_idle_notification.
            let notification = if notifier.version() >= 2 {
                notifier.get_input_idle_notification(ms, &seat, qh, ())
            } else {
                notifier.get_idle_notification(ms, &seat, qh, ())
            };
            self.idle_notification = Some(notification);
        }
    }

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
        if capability == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for Overlay {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for e in events {
            if &e.surface != self.layer.wl_surface() {
                continue;
            }
            match e.kind {
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => {
                    self.grab = Some(Grab {
                        start: e.position,
                        last: e.position,
                        moved: false,
                    });
                }
                PointerEventKind::Motion { .. } => {
                    let Some(mut g) = self.grab else { continue };
                    if (e.position.0 - g.start.0).abs() + (e.position.1 - g.start.1).abs()
                        > CLICK_SLOP
                    {
                        g.moved = true;
                    }
                    let dx = (e.position.0 - g.last.0).round() as i32;
                    let dy = (e.position.1 - g.last.1).round() as i32;
                    if g.moved && (dx != 0 || dy != 0) {
                        // The surface moves under the cursor, so surface-local positions stay
                        // near the grab point: shift by the difference from the last position
                        // we applied.
                        self.pet_pos = self.clamp_pet(self.pet_pos.0 + dx, self.pet_pos.1 + dy);
                        g.last = (g.last.0 + f64::from(dx), g.last.1 + f64::from(dy));
                        self.commit_move();
                    }
                    self.grab = Some(g);
                }
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => {
                    if let Some(g) = self.grab.take() {
                        if g.moved {
                            self.ui_events.push(UiEvent::DragEnd {
                                x: self.pet_pos.0,
                                y: self.pet_pos.1,
                            });
                        } else {
                            self.ui_events.push(UiEvent::PetClicked);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl Overlay {
    fn key(&mut self, event: KeyEvent) {
        if !self.typing {
            return;
        }
        let input = match event.keysym {
            Keysym::Return | Keysym::KP_Enter => TextInput::Enter,
            Keysym::Escape => TextInput::Escape,
            Keysym::BackSpace => TextInput::Backspace,
            _ => match event.utf8 {
                Some(t) if !t.is_empty() && !t.chars().any(char::is_control) => TextInput::Text(t),
                _ => return,
            },
        };
        self.text.push(input);
    }
}

impl KeyboardHandler for Overlay {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.key(event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.key(event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
    }
}

impl ShmHandler for Overlay {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl Dispatch2<ext_idle_notifier_v1::ExtIdleNotifierV1, Overlay> for () {
    fn event(
        &self,
        _: &mut Overlay,
        _: &ext_idle_notifier_v1::ExtIdleNotifierV1,
        _: ext_idle_notifier_v1::Event,
        _: &Connection,
        _: &QueueHandle<Overlay>,
    ) {
    }
}

impl Dispatch2<ext_idle_notification_v1::ExtIdleNotificationV1, Overlay> for () {
    fn event(
        &self,
        state: &mut Overlay,
        _: &ext_idle_notification_v1::ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &Connection,
        _: &QueueHandle<Overlay>,
    ) {
        match event {
            // The core treats `IdleFor { secs > 0 }` as "user is away".
            ext_idle_notification_v1::Event::Idled => {
                state.events.push(Event::IdleFor {
                    secs: IDLE_TIMEOUT_SECS,
                });
            }
            ext_idle_notification_v1::Event::Resumed => state.events.push(Event::Resumed),
            _ => {}
        }
    }
}

delegate_registry!(Overlay);

impl ProvidesRegistryState for Overlay {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_dispatch2!(Overlay);
