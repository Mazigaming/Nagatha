use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_dispatch2, delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    reexports::client::{
        globals::registry_queue_init,
        protocol::{wl_seat, wl_seat::WlSeat},
        Connection, EventQueue, QueueHandle,
    },
    registry::{ProvidesRegistryState, RegistryState},
    shell::{
        wlr_layer::{
            self, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use thiserror::Error;
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};

pub mod frame;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("wayland error: {0}")]
    Wayland(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("config error: {0}")]
    Config(String),
}

pub struct Overlay {
    _conn: Connection,
    _qh: QueueHandle<Overlay>,
    _compositor: CompositorState,
    shm: Shm,
    _layer_shell: LayerShell,
    layer_surface: Option<LayerSurface>,
    registry_state: RegistryState,
    output_state: OutputState,
    pool: Option<SlotPool>,
    pool_size: usize,
    _buffer: Option<smithay_client_toolkit::shm::slot::Buffer>,
    _idle_notification: Option<ext_idle_notification_v1::ExtIdleNotificationV1>,
    pending_idle: Option<bool>,
    pub scale: u32,
    pub position: (i32, i32),
    pub size: (u32, u32),
    pending_frame: Option<Vec<u32>>,
}

impl Overlay {
    pub fn new() -> Result<(Self, EventQueue<Overlay>), PlatformError> {
        let conn =
            Connection::connect_to_env().map_err(|e| PlatformError::Wayland(e.to_string()))?;
        let (globals, queue) =
            registry_queue_init(&conn).map_err(|e| PlatformError::Wayland(e.to_string()))?;
        let qh = queue.handle();

        let compositor = CompositorState::bind(&globals, &qh)
            .map_err(|e| PlatformError::Wayland(e.to_string()))?;
        let shm = Shm::bind(&globals, &qh).map_err(|e| PlatformError::Wayland(e.to_string()))?;
        let layer_shell =
            LayerShell::bind(&globals, &qh).map_err(|e| PlatformError::Wayland(e.to_string()))?;

        let surface = compositor.create_surface(&qh);
        let layer_surface =
            layer_shell.create_layer_surface(&qh, surface, Layer::Top, Some("nagatha"), None);
        layer_surface.set_size(200, 200);
        layer_surface.set_anchor(wlr_layer::Anchor::TOP | wlr_layer::Anchor::LEFT);
        layer_surface.set_exclusive_zone(-1);
        layer_surface.commit();

        let registry_state = RegistryState::new(&globals);
        let qh_clone = qh.clone();
        let seat: Option<WlSeat> = registry_state.bind_one(&qh, 1..=10, ()).ok();
        let idle_notification = seat.and_then(|seat| {
            let notifier: ext_idle_notifier_v1::ExtIdleNotifierV1 =
                registry_state.bind_one(&qh, 1..=2, ()).ok()?;
            Some(notifier.get_input_idle_notification(60000, &seat, &qh, ()))
        });

        let overlay = Self {
            _conn: conn,
            _qh: qh,
            _compositor: compositor,
            shm,
            _layer_shell: layer_shell,
            layer_surface: Some(layer_surface),
            registry_state,
            output_state: OutputState::new(&globals, &qh_clone),
            pool: None,
            pool_size: 0,
            _buffer: None,
            _idle_notification: idle_notification,
            pending_idle: None,
            scale: 1,
            position: (0, 0),
            size: (200, 200),
            pending_frame: None,
        };
        Ok((overlay, queue))
    }

    pub fn present(&mut self, frame: frame::Frame) {
        self.pending_frame = Some(frame.pixels);
        self.size = (frame.width, frame.height);
        self.commit_frame();
    }

