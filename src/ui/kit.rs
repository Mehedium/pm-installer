//! The theme and every control. Screens take all colours, sizes and fonts from here.

use crate::{raster::BACKDROP, specs::Glyph};
use egui::{
    Align2, Color32, Context, CornerRadius, CursorIcon, FontFamily, FontId, Galley, Id, Mesh, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, Vec2,
    WidgetInfo,
    epaint::{
        Vertex, WHITE_UV,
        text::{LayoutJob, TextFormat},
    },
    pos2, vec2,
};
use std::{sync::Arc, time::Duration};

// Taken from the artwork.
pub const TEXT: Color32 = Color32::from_rgb(232, 246, 252);
pub const DIM: Color32 = Color32::from_rgb(140, 162, 178);
pub const FAINT: Color32 = Color32::from_rgb(104, 122, 136);
pub const ACCENT: Color32 = Color32::from_rgb(71, 198, 255);
pub const ON_ACCENT: Color32 = Color32::from_rgb(8, 9, 12);
pub const DANGER: Color32 = Color32::from_rgb(255, 134, 124);
/// Between good and bad.
pub const CAUTION: Color32 = Color32::from_rgb(255, 203, 112);
/// Dialogs and toasts, the only things that float above the page.
const SURFACE: Color32 = Color32::from_rgb(22, 27, 38);
/// What tiles and fields are made of, see-through.
const GROUND: Color32 = Color32::from_rgb(12, 16, 25);

pub const PILL_H: f32 = 40.0;
/// Buttons inside a row.
pub const SMALL_H: f32 = 32.0;
pub const CHIP_H: f32 = 32.0;
pub const FIELD_H: f32 = 40.0;
pub const TABS_H: f32 = 44.0;
/// App icons, everywhere.
pub const ICON: f32 = 32.0;
/// Space between buttons that sit together.
pub const GAP: f32 = 10.0;
const HOVER: f32 = 0.1;

/// Controls are white at low opacity, so they pick up whatever is behind them.
pub fn glass(a: f32) -> Color32 {
    Color32::from_white_alpha((a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

pub fn title() -> FontId {
    semi(24.0)
}
pub fn semi(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("semi".into()))
}
pub fn body(px: f32) -> FontId {
    FontId::proportional(px)
}
pub fn mono(px: f32) -> FontId {
    FontId::monospace(px)
}

pub fn install(ctx: &Context) {
    use egui::{FontData, FontDefinitions};
    let mut fonts = FontDefinitions::empty();
    let mut add = |name: &str, data: FontData| _ = fonts.font_data.insert(name.into(), Arc::new(data));
    add("inter", FontData::from_static(include_bytes!("../../assets/fonts/Inter-Regular.ttf")));
    add("inter-semi", FontData::from_static(include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")));
    // Every Windows has these: Consolas for scripts, Segoe UI for letters Inter lacks.
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut extra = Vec::new();
    for (name, file) in [("mono", "consola.ttf"), ("segoe", "segoeui.ttf")] {
        if let Ok(data) = std::fs::read(format!("{system}\\Fonts\\{file}")) {
            // Consolas sits higher in its line than Inter does.
            let y_offset_factor = if name == "mono" { 0.12 } else { 0.0 };
            add(name, FontData::from_owned(data).tweak(egui::FontTweak { y_offset_factor, ..Default::default() }));
            extra.push(name);
        }
    }
    let list = |first: &[&str]| first.iter().filter(|n| n.starts_with("inter") || extra.contains(n)).map(|n| (*n).to_owned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, list(&["inter", "segoe"]));
    fonts.families.insert(FontFamily::Name("semi".into()), list(&["inter-semi", "segoe"]));
    fonts.families.insert(FontFamily::Monospace, list(&["mono", "inter", "segoe"]));
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    // The window decides how large everything is, from its own size.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.tessellation_options_mut(|o| o.prerasterized_discs = false);
    ctx.global_style_mut(|s| {
        let v = &mut s.visuals;
        v.override_text_color = None;
        v.selection.bg_fill = ACCENT.gamma_multiply(0.32);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.text_cursor.stroke = Stroke::new(1.5, ACCENT);
        v.extreme_bg_color = Color32::TRANSPARENT;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
            w.fg_stroke.color = TEXT;
        }
        // Scroll bars.
        v.widgets.inactive.bg_fill = glass(0.4);
        v.widgets.hovered.bg_fill = glass(0.55);
        v.widgets.active.bg_fill = glass(0.7);
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.spacing.scroll.fade.strength = 0.0;
        // Always in sight when there's more than fits, and wider under the mouse.
        s.spacing.scroll.floating_width = 4.0;
        s.spacing.scroll.dormant_handle_opacity = 1.0;
        s.spacing.scroll.active_handle_opacity = 1.0;
        s.spacing.scroll.handle_min_length = 40.0;
        s.spacing.scroll.foreground_color = false;
        s.spacing.item_spacing = Vec2::ZERO;
        s.interaction.selectable_labels = false;
    });
}

// ───────────────────────────────────────────────────────────── text

pub fn galley(p: &Painter, text: &str, font: FontId, colour: Color32) -> Arc<Galley> {
    p.layout_no_wrap(text.to_owned(), font, colour)
}

/// One line, cut with "…" when it's wider than `width`. Returns where it landed.
pub fn line(ui: &Ui, at: Pos2, anchor: Align2, text: &str, font: FontId, colour: Color32, width: f32) -> Rect {
    lines(ui, at, anchor, text, font, colour, width, 1)
}

/// The same over as many as `rows` lines.
#[allow(clippy::too_many_arguments)]
pub fn lines(ui: &Ui, at: Pos2, anchor: Align2, text: &str, font: FontId, colour: Color32, width: f32, rows: usize) -> Rect {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat { font_id: font, color: colour, ..Default::default() });
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    let g = ui.painter().layout_job(job);
    let rect = anchor.anchor_size(at, g.size());
    ui.painter().galley(rect.min, g, colour);
    rect
}

pub fn label(ui: &Ui, at: Pos2, text: &str) {
    line(ui, at, Align2::LEFT_TOP, text, body(13.0), DIM, 480.0);
}

// ───────────────────────────────────────────────────────────── behaviour

/// Makes `rect` clickable. Returns the response and how far its hover has faded in.
pub fn touch(ui: &Ui, id: Id, rect: Rect, name: &str, enabled: bool) -> (Response, f32) {
    let r = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let r = if enabled { r.on_hover_cursor(CursorIcon::PointingHand) } else { r };
    let h = ui.ctx().animate_value_with_time(id.with("h"), if enabled && r.hovered() { 1.0 } else { 0.0 }, HOVER);
    (r, h)
}

fn focus_ring(ui: &Ui, r: &Response, rect: Rect, radius: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(1.5, ACCENT.gamma_multiply(0.7)), StrokeKind::Outside);
    }
}

