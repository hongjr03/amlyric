//! Winit event loop + event-driven idle sleep driving native D3D11/DirectComposition overlay.
mod render;
mod state;
mod window;

use crate::{
    audio::{AppleMusicMatcher, Meter},
    config, playback,
};
use amlyric_core::geom::Point;
use raw_window_handle::HasWindowHandle;
use render::Renderer;
use state::AppState;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use window as win;
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, DeviceEvents, EventLoop, EventLoopProxy},
    platform::windows::WindowAttributesExtWindows,
    window::{CursorIcon, Window, WindowAttributes, WindowId, WindowLevel},
};

#[derive(Debug, Clone, Copy)]
enum AppEvent {
    Wake,
}

struct Host {
    shared: playback::Shared,
    _worker: playback::Worker,
    meter: Meter,
    state: AppState,
    window: Option<Arc<Window>>,
    hwnd: Option<isize>,
    renderer: Option<Renderer>,
    click_through: bool,
    wheel_accum: f32,
    keep_running: bool,
    shown: bool,
    frontmost_fullscreen: bool,
    hidden_fullscreen: bool,
    last_fullscreen_check: Instant,
    next_frame: Instant,
}

impl Host {
    fn new(proxy: EventLoopProxy<AppEvent>) -> Self {
        let cfg = config::load();
        let shared = playback::shared();
        let wake_pb = proxy.clone();
        let worker = playback::spawn_with(
            shared.clone(),
            playback::default_players(),
            playback::default_lyrics_providers(),
            move || {
                let _ = wake_pb.send_event(AppEvent::Wake);
            },
        );
        let wake_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = proxy.send_event(AppEvent::Wake);
        });
        let now = Instant::now();
        Self {
            shared,
            _worker: worker,
            meter: Meter::with_matcher(Arc::new(AppleMusicMatcher)),
            state: AppState::new(cfg, Some(wake_fn)),
            window: None,
            hwnd: None,
            renderer: None,
            click_through: true,
            wheel_accum: 0.0,
            keep_running: false,
            shown: false,
            frontmost_fullscreen: false,
            hidden_fullscreen: false,
            last_fullscreen_check: now - Duration::from_secs(1),
            next_frame: now,
        }
    }

    fn refresh_fullscreen(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.last_fullscreen_check) >= Duration::from_millis(250) {
            self.last_fullscreen_check = now;
            self.frontmost_fullscreen =
                self.hwnd.is_some_and(win::frontmost_is_fullscreen) && !self.state.is_dragging();
        }
        let should_hide = self.frontmost_fullscreen && self.state.hide_in_fullscreen();
        if should_hide != self.hidden_fullscreen {
            self.hidden_fullscreen = should_hide;
            if let Some(window) = &self.window {
                if should_hide {
                    window.set_visible(false);
                } else if self.shown {
                    window.set_visible(true);
                    if let Some(hwnd) = self.hwnd {
                        win::configure_window(hwnd, self.click_through);
                    }
                    window.request_redraw();
                }
            }
        }
        self.hidden_fullscreen
    }

    fn sync_interaction(&mut self, now: Instant) {
        if self.hidden_fullscreen || self.frontmost_fullscreen {
            self.click_through = true;
            if let Some(hwnd) = self.hwnd {
                win::configure_window(hwnd, true);
            }
            if self.state.update_hover(None, now)
                && let Some(window) = &self.window
            {
                window.request_redraw();
            }
            return;
        }
        let dpi_scale = self
            .window
            .as_ref()
            .map_or(1.0, |w| w.scale_factor() as f32);
        let cursor_logical = win::pointer().and_then(|p| self.state.cursor_logical(p, dpi_scale));
        if self.state.update_hover(cursor_logical, now)
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
        let cursor_on_overlay = cursor_logical.is_some_and(|p| self.state.hit(p));
        let interactive = if self.state.is_dragging() {
            true
        } else if cursor_on_overlay && win::ctrl_down() {
            !self.click_through || !win::primary_down()
        } else {
            false
        };
        self.click_through = !interactive;
        if let Some(hwnd) = self.hwnd {
            win::configure_window(hwnd, self.click_through);
        }
        if interactive
            && !self.state.is_dragging()
            && let Some(window) = &self.window
        {
            window.set_cursor(CursorIcon::Grab);
        }
    }

    fn draw_frame(&mut self) {
        let now = Instant::now();
        if self.refresh_fullscreen(now) {
            return;
        }
        self.sync_interaction(now);
        let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) else {
            return;
        };
        let dpi_scale = window.scale_factor() as f32;
        renderer
            .text
            .set_scale(self.state.effective_scale(dpi_scale));
        let view_state = self.shared.lock().unwrap().clone();
        let audio = if view_state.snap.as_ref().is_some_and(|s| s.playing) {
            self.meter.levels()
        } else {
            Default::default()
        };
        let Some(out) = self
            .state
            .step(now, dpi_scale, &view_state, audio, &renderer.text)
        else {
            return;
        };
        if let Some(upload) = &out.upload {
            renderer.upload(upload);
        }
        if out.desktop.place(window) {
            renderer.resize(out.desktop.width, out.desktop.height);
        }
        if out.desktop.width == 0 || out.desktop.height == 0 {
            return;
        }
        renderer.render(out.effective_scale, &out.aurora, &out.scene, out.ms);
        if !self.shown {
            window.set_visible(true);
            if let Some(hwnd) = self.hwnd {
                win::configure_window(hwnd, self.click_through);
            }
            self.shown = true;
            window.request_redraw();
        }
        self.keep_running = out.playing || out.animating;
        self.next_frame = Instant::now() + Duration::from_millis(16);
    }
}