    fn commit_frame(&mut self) {
        let pixels = match &self.pending_frame {
            Some(p) => p,
            None => return,
        };
        let (w, h) = self.size;
        let size = (w * h * 4) as usize;

        if self.pool_size < size {
            let mut new_pool = match SlotPool::new(size, &self.shm) {
                Ok(p) => p,
                Err(_) => return,
            };
            let stride = (w * 4) as i32;
            let result = new_pool.create_buffer(
                w as i32,
                h as i32,
                stride,
                smithay_client_toolkit::reexports::client::protocol::wl_shm::Format::Argb8888,
            );
            let (buffer, canvas) = match result {
                Ok(b) => b,
                Err(_) => return,
            };
            for (i, pixel) in pixels.iter().enumerate() {
                let bytes = pixel.to_le_bytes();
                canvas[4 * i] = bytes[0];
                canvas[4 * i + 1] = bytes[1];
                canvas[4 * i + 2] = bytes[2];
                canvas[4 * i + 3] = bytes[3];
            }
            if let Some(ref ls) = &self.layer_surface {
                let _ = buffer.attach_to(ls.wl_surface());
                ls.wl_surface().damage_buffer(0, 0, w as i32, h as i32);
                ls.wl_surface().commit();
            }
            self.pool = Some(new_pool);
            self.pool_size = size;
            self._buffer = Some(buffer);
            return;
        }

        let pool = match &mut self.pool {
            Some(p) => p,
            None => return,
        };

        let stride = (w * 4) as i32;
        let result = pool.create_buffer(
            w as i32,
            h as i32,
            stride,
            smithay_client_toolkit::reexports::client::protocol::wl_shm::Format::Argb8888,
        );
        let (buffer, canvas) = match result {
            Ok(b) => b,
            Err(_) => return,
        };
        for (i, pixel) in pixels.iter().enumerate() {
            let bytes = pixel.to_le_bytes();
            canvas[4 * i] = bytes[0];
            canvas[4 * i + 1] = bytes[1];
            canvas[4 * i + 2] = bytes[2];
            canvas[4 * i + 3] = bytes[3];
        }
        if let Some(ref ls) = &self.layer_surface {
            let _ = buffer.attach_to(ls.wl_surface());
            ls.wl_surface().damage_buffer(0, 0, w as i32, h as i32);
            ls.wl_surface().commit();
        }
        self._buffer = Some(buffer);
    }

    pub fn set_pos(&mut self, x: i32, y: i32) {
        self.position = (x, y);
        if let Some(ref ls) = &self.layer_surface {
            ls.set_margin(x, y, 0, 0);
            ls.commit();
        }
    }

    pub fn dispatch(&mut self, queue: &mut EventQueue<Overlay>) {
        let _ = queue.blocking_dispatch(self);
    }

    pub fn dispatch_pending(&mut self, queue: &mut EventQueue<Overlay>) {
        let _ = queue.dispatch_pending(self);
    }

    pub fn drain_idle_events(&mut self) -> Vec<nagatha_core::Event> {
        let mut events = Vec::new();
        if let Some(idle) = self.pending_idle.take() {
            if idle {
                events.push(nagatha_core::Event::IdleFor { secs: 0 });
            } else {
                events.push(nagatha_core::Event::Resumed);
            }
        }
        events
    }
}

impl CompositorHandler for Overlay {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
        _new_factor: i32,
    ) {
        self.scale = _new_factor as u32;
    }
    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
        _new_transform: smithay_client_toolkit::reexports::client::protocol::wl_output::Transform,
    ) {
    }
    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
        _output: &smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
        _output: &smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
    ) {
    }
    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
        _time: u32,
    ) {
    }
}

impl ShmHandler for Overlay {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl OutputHandler for Overlay {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
    ) {
    }
    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
    ) {
    }
    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for Overlay {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        self.layer_surface = None;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if configure.new_size.0 > 0 {
            self.size.0 = configure.new_size.0;
        }
        if configure.new_size.1 > 0 {
            self.size.1 = configure.new_size.1;
        }
        self.commit_frame();
    }
}

impl Dispatch2<wl_seat::WlSeat, Overlay> for () {
    fn event(
        &self,
        _state: &mut Overlay,
        _proxy: &wl_seat::WlSeat,
        _event: wl_seat::Event,
        _conn: &Connection,
        _qh: &QueueHandle<Overlay>,
    ) {
    }
}

impl Dispatch2<ext_idle_notifier_v1::ExtIdleNotifierV1, Overlay> for () {
    fn event(
        &self,
        _state: &mut Overlay,
        _proxy: &ext_idle_notifier_v1::ExtIdleNotifierV1,
        _event: ext_idle_notifier_v1::Event,
        _conn: &Connection,
        _qh: &QueueHandle<Overlay>,
    ) {
    }
}

impl Dispatch2<ext_idle_notification_v1::ExtIdleNotificationV1, Overlay> for () {
    fn event(
        &self,
        state: &mut Overlay,
        _proxy: &ext_idle_notification_v1::ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _conn: &Connection,
        _qh: &QueueHandle<Overlay>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => {
                state.pending_idle = Some(true);
            }
            ext_idle_notification_v1::Event::Resumed => {
                state.pending_idle = Some(false);
            }
            _ => {}
        }
    }
}

delegate_registry!(Overlay);

impl ProvidesRegistryState for Overlay {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    fn runtime_add_global(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _name: u32,
        _interface: &str,
        _version: u32,
    ) {
    }
    fn runtime_remove_global(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _name: u32,
        _interface: &str,
    ) {
    }
}

delegate_dispatch2!(Overlay);