/// Rows drift up into place, one after another, when a screen opens.
pub fn arrive(ui: &mut Ui, opened: f64, order: usize) -> f32 {
    let age = (ui.input(|i| i.time) - opened) as f32 - order.min(14) as f32 * 0.03;
    let t = (age / 0.28).clamp(0.0, 1.0);
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    let ease = 1.0 - (1.0 - t).powi(4);
    ui.set_opacity(ease);
    (1.0 - ease) * 10.0
}

// ───────────────────────────────────────────────────────────── glass

/// Points around a rounded rectangle, each with the direction it faces. The same number for
/// every size, so two outlines can be joined point by point.
fn outline(rect: Rect, radius: f32) -> impl Iterator<Item = (Pos2, Vec2)> {
    const STEPS: usize = 9;
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let inner = rect.shrink(r);
    [(inner.right_bottom(), 0.0), (inner.left_bottom(), 0.25), (inner.left_top(), 0.5), (inner.right_top(), 0.75)].into_iter().flat_map(move |(corner, turn)| {
        (0..STEPS).map(move |i| {
            let way = Vec2::angled((turn + 0.25 * i as f32 / (STEPS - 1) as f32) * std::f32::consts::TAU);
            (corner + way * r, way)
        })
    })
}

/// A filled shape made of outlines inside each other. `paint` gives each point its texture
/// position and colour, from how far inside the edge it is.
fn rings(texture: egui::TextureId, rect: Rect, radius: f32, insets: &[f32], paint: impl Fn(Pos2, Vec2, f32) -> (Pos2, Color32)) -> Shape {
    let mut mesh = Mesh::with_texture(texture);
    let mut count = 0;
    for &inset in insets {
        count = 0;
        for (pos, way) in outline(rect.shrink(inset), radius - inset) {
            let (uv, color) = paint(pos, way, inset);
            mesh.vertices.push(Vertex { pos, uv, color });
            count += 1;
        }
    }
    for ring in 0..insets.len() as u32 - 1 {
        for i in 0..count {
            let (a, b) = (ring * count + i, ring * count + (i + 1) % count);
            mesh.indices.extend([a, b, a + count, b, b + count, a + count]);
        }
    }
    let last = (insets.len() as u32 - 1) * count;
    let (uv, color) = paint(rect.center(), Vec2::ZERO, *insets.last().unwrap());
    let middle = mesh.vertices.len() as u32;
    mesh.vertices.push(Vertex { pos: rect.center(), uv, color });
    for i in 0..count {
        mesh.indices.extend([middle, last + i, last + (i + 1) % count]);
    }
    Shape::mesh(mesh)
}

fn over(top: Color32, below: Color32) -> Color32 {
    below.blend(top)
}

/// Liquid glass: the blurred artwork bent at the rim, a tint, and light caught by the edge.
/// `lit` goes from 0, resting, to 1, hovered.
pub fn liquid(p: &Painter, rect: Rect, radius: f32, tint: Color32, lit: f32, rim: f32) {
    let screen = p.ctx().viewport_rect();
    let half = p.pixels_per_point().recip() / 2.0;
    let deep = (rect.height() / 2.0 - 1.0).min(12.0);
    p.add(rings(BACKDROP, rect, radius, &[-half, half, deep * 0.4, deep], |pos, way, inset| {
        let bend = (1.0 - inset.max(0.0) / deep).powi(2) * 16.0;
        let from = pos - way * bend;
        let uv = pos2((from.x - screen.left()) / screen.width(), (from.y - screen.top()) / screen.height());
        (uv, if inset < 0.0 { Color32::TRANSPARENT } else { Color32::WHITE })
    }));
    let body = |y: f32| {
        // Brighter towards the top, and a little again at the bottom.
        let down = ((y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        let sheen = 0.05 + 0.07 * (1.0 - down).powi(2) + 0.03 * down.powi(3) + 0.06 * lit;
        over(glass(sheen), tint)
    };
    let edge = |way: Vec2| {
        let facing = way.dot(vec2(-0.35, -0.94));
        glass((0.13 + 0.34 * facing.max(0.0).powf(1.5) + 0.14 * (-facing).max(0.0).powi(2)) * rim)
    };
    p.add(rings(Default::default(), rect, radius, &[-half, half, 1.0 + half, 2.0 + half], |pos, way, inset| {
        let colour = match inset {
            i if i < 0.0 => Color32::TRANSPARENT,
            i if i < 1.5 => over(edge(way), body(pos.y)),
            _ => body(pos.y),
        };
        (WHITE_UV, colour)
    }));
}

// ───────────────────────────────────────────────────────────── buttons

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// The affirmative one. Always the last in its row.
    Primary,
    Glass,
    Danger,
}

/// One button of a row: its text, how it looks, and whether it can be pressed.
pub type Button<'a> = (&'a str, Look, bool);

pub fn button(ui: &Ui, rect: Rect, (text, look, enabled): Button) -> Response {
    let (r, h) = touch(ui, ui.scope_id().with(("button", text)), rect, text, enabled);
    let (tint, ink) = match look {
        _ if !enabled => (GROUND.gamma_multiply(0.5), FAINT),
        Look::Primary => (Color32::from_rgb(22, 138, 214).gamma_multiply(0.70 + 0.14 * h), Color32::WHITE),
        Look::Glass => (GROUND.gamma_multiply(0.42), TEXT),
        Look::Danger => (Color32::from_rgb(172, 44, 48).gamma_multiply(0.52 + 0.12 * h), Color32::from_rgb(255, 214, 209)),
    };
    let shape = rect.shrink(if r.is_pointer_button_down_on() { 1.0 } else { 0.0 });
    liquid(ui.painter(), shape, shape.height() / 2.0, tint, h, if enabled { 1.0 } else { 0.45 });
    let font = if rect.height() < PILL_H { semi(13.0) } else { semi(14.0) };
    line(ui, rect.center(), Align2::CENTER_CENTER, text, font, ink, rect.width() - 16.0);
    focus_ring(ui, &r, rect, rect.height() / 2.0);
    r
}

