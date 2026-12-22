#![windows_subsystem = "windows"]
//! PM Installer: ticks a list of apps and installs them, from a flash drive, on any Windows 10 or 11 PC.
//!
//! This file owns the window. Frames are drawn by the CPU (`raster`) over a still background
//! (`art`), and only when something changed.

mod art;
mod book;
#[cfg(feature = "dev")]
mod demo;
mod eta;
mod files;
mod guard;
mod icons;
mod installer;
mod net;
mod pc;
mod queue;
mod raster;
mod shell;
mod shop;
mod specs;
mod stats;
mod tasks;
mod trouble;
mod ui;
mod update;
mod win;

use egui::{Context, ViewportId};
use std::{
    num::NonZeroU32,
    rc::Rc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::windows::{Color, IconExtWindows, WindowAttributesExtWindows, WindowExtWindows},
    window::{Icon, Theme, UserAttentionType, Window, WindowId},
};

/// 60 frames a second at most, since nothing else paces a CPU-drawn window.
const FRAME: Duration = Duration::from_millis(16);

/// Someone needs a new frame at this time.
struct Wake(Instant);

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

        let mut raw = shown.input.take_egui_input(&shown.window);
        if let Some(view) = raw.viewports.get_mut(&ViewportId::ROOT) {
            view.native_pixels_per_point = Some(shown.window.scale_factor() as f32);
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
                ui::Ask::Installer => dialog.add_filter("Installers", &["exe", "msi", "msix", "appx", "msixbundle", "appxbundle", "bat", "cmd"]).pick_file(),
                ui::Ask::Logo => dialog.add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "gif", "ico"]).pick_file(),
                ui::Ask::MainFolder => dialog.set_title("PM Installer folder on the main PC").set_directory(self.app.main_folder()).pick_folder(),
            };
            if let Some(path) = path {
                self.app.picked(ask, path);
            }
            self.ctx.request_repaint();
        }
    }
}

impl ApplicationHandler<Wake> for Host {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("PM Installer")
            .with_inner_size(LogicalSize::new(1000.0, 680.0))
            .with_min_inner_size(LogicalSize::new(760.0, 560.0))
            .with_theme(Some(Theme::Dark))
            .with_title_background_color(Some(Color::from_rgb(8, 9, 12)))
            .with_window_icon(icon(1, 32))
            .with_taskbar_icon(icon(1, 256))
            .with_visible(false);
        let window = Rc::new(events.create_window(attributes).expect("open a window"));
        let screen = softbuffer::Context::new(window.clone()).expect("reach the screen");
        let surface = softbuffer::Surface::new(&screen, window.clone()).expect("draw on the window");
        let input = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, &window, Some(window.scale_factor() as f32), Some(Theme::Dark), Some(8192));
        self.window = Some(Shown { window, surface, input });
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

    fn user_event(&mut self, _: &ActiveEventLoop, Wake(at): Wake) {
        self.wake_at(Some(at));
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
            WindowEvent::CloseRequested => {
                self.app.close();
                return self.wake_at(Some(Instant::now()));
            }
            _ => {}
        }
        let resized = matches!(event, WindowEvent::Resized(_));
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
        self.show_outcome();
        events.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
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
        let _ = std::fs::create_dir_all(&logs);
        let _ = std::fs::write(logs.join("crash.txt"), &text);
        if std::thread::current().name() == Some("main") {
            let about = format!("PM Installer ran into an error and has to close. Installs that have started carry on.\n\n{text}\n\nThis is also saved in {}", logs.join("crash.txt").display());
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
    let events = EventLoop::<Wake>::with_user_event().build().expect("start");
    let ctx = Context::default();
    let proxy: EventLoopProxy<Wake> = events.create_proxy();
    ctx.set_request_repaint_callback(move |info| {
        if let Some(at) = Instant::now().checked_add(info.delay) {
            let _ = proxy.send_event(Wake(at));
        }
    });
    if let Ok(exe) = std::env::current_exe() {
        update::tidy(&exe);
    }
    let work = folders.work.clone();
    let app = ui::App::new(&ctx, folders);
    let mut host = Host { ctx, app, painter: Painter::default(), window: None, next: None, last: Instant::now() - FRAME, seen: false, icon: 1, mouse: PhysicalPosition::default() };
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
