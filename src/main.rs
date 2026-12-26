#![windows_subsystem = "windows"]
//! PM Installer: ticks a list of apps and installs them, from a flash drive, on any Windows 10 or 11 PC.
//!
//! This file owns the window. Frames are drawn by the CPU (`raster`) over a still background
//! (`art`), and only when something changed.

mod art;
mod bloat;
mod book;
mod bookmarks;
mod check;
#[cfg(feature = "dev")]
mod demo;
mod devices;
mod drivers;
mod eta;
mod files;
mod folder;
mod guard;
mod health;
mod icons;
mod installer;
mod logs;
mod net;
mod pc;
mod pictures;
mod portable;
mod power;
mod profiles;
mod queue;
mod raster;
mod screen;
mod setup;
mod shell;
mod shop;
mod sites;
mod source;
mod specs;
mod speed;
mod starter;
mod startmenu;
mod stats;
mod steps;
mod sync;
mod taskbar;
mod tasks;
mod trouble;
mod ui;
mod update;
mod walls;
mod when;
mod win;
mod zips;

use egui::{Context, ViewportId};
use std::{
    num::NonZeroU32,
    rc::Rc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{MouseButton, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::PhysicalKey,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    platform::windows::{Color, IconExtWindows, WindowAttributesExtWindows, WindowExtWindows},
    window::{Fullscreen, Icon, Theme, UserAttentionType, Window, WindowId, WindowLevel},
};

/// 60 frames a second at most, since nothing else paces a CPU-drawn window.
const FRAME: Duration = Duration::from_millis(16);

/// What other threads and Windows tell the window.
enum Nudge {
    /// Someone needs a new frame at this time.
    Wake(Instant),
    /// The screen isn't what it was.
    Screen,
    /// A drive was plugged in or pulled out.
    Drives,
    Devices,
}

struct Host {
    ctx: Context,
    app: ui::App,
    painter: Painter,
    window: Option<Shown>,
    next: Option<Instant>,
    last: Instant,
    seen: bool,
    icon: u16,
    /// Where the mouse was last.
    mouse: PhysicalPosition<f64>,
    tell: EventLoopProxy<Nudge>,
    /// The window may no longer fit where it is.
    unsettled: bool,
    /// The size it had to take on a small screen, and the one it would rather have, in points.
    squeezed: Option<([i32; 2], [f64; 2])>,
    maximized: bool,
    /// What it goes back to, while it's the small bar with a license number.
    before: Option<Before>,
    /// Where someone has put that bar.
    bar_place: Option<[i32; 2]>,
}

struct Before {
    maximized: bool,
    size: PhysicalSize<u32>,
    place: PhysicalPosition<i32>,
}

struct Shown {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    input: egui_winit::State,
}

/// Turns egui's output into pixels.
#[derive(Default)]
pub struct Painter {
    textures: raster::Textures,
    art: Vec<u32>,
    art_for: (usize, usize, u32),
}

impl Painter {
    /// Has to happen for every frame egui makes, drawn or not: each change is only sent once.
    pub fn learn(&mut self, out: &mut egui::FullOutput) {
        self.textures.update(&out.textures_delta);
        out.textures_delta.clear();
    }

    pub fn paint(&mut self, ctx: &Context, out: egui::FullOutput, pixels: &mut [u32], w: usize, h: usize) {
        let scale = out.pixels_per_point;
        let wanted = (w, h, scale.to_bits());
        if self.art_for != wanted {
            art::paint(&mut self.art, w, h, scale);
            self.textures.backdrop = art::soften(&self.art, w, h, scale);
            self.art_for = wanted;
        }
        pixels.copy_from_slice(&self.art);
        let shapes = ctx.tessellate(out.shapes, scale);
        raster::draw(pixels, w, h, scale, &self.textures, &shapes);
    }
}

impl Host {
    fn frame(&mut self) {
        let Some(shown) = &mut self.window else { return };
        let size = shown.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        self.last = Instant::now();
        self.next = None;

        let native = shown.window.scale_factor() as f32;
        let scale = if self.before.is_some() { native } else { screen::scale(size.width, size.height, native) };
        self.ctx.options_mut(|o| o.zoom_factor = scale / native);
        let mut raw = shown.input.take_egui_input(&shown.window);
        if let Some(view) = raw.viewports.get_mut(&ViewportId::ROOT) {
            view.native_pixels_per_point = Some(native);
        }
        let mut out = self.ctx.run_ui(raw, |ui| self.app.ui(ui));
        shown.input.handle_platform_output(&shown.window, std::mem::take(&mut out.platform_output));
        let delay = out.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);

        self.painter.learn(&mut out);
        if shown.surface.resize(w, h).is_ok()
            && let Ok(mut buffer) = shown.surface.buffer_mut()
        {
            self.painter.paint(&self.ctx, out, &mut buffer, w.get() as usize, h.get() as usize);
            let _ = buffer.present();
        }
        if !self.seen {
            // Shown only once there's something on it, so it never flashes white.
            self.seen = true;
            shown.window.set_visible(true);
            shown.window.focus_window();
        }
        self.wake_at(Instant::now().checked_add(delay));
    }

    fn wake_at(&mut self, at: Option<Instant>) {
        let Some(at) = at else { return };
        let at = at.max(self.last + FRAME);
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
    }

    /// Puts the window where all of it can be seen. One that had to be made smaller grows back when
    /// there's room again.
    fn settle(&mut self, first: bool) {
        let Some(Shown { window, .. }) = &self.window else { return };
        if window.is_maximized() || window.is_minimized() == Some(true) || window.fullscreen().is_some() {
            return;
        }
        let Some(work) = handle(window).and_then(win::work_area) else { return };
        let (scale, inner, outer) = (window.scale_factor(), window.inner_size(), window.outer_size());
        let now = [inner.width as i32, inner.height as i32];
        let frame = [outer.width as i32 - now[0], outer.height as i32 - now[1]];
        let points = match self.squeezed {
            _ if first => Some(screen::USUAL),
            Some((size, points)) if size == now => Some(points),
            _ => None,
        };
        let want = points.map_or(now, |p| p.map(|v| (v * scale).round() as i32));
        let at = window.outer_position().ok().filter(|_| !first).map(|p| [p.x, p.y]);
        if self.before.is_some() {
            let (_, place) = screen::fit(work, [0, 0], now, at);
            return window.set_outer_position(PhysicalPosition::new(place[0], place[1]));
        }
        let (size, place) = screen::fit(work, frame, want, at);
        self.squeezed = (size != want).then(|| (size, want.map(|v| v as f64 / scale)));
        if size != now {
            let _ = window.request_inner_size(PhysicalSize::new(size[0] as u32, size[1] as u32));
        }
        if at != Some(place) {
            window.set_outer_position(PhysicalPosition::new(place[0], place[1]));
        }
    }

    /// Turns the window into the small bar with a license number, or back into what it was.
    fn reshape(&mut self) {
        let Some(Shown { window, .. }) = &self.window else { return };
        let Some(own) = handle(window) else { return };
        if self.app.is_bar() && self.before.is_none() {
            let Some(work) = win::work_area(own) else { return };
            let maximized = window.is_maximized();
            if maximized {
                window.set_maximized(false);
            }
            self.before = Some(Before { maximized, size: window.inner_size(), place: window.outer_position().unwrap_or_default() });
            let scale = window.scale_factor();
            let edge = (12.0 * scale).round() as i32;
            // Above the taskbar, where few installers are.
            let within = [work[0] + edge, work[1] + edge, work[2] - edge, work[3] - edge];
            let want = self.app.bar_size(((within[2] - within[0]) as f64 / scale) as f32).map(|v| (v as f64 * scale).ceil() as i32);
            let (size, place) = screen::fit(within, [0, 0], want, Some(self.bar_place.unwrap_or([(work[0] + work[2] - want[0]) / 2, work[3]])));
            window.set_min_inner_size(None::<PhysicalSize<u32>>);
            window.set_resizable(false);
            window.set_decorations(false);
            window.set_window_level(WindowLevel::AlwaysOnTop);
            let _ = window.request_inner_size(PhysicalSize::new(size[0] as u32, size[1] as u32));
            window.set_outer_position(PhysicalPosition::new(place[0], place[1]));
            // The last thing, since any of the others would undo it.
            win::stay_behind(own, true);
        } else if !self.app.is_bar()
            && let Some(before) = self.before.take()
        {
            self.bar_place = window.outer_position().ok().map(|p| [p.x, p.y]);
            win::stay_behind(own, false);
            window.set_window_level(WindowLevel::Normal);
            window.set_decorations(true);
            window.set_resizable(true);
            window.set_min_inner_size(Some(PhysicalSize::<u32>::from(screen::SMALLEST)));
            let _ = window.request_inner_size(before.size);
            window.set_outer_position(before.place);
            if before.maximized {
                window.set_maximized(true);
            }
            window.focus_window();
            self.unsettled = true;
        } else {
            return;
        }
        window.request_redraw();
    }

    /// Fills the whole screen while the app wants that.
    fn fill(&self) {
        let Some(Shown { window, .. }) = &self.window else { return };
        if self.app.fills_screen() != window.fullscreen().is_some() {
            window.set_fullscreen(self.app.fills_screen().then_some(Fullscreen::Borderless(None)));
            window.request_redraw();
        }
    }

    /// The taskbar icon says how a run ended, and flashes if nobody is looking at the window.
    fn show_outcome(&mut self) {
        let (Some(shown), now) = (&self.window, self.app.icon()) else { return };
        if now == self.icon {
            return;
        }
        self.icon = now;
        shown.window.set_window_icon(icon(now, 32));
        shown.window.set_taskbar_icon(icon(now, 256));
        if now != 1 && !shown.window.has_focus() {
            shown.window.request_user_attention(Some(UserAttentionType::Informational));
        }
    }

    /// Opens the file dialogs the app asked for, on top of our window.
    fn answer(&mut self) {
        for ask in std::mem::take(&mut self.app.asks) {
            let Some(shown) = &self.window else { return };
            let dialog = rfd::FileDialog::new().set_parent(&shown.window);
            #[cfg(feature = "dev")]
            let dialog = if demo::on() { dialog.set_directory(demo::downloads()) } else { dialog };
            let path = match ask {
                ui::Ask::Installer => dialog.add_filter("Installers", &["exe", "msi", "msix", "appx", "msixbundle", "appxbundle", "bat", "cmd", "zip"]).pick_file(),
                ui::Ask::Logo => dialog.add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "gif", "ico"]).pick_file(),
                ui::Ask::Wallpaper(_, place) => dialog.set_title(["Picture for the desktop", "Picture for the lock screen"][place]).add_filter("Pictures", &pictures::KINDS).pick_file(),
                ui::Ask::Bookmarks => dialog.add_filter("Bookmarks", &["html", "htm"]).pick_file(),
                ui::Ask::MainFolder => dialog.set_title("PM Installer folder on the main PC").set_directory(self.app.main_folder()).pick_folder(),
            };
            if let Some(path) = path {
                self.app.picked(ask, path);
            }
            self.ctx.request_repaint();
        }
    }
}