/// The way back from a page: a round button with an arrow. `left` is the middle of its left edge.
pub fn back(ui: &Ui, left: Pos2) -> Response {
    let rect = Rect::from_min_size(left - vec2(0.0, PILL_H / 2.0), Vec2::splat(PILL_H));
    let (r, h) = touch(ui, ui.scope_id().with("back"), rect, "Back", true);
    let shape = rect.shrink(if r.is_pointer_button_down_on() { 1.0 } else { 0.0 });
    liquid(ui.painter(), shape, shape.height() / 2.0, GROUND.gamma_multiply(0.42), h, 1.0);
    let (c, stroke) = (rect.center(), Stroke::new(2.0, TEXT));
    ui.painter().line_segment([c - vec2(6.0, 0.0), c + vec2(6.5, 0.0)], stroke);
    ui.painter().add(Shape::line(vec![c + vec2(-1.0, -5.5), c - vec2(6.5, 0.0), c + vec2(-1.0, 5.5)], stroke));
    focus_ring(ui, &r, rect, PILL_H / 2.0);
    r
}

/// The one width shared by every button in a row: what the longest text needs.
fn shared_width(ui: &Ui, all: &[Button], least: f32) -> f32 {
    all.iter().map(|b| galley(ui.painter(), b.0, semi(14.0), TEXT).size().x + 40.0).fold(least, f32::max).ceil()
}

/// A page's buttons, all the same size, spread from the left edge to the right edge with equal
/// gaps. The affirmative one comes last. A lone button goes right if it's affirmative, else left.
pub fn spread(ui: &Ui, left: f32, right: f32, y: f32, all: &[Button]) -> Vec<bool> {
    let n = all.len() as f32;
    let width = shared_width(ui, all, 160.0).min((right - left - GAP * (n - 1.0)) / n);
    let step = if all.len() > 1 { (right - left - width) / (n - 1.0) } else { 0.0 };
    let from = if all.len() == 1 && all[0].1 == Look::Primary { right - width } else { left };
    all.iter().enumerate().map(|(i, b)| button(ui, Rect::from_min_size(pos2(from + step * i as f32, y), vec2(width, PILL_H)), *b).clicked()).collect()
}

/// Buttons side by side that share the whole width of `rect` equally.
pub fn share(ui: &Ui, rect: Rect, all: &[Button]) -> Vec<bool> {
    let width = (rect.width() - GAP * (all.len() as f32 - 1.0)) / all.len() as f32;
    all.iter().enumerate().map(|(i, b)| button(ui, Rect::from_min_size(rect.min + vec2((width + GAP) * i as f32, 0.0), vec2(width, rect.height())), *b).clicked()).collect()
}

/// The main menu: one glass bar in the middle, equal tabs, and a pill that slides between them.
/// They're around `x`, or as close to it as `room` allows.
pub fn tabs(ui: &Ui, x: f32, room: Rect, names: &[&str], picked: usize) -> Option<usize> {
    let width = names.iter().map(|n| galley(ui.painter(), n, semi(14.0), TEXT).size().x + 44.0).fold(0.0, f32::max).ceil();
    let half = (width * names.len() as f32 + 8.0).min(room.width()) / 2.0;
    let bar = Rect::from_center_size(pos2(x.min(room.right() - half).max(room.left() + half), room.center().y), vec2(half * 2.0, TABS_H));
    liquid(ui.painter(), bar, TABS_H / 2.0, GROUND.gamma_multiply(0.5), 0.0, 0.8);
    slots(ui, bar.shrink(4.0), Id::unique("tabs"), names, picked, 14.0)
}

/// Equal slots with a pill sliding between them, or without it if none of them is picked. Returns
/// the one just clicked.
fn slots(ui: &Ui, inner: Rect, id: Id, names: &[&str], picked: usize, size: f32) -> Option<usize> {
    let width = inner.width() / names.len() as f32;
    let slot = |i: f32| Rect::from_min_size(inner.min + vec2(width * i, 0.0), vec2(width, inner.height()));
    let at = if picked < names.len() { ui.ctx().animate_value_with_time(id.with("at"), picked as f32, 0.16) } else { f32::INFINITY };
    if at.is_finite() {
        liquid(ui.painter(), slot(at), inner.height() / 2.0, glass(0.09), 0.0, 0.9);
    }
    let mut clicked = None;
    for (i, name) in names.iter().enumerate() {
        let rect = slot(i as f32);
        let (r, h) = touch(ui, id.with(i), rect, name, true);
        let near = (1.0 - (at - i as f32).abs()).clamp(0.0, 1.0);
        line(ui, rect.center(), Align2::CENTER_CENTER, name, semi(size), mix(DIM, TEXT, near.max(h * 0.6)), width - 12.0);
        focus_ring(ui, &r, rect, rect.height() / 2.0);
        if r.clicked() && i != picked {
            clicked = Some(i);
        }
    }
    clicked
}

/// Two or more choices that fill `rect`. Returns the one just clicked.
pub fn choice(ui: &Ui, rect: Rect, name: &str, options: &[&str], picked: usize) -> Option<usize> {
    ui.painter().rect_filled(rect, rect.height() / 2.0, over(glass(0.07), GROUND.gamma_multiply(0.72)));
    slots(ui, rect.shrink(3.0), ui.scope_id().with(("choice", name)), options, picked, 13.0)
}