impl ApplicationHandler<AppEvent> for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let desktop = win::Desktop::at(win::pointer().unwrap_or([0, 0])).unwrap_or(win::Desktop {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        });
        let attrs = WindowAttributes::default()
            .with_title("amlyric")
            .with_decorations(false)
            .with_transparent(true)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_resizable(false)
            .with_active(false)
            .with_skip_taskbar(true)
            .with_undecorated_shadow(false)
            .with_drag_and_drop(false)
            .with_position(PhysicalPosition::new(desktop.left, desktop.top))
            .with_inner_size(PhysicalSize::new(desktop.width, desktop.height));
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("create overlay window"),
        );
        let hwnd = window.window_handle().ok().and_then(|h| match h.as_raw() {
            raw_window_handle::RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
            _ => None,
        });
        if let Some(hwnd) = hwnd {
            win::configure_window(hwnd, self.click_through);
        }
        win::disable_window_shadow(&window);

        let scale = window.scale_factor() as f32;
        desktop.place(&window);
        let hwnd_val = hwnd.expect("win32 overlay HWND");
        let renderer = Renderer::new(hwnd_val, desktop.width, desktop.height)
            .expect("initialize D3D11/DirectComposition renderer");
        renderer.text.set_scale(self.state.effective_scale(scale));

        self.window = Some(window);
        self.hwnd = hwnd;
        self.renderer = Some(renderer);
        self.draw_frame();
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: AppEvent) {
        if self.hidden_fullscreen {
            return;
        }
        if !self.shown {
            self.draw_frame();
        } else if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.state.persist_now();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(window) = &self.window {
                    let eff = self.state.effective_scale(window.scale_factor() as f32);
                    let logical = Point::new(position.x as f32 / eff, position.y as f32 / eff);
                    if self.state.update_hover(Some(logical), Instant::now()) {
                        window.request_redraw();
                    }
                    if self.state.is_dragging() {
                        window.set_cursor(CursorIcon::Grabbing);
                        window.request_redraw();
                    } else if self.state.hit(logical) {
                        window.set_cursor(CursorIcon::Grab);
                    } else {
                        window.set_cursor(CursorIcon::Default);
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if self.state.update_hover(None, Instant::now())
                    && let Some(window) = &self.window
                {
                    window.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if win::ctrl_down() {
                    let delta_lines = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 24.0,
                    };
                    self.wheel_accum += delta_lines;
                    let steps = self.wheel_accum.trunc() as i32;
                    self.wheel_accum -= steps as f32;
                    if steps != 0
                        && let Some(window) = &self.window
                        && self
                            .state
                            .adjust_ui_scale(steps, window.scale_factor() as f32)
                    {
                        window.request_redraw();
                    }
                } else {
                    self.wheel_accum = 0.0;
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if !self.click_through
                    && let Some(cursor) = win::pointer()
                    && self
                        .window
                        .as_ref()
                        .is_some_and(|w| self.state.hit_screen(cursor, w.scale_factor() as f32))
                    && self.state.begin_drag(cursor)
                {
                    if let Some(hwnd) = self.hwnd {
                        win::capture(hwnd);
                    }
                    if let Some(window) = &self.window {
                        window.set_cursor(CursorIcon::Grabbing);
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Middle,
                ..
            } => {
                if win::ctrl_down()
                    && let Some(window) = &self.window
                    && self.state.reset_ui_scale(window.scale_factor() as f32)
                {
                    window.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                if self.state.is_dragging() {
                    self.state.end_drag();
                    win::release();
                    if let Some(window) = &self.window {
                        window.set_cursor(CursorIcon::Grab);
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => self.draw_frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.refresh_fullscreen(now) {
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(250)));
            return;
        }
        self.sync_interaction(now);
        if self.keep_running || self.state.is_dragging() {
            if now >= self.next_frame {
                self.next_frame = now + Duration::from_millis(16);
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(80)));
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if self.state.is_dragging() {
            win::release();
        }
        self.state.persist_now();
    }
}

pub fn run() -> Result<(), String> {
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|e| format!("event loop: {e}"))?;
    event_loop.listen_device_events(DeviceEvents::Never);
    let mut host = Host::new(event_loop.create_proxy());
    event_loop
        .run_app(&mut host)
        .map_err(|e| format!("run loop: {e}"))
}