impl ApplicationHandler<Nudge> for Host {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("PM Installer")
            .with_inner_size(LogicalSize::<f64>::from(screen::USUAL))
            .with_min_inner_size(PhysicalSize::<u32>::from(screen::SMALLEST))
            .with_theme(Some(Theme::Dark))
            .with_title_background_color(Some(Color::from_rgb(8, 9, 12)))
            .with_window_icon(icon(1, 32))
            .with_taskbar_icon(icon(1, 256))
            .with_visible(false);
        let window = Rc::new(events.create_window(attributes).expect("open a window"));
        let screen = softbuffer::Context::new(window.clone()).expect("reach the screen");
        let surface = softbuffer::Surface::new(&screen, window.clone()).expect("draw on the window");
        let input = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, &window, Some(window.scale_factor() as f32), Some(Theme::Dark), Some(8192));
        if let Some(handle) = handle(&window) {
            let tell = self.tell.clone();
            win::watch(handle, move |changed| {
                _ = tell.send_event(match changed {
                    win::Changed::Screen => Nudge::Screen,
                    win::Changed::Drives => Nudge::Drives,
                    win::Changed::Devices => Nudge::Devices,
                })
            });
        }
        self.window = Some(Shown { window, surface, input });
        self.settle(true);
        self.app.look_around();
        self.frame();
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. })
            && let Some(shown) = &self.window
        {
            self.next = None;
            shown.window.request_redraw();
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, nudge: Nudge) {
        match nudge {
            Nudge::Wake(at) => self.wake_at(Some(at)),
            Nudge::Screen => self.unsettled = true,
            Nudge::Drives => self.app.look_for_drive(),
            Nudge::Devices => self.app.devices_changed(),
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(shown) = &mut self.window else { return };
        match event {
            WindowEvent::RedrawRequested => return self.frame(),
            WindowEvent::CursorMoved { position, .. } => self.mouse = position,
            // When the mouse comes back to the very spot it left, say after a dialog closed over
            // it, winit doesn't mention where it is, and the next click would go nowhere.
            WindowEvent::CursorEntered { device_id } => {
                let _ = shown.input.on_window_event(&shown.window, &WindowEvent::CursorMoved { device_id, position: self.mouse });
            }
            // Every key does nothing but light up while they're tested.
            WindowEvent::KeyboardInput { ref event, is_synthetic, .. } if self.app.wants_keys() => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.app.key(code, event.state.is_pressed(), event.repeat, is_synthetic, win::message_time());
                }
                return;
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let number = match button {
                    MouseButton::Left => 0,
                    MouseButton::Right => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Back => 3,
                    MouseButton::Forward => 4,
                    MouseButton::Other(_) => usize::MAX,
                };
                self.app.button(number, state.is_pressed(), win::message_time());
            }
            WindowEvent::CloseRequested => {
                self.app.close();
                return self.wake_at(Some(Instant::now()));
            }
            _ => {}
        }
        let resized = matches!(event, WindowEvent::Resized(_));
        if resized {
            // The size it goes back to may be from before the screen changed.
            let was = std::mem::replace(&mut self.maximized, shown.window.is_maximized());
            self.unsettled |= was && !self.maximized && shown.window.is_minimized() != Some(true);
        }
        if shown.input.on_window_event(&shown.window, &event).repaint {
            self.wake_at(Some(Instant::now()));
        }
        if resized {
            shown_redraw(&self.window);
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.answer();
        if self.app.quit {
            // Without this it would sleep first, and only leave when something woke it.
            events.set_control_flow(ControlFlow::Poll);
            return events.exit();
        }
        if std::mem::take(&mut self.app.drag)
            && let Some(shown) = &self.window
        {
            let _ = shown.window.drag_window();
        }
        self.reshape();
        self.fill();
        if std::mem::take(&mut self.unsettled) {
            self.settle(false);
        }
        self.show_outcome();
        events.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

fn handle(window: &Window) -> Option<isize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

fn icon(number: u16, size: u32) -> Option<Icon> {
    Icon::from_resource(number, Some(PhysicalSize::new(size, size))).ok()
}

fn shown_redraw(window: &Option<Shown>) {
    if let Some(shown) = window {
        shown.window.request_redraw();
    }
}

/// A window app that crashes just vanishes. This says why first, and keeps a note of it.
fn explain_crashes() {
    std::panic::set_hook(Box::new(|info| {
        let text = format!("PM Installer {} on {}\n{info}", update::VERSION, win::version());
        let logs = book::Folders::find().logs();
        let (date, time) = win::now();
        let file = logs.join(format!("{} {date} {time}.txt", logs::CRASH));
        let _ = std::fs::create_dir_all(&logs);
        let _ = std::fs::write(&file, &text);
        if std::thread::current().name() == Some("main") {
            let about = format!("PM Installer ran into an error and has to close. Installs that have started carry on.\n\n{text}\n\nThis is also saved in {}", file.display());
            rfd::MessageDialog::new().set_title("PM Installer").set_level(rfd::MessageLevel::Error).set_description(about).show();
        }
    }));
}

fn main() {
    #[cfg(feature = "dev")]
    {
        demo::act_as_installer();
        if let Some(dir) = std::env::var_os("PM_INSTALLER_SHOTS") {
            return ui::shots::save_all(std::path::Path::new(&dir), book::Folders::find());
        }
    }
    explain_crashes();
    let args: Vec<String> = std::env::args().collect();
    if let [_, after, pid] = &args[..]
        && after == "--after"
    {
        // Opened by the version this one replaces, which is about to end.
        win::wait_for(pid.parse().unwrap_or(0));
    }
    if !win::first_copy() {
        rfd::MessageDialog::new().set_title("PM Installer").set_description("PM Installer is already open.").show();
        return;
    }
    #[cfg(feature = "dev")]
    if args.iter().any(|a| a == "--demo") {
        demo::set_up().expect("make the dummy data");
    }
    let folders = book::Folders::find();
    let events = EventLoop::<Nudge>::with_user_event().build().expect("start");
    let ctx = Context::default();
    let proxy: EventLoopProxy<Nudge> = events.create_proxy();
    let tell = proxy.clone();
    ctx.set_request_repaint_callback(move |info| {
        if let Some(at) = Instant::now().checked_add(info.delay) {
            let _ = proxy.send_event(Nudge::Wake(at));
        }
    });
    if let Ok(exe) = std::env::current_exe() {
        update::tidy(&exe);
    }
    let work = folders.work.clone();
    let app = ui::App::new(&ctx, folders);
    let mut host = Host { ctx, app, painter: Painter::default(), window: None, next: None, last: Instant::now() - FRAME, seen: false, icon: 1, mouse: PhysicalPosition::default(), tell, unsettled: false, squeezed: None, maximized: false, before: None, bar_place: None };
    let _ = events.run_app(&mut host);
    host.window = None;
    host.app.finish();
    #[cfg(feature = "dev")]
    if demo::on() {
        demo::clear();
    }
    // Leave no trace on the PC. Only empty folders can be removed this way.
    if std::fs::remove_dir(&work).is_ok() {
        let _ = work.parent().map(std::fs::remove_dir);
    }
}