/// Where each chip goes, in centred lines no wider than the space given. The last place is for
/// a field that follows them, `extra` wide.
pub fn wrap(ui: &Ui, left: f32, right: f32, y: f32, names: &[String], extra: f32, centred: bool) -> Vec<Pos2> {
    let widths = names.iter().map(|n| chip_width(ui, n)).chain((extra > 0.0).then_some(extra));
    let mut lines: Vec<Vec<f32>> = vec![vec![]];
    let long = |line: &[f32]| line.iter().sum::<f32>() + 8.0 * line.len().saturating_sub(1) as f32;
    for w in widths {
        if !lines.last().unwrap().is_empty() && long(lines.last().unwrap()) + 8.0 + w > right - left {
            lines.push(vec![]);
        }
        lines.last_mut().unwrap().push(w);
    }
    let mut places = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let mut x = if centred { ((left + right - long(line)) / 2.0).round() } else { left };
        for w in line {
            places.push(pos2(x, y + i as f32 * (CHIP_H + 8.0)));
            x += w + 8.0;
        }
    }
    places
}

/// How wide a chip with this text is.
pub fn chip_width(ui: &Ui, text: &str) -> f32 {
    galley(ui.painter(), text, semi(13.0), TEXT).size().x + 28.0
}

pub fn chip(ui: &Ui, at: Pos2, text: &str, on: bool) -> Response {
    chip_of(ui, at, chip_width(ui, text), text, on)
}

/// A chip whose text changes but whose size doesn't.
pub fn chip_of(ui: &Ui, at: Pos2, width: f32, text: &str, on: bool) -> Response {
    let g = galley(ui.painter(), text, semi(13.0), TEXT);
    let rect = Rect::from_min_size(at, vec2(width, CHIP_H));
    let id = ui.scope_id().with(("chip", text));
    let (r, h) = touch(ui, id, rect, text, true);
    let sel = ui.ctx().animate_value_with_time(id.with("on"), if on { 1.0 } else { 0.0 }, HOVER);
    liquid(ui.painter(), rect, CHIP_H / 2.0, mix(GROUND.gamma_multiply(0.5), glass(0.14), sel), h, 0.5 + 0.5 * sel);
    let ink = mix(DIM, TEXT, sel.max(h * 0.6));
    ui.painter().galley(rect.center() - g.size() / 2.0, galley(ui.painter(), text, semi(13.0), ink), ink);
    focus_ring(ui, &r, rect, CHIP_H / 2.0);
    r
}

/// One part of something that's copied part by part: whether it was already, and whether it's next.
pub fn piece(ui: &Ui, id: Id, rect: Rect, text: &str, copied: bool, next: bool) -> Response {
    let (r, h) = touch(ui, id, rect, text, true);
    let t = ui.ctx().animate_value_with_time(id.with("copied"), if copied { 1.0 } else { 0.0 }, HOVER);
    liquid(ui.painter(), rect, CHIP_H / 2.0, mix(GROUND.gamma_multiply(0.5), Color32::from_rgb(22, 138, 214).gamma_multiply(0.55), t), h, 0.6);
    if next {
        ui.painter().rect_stroke(rect, CHIP_H / 2.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
    line(ui, rect.center(), Align2::CENTER_CENTER, text, mono(13.0), TEXT, rect.width() - 8.0);
    focus_ring(ui, &r, rect, CHIP_H / 2.0);
    r
}

/// Small text that acts as a button inside a row. `show` fades it in.
pub fn link(ui: &Ui, right: Pos2, id: Id, text: &str, show: f32) -> (Response, f32) {
    let g = galley(ui.painter(), text, semi(13.0), DIM);
    let rect = Rect::from_min_size(pos2(right.x - g.size().x - 16.0, right.y - 16.0), vec2(g.size().x + 16.0, 32.0));
    let (r, h) = touch(ui, id, rect, text, true);
    let show = if r.has_focus() { 1.0 } else { show };
    if show > 0.0 {
        ui.painter().rect_filled(rect, 16.0, glass(0.10 * h * show));
        let ink = mix(DIM, ACCENT, h).gamma_multiply(show);
        ui.painter().galley(rect.center() - g.size() / 2.0, galley(ui.painter(), text, semi(13.0), ink), ink);
        focus_ring(ui, &r, rect, 16.0);
    }
    (r, rect.left())
}

// ───────────────────────────────────────────────────────────── other controls

/// An app's own icon, or its first letter when it has none.
pub fn icon(ui: &Ui, centre: Pos2, picture: Option<&Option<TextureHandle>>, name: &str) {
    let rect = Rect::from_center_size(centre, Vec2::splat(ICON));
    match picture {
        // Not read yet.
        None => _ = ui.painter().rect_filled(rect, 8.0, glass(0.06)),
        Some(Some(t)) => _ = ui.painter().image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE),
        Some(None) => {
            ui.painter().rect_filled(rect, 8.0, glass(0.10));
            let letter: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
            line(ui, centre, Align2::CENTER_CENTER, &letter, semi(15.0), DIM, ICON);
        }
    }
}

/// What a part of the PC looks like, drawn in lines, the size of an app icon.
pub fn part_icon(ui: &Ui, centre: Pos2, part: Glyph) {
    let p = ui.painter();
    let guest = part == Glyph::Stick;
    p.rect_filled(Rect::from_center_size(centre, Vec2::splat(ICON)), 8.0, if guest { ACCENT } else { glass(0.10) });
    let pen = Stroke::new(1.5, if guest { ON_ACCENT } else { mix(DIM, TEXT, 0.45) });
    let frame = |w: f32, h: f32, dy: f32, r: f32| _ = p.rect_stroke(Rect::from_center_size(centre + vec2(0.0, dy), vec2(w, h)), r, pen, StrokeKind::Middle);
    let path = |points: &[(f32, f32)]| _ = p.add(Shape::line(points.iter().map(|(x, y)| centre + vec2(*x, *y)).collect(), pen));
    let dot = |x: f32, y: f32| _ = p.circle_filled(centre + vec2(x, y), 1.3, pen.color);
    match part {
        Glyph::Processor => {
            frame(12.0, 12.0, 0.0, 2.0);
            frame(5.0, 5.0, 0.0, 0.5);
            for i in [-3.0, 0.0, 3.0] {
                for (a, b) in [((i, -6.0), (i, -9.0)), ((i, 6.0), (i, 9.0)), ((-6.0, i), (-9.0, i)), ((6.0, i), (9.0, i))] {
                    path(&[a, b]);
                }
            }
        }
        Glyph::Memory => {
            frame(20.0, 9.0, -1.5, 1.5);
            for x in [-5.5, 0.0, 5.5] {
                path(&[(x, -4.0), (x, 1.0)]);
            }
            for x in [-7.5, -2.5, 2.5, 7.5] {
                path(&[(x, 3.0), (x, 6.5)]);
            }
        }
        // A platter with the arm that reads it.
        Glyph::HardDisk => {
            frame(15.0, 19.0, 0.0, 2.5);
            p.circle_stroke(centre + vec2(0.0, -2.2), 4.7, pen);
            dot(0.0, -2.2);
            path(&[(4.2, 6.2), (1.8, 1.0)]);
        }
        // A board with its chips, and the contacts at its end.
        Glyph::Ssd => {
            frame(20.0, 11.0, 0.0, 1.5);
            for x in [-5.6, 0.4] {
                p.rect_filled(Rect::from_center_size(centre + vec2(x, 0.0), vec2(4.2, 5.6)), 0.8, pen.color);
            }
            for y in [-2.4, 0.0, 2.4] {
                path(&[(5.2, y), (7.6, y)]);
            }
        }
        Glyph::Storage => {
            frame(18.0, 14.0, 0.0, 2.5);
            path(&[(-9.0, 2.0), (9.0, 2.0)]);
            dot(5.0, 4.6);
        }
        Glyph::Wifi => {
            for r in [4.5, 9.0, 13.5] {
                path(&(0..=10).map(|i| (-0.75 + i as f32 * 0.15f32).sin_cos()).map(|(x, y)| (x * r, 7.0 - y * r)).collect::<Vec<_>>());
            }
            dot(0.0, 6.5);
        }
        Glyph::Bluetooth => path(&[(-4.5, -4.5), (4.5, 4.5), (0.0, 8.5), (0.0, -8.5), (4.5, -4.5), (-4.5, 4.5)]),
        // Two arrows around a circle.
        Glyph::Update => {
            for turn in [0.0, std::f32::consts::PI] {
                let round = |a: f32, r: f32| ((turn + a).cos() * r, (turn + a).sin() * r);
                path(&(0..=12).map(|i| round(0.35 + i as f32 * 0.2, 7.5)).collect::<Vec<_>>());
                path(&[round(2.95, 4.4), round(2.85, 7.6), round(2.45, 10.6)]);
            }
        }
        Glyph::Power => {
            path(&(0..=16).map(|i| (-0.95 + i as f32 * 0.31f32).sin_cos()).map(|(y, x)| (x * 7.5, y * 7.5 + 0.8)).collect::<Vec<_>>());
            path(&[(0.0, -8.5), (0.0, -0.5)]);
        }
        Glyph::Keyboard => {
            frame(20.0, 12.0, 0.0, 2.0);
            for (y, all) in [(-2.4, [-6.0, -2.0, 2.0, 6.0]), (0.6, [-6.0, -2.0, 2.0, 6.0])] {
                all.into_iter().for_each(|x| dot(x, y));
            }
            path(&[(-4.0, 3.6), (4.0, 3.6)]);
        }
        Glyph::Touchpad => {
            frame(18.0, 14.0, 0.0, 2.0);
            path(&[(-9.0, 3.0), (9.0, 3.0)]);
            path(&[(0.0, 3.0), (0.0, 7.0)]);
        }
        Glyph::Mouse => {
            frame(11.0, 18.0, 0.0, 5.5);
            path(&[(0.0, -5.5), (0.0, -2.0)]);
        }
        Glyph::Speaker => {
            path(&[(-8.5, -3.0), (-5.0, -3.0), (0.0, -7.0), (0.0, 7.0), (-5.0, 3.0), (-8.5, 3.0), (-8.5, -3.0)]);
            for r in [4.0, 8.0] {
                path(&(0..=8).map(|i| (-0.8 + i as f32 * 0.2f32).sin_cos()).map(|(y, x)| (x * r + 0.8, y * r)).collect::<Vec<_>>());
            }
        }
        Glyph::Microphone => {
            frame(6.5, 11.0, -3.5, 3.2);
            path(&(0..=10).map(|i| (i as f32 * 0.314f32).sin_cos()).map(|(y, x)| (x * 6.0, y * 6.0 - 1.5)).collect::<Vec<_>>());
            path(&[(0.0, 4.5), (0.0, 8.5)]);
            path(&[(-3.5, 8.5), (3.5, 8.5)]);
        }
        Glyph::Camera => {
            path(&[(-9.5, 7.0), (-9.5, -4.5), (-5.0, -4.5), (-3.0, -7.5), (3.0, -7.5), (5.0, -4.5), (9.5, -4.5), (9.5, 7.0), (-9.5, 7.0)]);
            p.circle_stroke(centre + vec2(0.0, 0.8), 3.6, pen);
        }
        Glyph::Usb => {
            path(&[(0.0, 8.0), (0.0, -8.5)]);
            path(&[(-2.4, -5.6), (0.0, -8.8), (2.4, -5.6)]);
            path(&[(0.0, 5.0), (-5.5, 1.5), (-5.5, -1.5)]);
            path(&[(0.0, 2.0), (5.5, -1.5), (5.5, -4.0)]);
            p.circle_filled(centre + vec2(-5.5, -2.5), 1.9, pen.color);
            p.rect_filled(Rect::from_center_size(centre + vec2(5.5, -5.0), Vec2::splat(3.4)), 0.0, pen.color);
            p.circle_filled(centre + vec2(0.0, 8.0), 2.3, pen.color);
        }
        Glyph::Hdmi => {
            path(&[(-9.5, -5.0), (9.5, -5.0), (9.5, 1.0), (6.0, 5.0), (-6.0, 5.0), (-9.5, 1.0), (-9.5, -5.0)]);
            path(&[(-5.5, -1.2), (5.5, -1.2)]);
        }
        Glyph::Headphones => {
            path(&(0..=10).map(|i| (std::f32::consts::PI + i as f32 * 0.314f32).sin_cos()).map(|(y, x)| (x * 7.5, y * 7.5 + 0.5)).collect::<Vec<_>>());
            for x in [-7.0, 7.0] {
                p.rect_filled(Rect::from_center_size(centre + vec2(x, 4.0), vec2(4.0, 7.5)), 1.5, pen.color);
            }
        }
        Glyph::MemoryCard => {
            path(&[(-6.5, 8.5), (-6.5, -8.5), (2.5, -8.5), (6.5, -4.5), (6.5, 8.5), (-6.5, 8.5)]);
            for x in [-3.6, -0.6, 2.4] {
                path(&[(x, -6.0), (x, -2.5)]);
            }
        }
        Glyph::Stick => {
            frame(11.0, 11.0, 3.5, 2.5);
            path(&[(-3.5, -2.0), (-3.5, -9.0), (3.5, -9.0), (3.5, -2.0)]);
            dot(-1.4, -5.8);
            dot(1.4, -5.8);
        }
        Glyph::Graphics => {
            frame(17.0, 10.0, -1.0, 1.5);
            p.circle_stroke(centre + vec2(1.5, -1.0), 2.7, pen);
            path(&[(-10.5, -8.0), (-8.5, -8.0), (-8.5, 7.5)]);
            path(&[(-5.0, 4.0), (-5.0, 6.5), (2.0, 6.5), (2.0, 4.0)]);
        }
        Glyph::Screen => {
            frame(18.0, 12.0, -2.0, 2.0);
            path(&[(0.0, 4.0), (0.0, 7.5)]);
            path(&[(-4.5, 7.5), (4.5, 7.5)]);
        }
        Glyph::Windows => {
            for (x, y) in [(-4.0, -4.0), (4.0, -4.0), (-4.0, 4.0), (4.0, 4.0)] {
                p.rect_filled(Rect::from_center_size(centre + vec2(x, y), Vec2::splat(6.8)), 0.8, pen.color);
            }
        }
        Glyph::Pc => {
            frame(12.0, 18.0, 0.0, 2.0);
            path(&[(-3.0, -5.5), (3.0, -5.5)]);
            path(&[(-3.0, -2.5), (3.0, -2.5)]);
            dot(0.0, 5.0);
        }
        Glyph::Battery => {
            p.rect_stroke(Rect::from_center_size(centre - vec2(1.0, 0.0), vec2(17.0, 10.0)), 2.0, pen, StrokeKind::Middle);
            path(&[(9.8, -2.2), (9.8, 2.2)]);
            p.rect_filled(Rect::from_min_size(centre + vec2(-7.0, -2.5), vec2(7.0, 5.0)), 0.8, pen.color);
        }
        Glyph::Network => {
            frame(7.0, 6.0, -5.5, 1.0);
            path(&[(0.0, -2.5), (0.0, 0.5)]);
            path(&[(-6.0, 3.5), (-6.0, 0.5), (6.0, 0.5), (6.0, 3.5)]);
            for x in [-6.0, 6.0] {
                p.rect_stroke(Rect::from_center_size(centre + vec2(x, 5.8), vec2(6.0, 4.6)), 1.0, pen, StrokeKind::Middle);
            }
        }
        Glyph::Shield => path(&[(0.0, -8.5), (7.0, -6.0), (7.0, 0.5), (4.5, 5.0), (0.0, 8.5), (-4.5, 5.0), (-7.0, 0.5), (-7.0, -6.0), (0.0, -8.5)]),
        Glyph::Bookmark => path(&[(-5.0, -8.0), (5.0, -8.0), (5.0, 8.0), (0.0, 3.5), (-5.0, 8.0), (-5.0, -8.0)]),
        Glyph::Card => {
            frame(19.0, 13.0, 0.0, 2.0);
            p.circle_stroke(centre + vec2(-4.5, -1.5), 1.9, pen);
            path(&[(-7.0, 3.5), (-2.0, 3.5)]);
            path(&[(1.5, -2.0), (6.5, -2.0)]);
            path(&[(1.5, 2.0), (6.5, 2.0)]);
        }
        Glyph::Page => {
            path(&[(-6.0, -8.0), (2.0, -8.0), (6.0, -4.0), (6.0, 8.0), (-6.0, 8.0), (-6.0, -8.0)]);
            for y in [-2.0, 1.0, 4.0] {
                path(&[(-3.0, y), (3.0, y)]);
            }
        }
        Glyph::Table => {
            frame(18.0, 14.0, 0.0, 2.0);
            path(&[(-9.0, -2.5), (9.0, -2.5)]);
            path(&[(-9.0, 2.3), (9.0, 2.3)]);
            path(&[(-2.5, -7.0), (-2.5, 7.0)]);
        }
        Glyph::Sliders => {
            for (y, x) in [(-5.5, 3.0), (0.0, -3.5), (5.5, 1.0)] {
                path(&[(-8.5, y), (8.5, y)]);
                p.circle_filled(centre + vec2(x, y), 2.4, pen.color);
            }
        }
        Glyph::Folder => path(&[(-9.0, 7.0), (-9.0, -6.5), (-3.0, -6.5), (-1.0, -4.0), (9.0, -4.0), (9.0, 7.0), (-9.0, 7.0)]),
        Glyph::Prompt => {
            frame(20.0, 15.0, 0.0, 2.0);
            path(&[(-6.0, -3.0), (-3.0, 0.0), (-6.0, 3.0)]);
            path(&[(-0.5, 3.5), (5.0, 3.5)]);
        }
        Glyph::Globe => {
            p.circle_stroke(centre, 8.5, pen);
            p.add(egui::epaint::EllipseShape::stroke(centre, vec2(3.8, 8.5), pen));
            path(&[(-8.5, 0.0), (8.5, 0.0)]);
        }
        Glyph::Clock => {
            p.circle_stroke(centre, 8.5, pen);
            path(&[(0.0, -5.0), (0.0, 0.0), (3.5, 2.5)]);
        }
        Glyph::Picture => {
            frame(19.0, 14.0, 0.0, 2.0);
            path(&[(-9.0, 4.0), (-4.0, -1.0), (0.5, 3.5), (3.5, 0.5), (9.0, 5.0)]);
            dot(4.5, -3.5);
        }
        Glyph::Pin => {
            path(&[(-4.0, -8.0), (4.0, -8.0)]);
            path(&[(-2.5, -8.0), (-3.0, -1.5), (-6.0, 2.0), (6.0, 2.0), (3.0, -1.5), (2.5, -8.0)]);
            path(&[(0.0, 2.0), (0.0, 8.5)]);
        }
    }
}

/// Where a newer version of an app comes from: a globe for one with a download link, a drive for one
/// that was only added here. Returns where the text after it starts.
pub fn origin(ui: &Ui, left: Pos2, linked: bool, colour: Color32) -> f32 {
    let p = ui.painter();
    let pen = Stroke::new(1.2, colour);
    let c = left + vec2(7.0, 0.0);
    if linked {
        p.circle_stroke(c, 6.0, pen);
        p.add(egui::epaint::EllipseShape::stroke(c, vec2(2.7, 6.0), pen));
        p.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], pen);
    } else {
        p.rect_stroke(Rect::from_center_size(c, vec2(13.0, 9.0)), 2.0, pen, StrokeKind::Middle);
        p.line_segment([c + vec2(-6.0, 1.0), c + vec2(6.0, 1.0)], pen);
        p.circle_filled(c + vec2(3.8, 2.8), 0.9, colour);
    }
    left.x + 20.0
}

/// The surface behind one item of a list or one part of a page.
pub fn tile(ui: &Ui, rect: Rect, light: f32) {
    ui.painter().rect_filled(rect, 12.0, over(glass(0.04 + 0.05 * light), GROUND.gamma_multiply(0.72)));
}

/// Text on as many lines as it needs. Returns its height.
pub fn words(ui: &Ui, at: Pos2, text: &str, font: FontId, colour: Color32, width: f32) -> f32 {
    let g = ui.painter().layout(text.to_owned(), font, colour, width);
    let tall = g.size().y;
    ui.painter().galley(at, g, colour);
    tall
}

pub fn height(ui: &Ui, text: &str, font: FontId, width: f32) -> f32 {
    ui.painter().layout(text.to_owned(), font, TEXT, width).size().y
}

/// Neither worked nor failed.
pub fn dash(p: &Painter, c: Pos2, colour: Color32) {
    p.line_segment([c - vec2(5.0, 0.0), c + vec2(5.0, 0.0)], Stroke::new(2.0, colour));
}

pub fn tick(p: &Painter, centre: Pos2, colour: Color32) {
    let o = centre - vec2(10.0, 10.2);
    p.add(Shape::line(vec![o + vec2(5.0, 10.3), o + vec2(8.6, 13.8), o + vec2(15.0, 6.6)], Stroke::new(2.0, colour)));
}

pub fn cross(p: &Painter, c: Pos2, colour: Color32) {
    let s = Stroke::new(2.0, colour);
    p.line_segment([c - vec2(4.5, 4.5), c + vec2(4.5, 4.5)], s);
    p.line_segment([c + vec2(-4.5, 4.5), c + vec2(4.5, -4.5)], s);
}

pub fn checkbox(ui: &Ui, id: Id, centre: Pos2, on: bool) {
    let b = Rect::from_center_size(centre, Vec2::splat(20.0));
    let t = ui.ctx().animate_value_with_time(id.with("tick"), if on { 1.0 } else { 0.0 }, 0.12);
    if t < 1.0 {
        ui.painter().rect_stroke(b, 6.0, Stroke::new(1.5, glass(0.30)), StrokeKind::Inside);
    }
    if t > 0.0 {
        ui.painter().rect_filled(b.shrink(4.0 * (1.0 - t)), 6.0, ACCENT.gamma_multiply(t));
        tick(ui.painter(), centre, ON_ACCENT.gamma_multiply(t));
    }
}

pub fn switch(ui: &Ui, right: Pos2, name: &str, on: bool) -> Response {
    let rect = Rect::from_min_size(pos2(right.x - 40.0, right.y - 11.0), vec2(40.0, 22.0));
    let id = ui.scope_id().with(("switch", name));
    let (r, h) = touch(ui, id, rect, name, true);
    let t = ui.ctx().animate_value_with_time(id.with("on"), if on { 1.0 } else { 0.0 }, 0.12);
    ui.painter().rect_filled(rect, 11.0, mix(glass(0.14 + 0.06 * h), ACCENT, t));
    ui.painter().circle_filled(pos2(rect.left() + 11.0 + 18.0 * t, rect.center().y), 7.5, mix(TEXT, ON_ACCENT, t));
    focus_ring(ui, &r, rect, 11.0);
    r
}

pub fn field(ui: &mut Ui, rect: Rect, id: &str, value: &mut String, hint: &str, font: FontId) -> Response {
    entry(ui, rect, id, value, hint, font, false)
}

/// One that shows dots for what's typed.
pub fn secret(ui: &mut Ui, rect: Rect, id: &str, value: &mut String) -> Response {
    entry(ui, rect, id, value, "", body(15.0), true)
}

fn entry(ui: &mut Ui, rect: Rect, id: &str, value: &mut String, hint: &str, font: FontId, hidden: bool) -> Response {
    let edit = ui.scope_id().with(("field", id));
    let live = ui.memory(|m| m.has_focus(edit));
    let t = ui.ctx().animate_value_with_time(edit.with("f"), if live { 1.0 } else { 0.0 }, HOVER);
    ui.painter().rect_filled(rect, 10.0, over(glass(0.07 + 0.03 * t), GROUND.gamma_multiply(0.72)));
    if t > 0.0 {
        ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.5, ACCENT.gamma_multiply(0.7 * t)), StrokeKind::Inside);
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect.shrink2(vec2(12.0, 0.0)).intersect(ui.clip_rect()));
    child.add(
        egui::TextEdit::singleline(value)
            .id(edit)
            .password(hidden)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(14, 0)))
            .min_size(rect.size())
            .align(Align2::LEFT_CENTER)
            .hint_text(egui::RichText::new(hint).color(FAINT))
            .font(font)
            .text_color(TEXT)
            .desired_width(rect.width()),
    )
}

/// A text box that scrolls. With `edit` false the text can only be selected and copied.
pub fn text_box(ui: &mut Ui, rect: Rect, id: &str, value: &mut String, edit: bool) {
    long_text(ui, rect, id, value, edit, false);
}

/// One that text is still being added to. It stays at the end, unless someone scrolls up.
pub fn live_box(ui: &mut Ui, rect: Rect, id: &str, value: &mut String) {
    long_text(ui, rect, id, value, false, true);
}

fn long_text(ui: &mut Ui, rect: Rect, id: &str, value: &mut String, edit: bool, follow: bool) {
    let box_id = ui.scope_id().with(("box", id));
    let live = edit && ui.memory(|m| m.has_focus(box_id));
    ui.painter().rect_filled(rect, 10.0, over(glass(if edit { 0.07 } else { 0.05 }), GROUND.gamma_multiply(0.72)));
    if live {
        ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.5, ACCENT.gamma_multiply(0.7)), StrokeKind::Inside);
    }
    let inner = rect.shrink2(vec2(14.0, 10.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    child.set_clip_rect(inner.expand2(vec2(8.0, 0.0)).intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt(box_id).auto_shrink(false).stick_to_bottom(follow).show(&mut child, |ui| {
        let mut shown = value.as_str();
        let base = if edit { egui::TextEdit::multiline(value) } else { egui::TextEdit::multiline(&mut shown) };
        ui.add_sized(
            vec2(inner.width(), inner.height()),
            base.id(box_id).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).font(mono(13.0)).text_color(if edit { TEXT } else { DIM }).desired_width(inner.width()),
        );
    });
}

/// A row of halftone dots with a wave running through it: the app is busy, and nothing more.
pub fn wave(ui: &Ui, left: Pos2, width: f32, seed: usize) {
    let time = ui.input(|i| i.time) as f32;
    let n = (width / 9.0) as usize;
    for k in 0..n {
        let s = 0.5 + 0.5 * (k as f32 * 0.42 - time * 3.0 - seed as f32 * 1.7).sin();
        let q = s * s;
        let colour = Color32::from_rgb((31.0 + 90.0 * q) as u8, (63.0 + 150.0 * q) as u8, 255);
        ui.painter().circle_filled(left + vec2(4.0 + k as f32 * 9.0, 0.0), 1.0 + 2.9 * q, colour);
    }
    ui.ctx().request_repaint_after(Duration::from_millis(80));
}

/// A share that is really known, in the same dots.
pub fn dots(ui: &Ui, left: Pos2, width: f32, share: f32) {
    dots_in(ui, left, width, share, ACCENT);
}

pub fn dots_in(ui: &Ui, left: Pos2, width: f32, share: f32, full: Color32) {
    let n = (width / 9.0) as usize;
    // From one end to the other, whatever the width.
    let step = (width - 8.0) / n.saturating_sub(1).max(1) as f32;
    for k in 0..n {
        let q = (share * n as f32 - k as f32).clamp(0.0, 1.0);
        let colour = mix(Color32::from_rgb(38, 70, 150), full, q);
        ui.painter().circle_filled(left + vec2(4.0 + k as f32 * step, 0.0), 1.2 + 1.9 * q, colour);
    }
}

/// How good something still is: a zone each for bad, caution and good, and a marker in the one
/// it's in. `at` goes from the bad end of that zone, 0, to the good end, 1.
pub fn zones(ui: &Ui, left: Pos2, width: f32, zone: usize, at: f32) {
    const BETWEEN: f32 = 12.0;
    let each = (width - 2.0 * BETWEEN) / 3.0;
    for (i, colour) in ZONES.into_iter().enumerate() {
        let from = left.x + (each + BETWEEN) * i as f32;
        let n = (each / 9.0) as usize;
        for k in 0..n {
            let x = from + 4.0 + k as f32 * (each - 8.0) / n.saturating_sub(1).max(1) as f32;
            let (r, colour) = if i == zone { (3.1, colour) } else { (1.9, colour.gamma_multiply(0.42)) };
            ui.painter().circle_filled(pos2(x, left.y), r, colour);
        }
        if i == zone {
            let mark = Rect::from_center_size(pos2(from + 4.0 + (each - 8.0) * at, left.y), vec2(4.0, 16.0));
            ui.painter().rect_filled(mark.expand(2.5), 4.5, Color32::from_rgb(20, 25, 33));
            ui.painter().rect_filled(mark, 2.0, TEXT);
        }
    }
}

/// Bad, caution and good.
pub const ZONES: [Color32; 3] = [DANGER, CAUTION, ACCENT];

pub fn floating(p: &Painter, rect: Rect, radius: u8) {
    let shadow = egui::epaint::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(130) };
    p.add(shadow.as_shape(rect, CornerRadius::same(radius)));
    liquid(p, rect, radius as f32, SURFACE.gamma_multiply(0.72), 0.0, 0.7);
}

// ───────────────────────────────────────────────────────────── toasts

/// Good news, or what to wait for, in a line that goes away by itself. Errors get a dialog instead.
#[derive(Default)]
pub struct Toasts(Option<(String, f64)>);

impl Toasts {
    pub fn say(&mut self, ctx: &Context, text: impl Into<String>) {
        self.0 = Some((text.into(), ctx.input(|i| i.time)));
        ctx.request_repaint();
    }

    #[cfg(test)]
    pub fn shows(&self, text: &str) -> bool {
        self.0.as_ref().is_some_and(|t| t.0 == text)
    }

    pub fn show(&mut self, ctx: &Context, bottom: Pos2, width: f32) {
        const HOLD: f32 = 4.0;
        let now = ctx.input(|i| i.time);
        let Some((text, since)) = &mut self.0 else { return };
        let age = (now - *since) as f32;
        if age > HOLD + 0.3 {
            self.0 = None;
            return;
        }
        let t = (1.0 - (1.0 - (age / 0.2).min(1.0)).powi(3)) * (1.0 - ((age - HOLD) / 0.3).clamp(0.0, 1.0));
        let mut p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("toast"))).with_clip_rect(ctx.viewport_rect());
        let g = p.layout(text.clone(), body(14.0), TEXT, width - 40.0);
        let size = g.size() + vec2(40.0, 22.0);
        let rect = Rect::from_center_size(bottom + vec2(0.0, -size.y / 2.0 + 14.0 * (1.0 - t)), size);
        p.set_opacity(t);
        floating(&p, rect, 20);
        p.galley(rect.min + vec2(20.0, 11.0), g, TEXT);
        // Reading it keeps it there.
        if ctx.input(|i| i.pointer.hover_pos()).is_some_and(|m| rect.contains(m)) && age > 0.2 && age < HOLD {
            *since = now - 0.2;
        }
        if age < 0.2 || age > HOLD {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_secs_f32(HOLD - age));
        }
    }
}
