//! The screens. Everything spans the whole window, and the button that does it is on the right.

use super::{
    App, Area, Ask, Check, Dialog, EditApp, EditCommand, MARGIN, Msg, PICKED, Update, View, key,
    kit::{self, ACCENT, DANGER, DIM, FAINT, Look, TEXT, body, line, mono, semi},
    license::{self, Taken, in_blocks},
    links::{named, progress_row, two_lines, words},
};
use crate::{
    book::{self, Runs},
    eta,
    files::{hash_text, size_text},
    installer, logs,
    queue::{Item, Job, State, clock, seconds},
    source::{self, Step},
    specs::{self, Block, Glyph, Row},
    stats,
    steps::{How, Step as Extra, Which},
    tasks,
    trouble::Trouble,
    update, when, win, zips,
};
use egui::{Align, Align2, Id, Key, Pos2, Rect, Sense, TextureHandle, Ui, UiBuilder, Vec2, pos2, vec2};
use std::{
    collections::HashMap,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

/// Middle of the menu bar and of page titles.
pub(super) const HEAD: f32 = MARGIN + kit::TABS_H / 2.0;
/// Where a page's content starts.
pub(super) const TOP: f32 = MARGIN + kit::TABS_H + 20.0;
/// Buttons inside a tile, all alike.
const SMALL: Vec2 = vec2(108.0, kit::SMALL_H);
pub(super) const PAD: f32 = 16.0;
const GAP: f32 = 10.0;
/// A label with its field, and the space to the next.
pub(super) const BLOCK: f32 = 80.0;
/// That space, which nothing needs after the last one.
pub(super) const LAST: f32 = BLOCK - 22.0 - kit::FIELD_H;
/// From one line in a part of Maintenance to the next.
const LINE: f32 = 34.0;

/// A scrolling area as wide as the page, with the scroll bar in the window's margin.
pub(super) fn scroll(ui: &mut Ui, area: Area, name: &str, top: f32, bottom: f32, add: impl FnOnce(&mut Ui)) {
    let rect = Rect::from_min_max(pos2(area.left - 4.0, top), pos2(area.right + MARGIN - 6.0, bottom));
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt(name).auto_shrink(false).show(&mut child, |ui| {
        add(ui);
        if ui.ctx().text_edit_focused() {
            return;
        }
        // Page Up, Page Down, Home and End, for lists too long for the wheel.
        let page = (bottom - top - 60.0).max(60.0);
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        let all = ui.min_rect();
        if pressed(Key::Home) {
            ui.scroll_to_rect(Rect::from_min_size(all.min, Vec2::ZERO), Some(Align::Min));
        } else if pressed(Key::End) {
            ui.scroll_to_rect(Rect::from_min_size(all.left_bottom(), Vec2::ZERO), Some(Align::Max));
        } else if pressed(Key::PageDown) || pressed(Key::PageUp) {
            ui.scroll_with_delta(vec2(0.0, if pressed(Key::PageUp) { page } else { -page }));
        }
    });
}

/// The next `height` of a scrolling area, exactly as wide as the page.
pub(super) fn row(ui: &mut Ui, area: Area, height: f32) -> Rect {
    let width = ui.available_width();
    let rect = ui.allocate_exact_size(vec2(width, height), Sense::hover()).0;
    Rect::from_x_y_ranges(area.left..=area.right, rect.y_range())
}

/// Lays `count` tiles out in as many columns as fit, which are three at the usual window size.
/// `add` draws one.
pub(super) fn grid(ui: &mut Ui, area: Area, count: usize, tall: f32, opened: f64, mut add: impl FnMut(&mut Ui, usize, Rect)) {
    let whole = area.right - area.left;
    let columns = (((whole + GAP) / (300.0 + GAP)) as usize).max(1);
    let wide = (whole - GAP * (columns as f32 - 1.0)) / columns as f32;
    for first in (0..count).step_by(columns) {
        let line = row(ui, area, tall + GAP);
        for i in first..(first + columns).min(count) {
            let rect = Rect::from_min_size(line.min + vec2((wide + GAP) * (i - first) as f32, 0.0), vec2(wide, tall));
            if ui.is_rect_visible(rect) {
                ui.scope(|ui| {
                    let drop = kit::arrive(ui, opened, i / columns * 2 + i % columns);
                    add(ui, i, rect.translate(vec2(0.0, drop)));
                });
            }
        }
    }
}

fn hovered(ui: &Ui, rect: Rect) -> bool {
    ui.ctx().input(|i| i.pointer.hover_pos()).is_some_and(|p| rect.contains(p)) && ui.ctx().layer_id_at(ui.ctx().input(|i| i.pointer.hover_pos()).unwrap_or_default()).is_none_or(|l| l == ui.layer_id())
}

/// How wide a page's title can be with the arrow beside it. It's in the middle, so both sides count.
fn title_width(area: Area) -> f32 {
    area.right - area.left - 2.0 * (kit::PILL_H + 12.0)
}

/// A page's title and the arrow that leads back. True when that was pressed.
pub(super) fn heading(ui: &Ui, area: Area, text: &str) -> bool {
    line(ui, pos2(area.full.center().x, HEAD), Align2::CENTER_CENTER, text, kit::title(), TEXT, title_width(area));
    kit::back(ui, pos2(area.left, HEAD)).clicked()
}

pub(super) fn small(ui: &Ui, right: Pos2, text: &str, look: Look, enabled: bool) -> egui::Response {
    kit::button(ui, Rect::from_min_size(right - vec2(SMALL.x, SMALL.y / 2.0), SMALL), (text, look, enabled))
}

pub(super) fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Preset buttons plus a small box for a new one, on as many lines as they need.
fn preset_picker(ui: &mut Ui, left: f32, right: f32, y: f32, all: &[String], chosen: &mut Vec<String>, fresh: &mut String) {
    let places = kit::wrap(ui, left, right, y, all, 130.0, false);
    for (p, place) in all.iter().zip(&places) {
        let on = chosen.contains(p);
        if kit::chip(ui, *place + vec2(0.0, 4.0), p, on).clicked() {
            if on { chosen.retain(|c| c != p) } else { chosen.push(p.clone()) }
        }
    }
    let r = kit::field(ui, Rect::from_min_size(places[all.len()], vec2(130.0, kit::FIELD_H)), "preset", fresh, "New preset", body(14.0));
    let name = fresh.trim().to_owned();
    if r.lost_focus() && !name.is_empty() {
        if !chosen.contains(&name) {
            chosen.push(name);
        }
        fresh.clear();
    }
}

/// Saved presets, then any just typed in.
fn with_new(mut all: Vec<String>, chosen: &[String]) -> Vec<String> {
    all.extend(chosen.iter().filter(|c| !all.contains(c)).cloned().collect::<Vec<_>>());
    all
}

/// Extra height for presets that don't fit on one line.
fn extra_lines(ui: &Ui, left: f32, right: f32, presets: &[String]) -> f32 {
    kit::wrap(ui, left, right, 0.0, presets, 130.0, false)[presets.len()].y
}

impl App {
    // ───────────────────────────────────────────────────────── menu

    pub(super) fn tabs(&mut self, ui: &Ui, area: Area) {
        const ALL: [View; 4] = [View::Apps, View::Commands, View::Parts, View::Maintenance];
        let picked = ALL.iter().position(|v| *v == self.view).unwrap_or(0);
        let ready = matches!(self.update, Update::Ready(_)) && self.view != View::Maintenance;
        let room = Rect::from_x_y_ranges(area.left..=area.right - if ready { SMALL.x + 12.0 } else { 0.0 }, HEAD..=HEAD);
        if let Some(i) = kit::tabs(ui, area.full.center().x, room, &["Apps", "Commands", "Troubleshooting", "Maintenance"], picked) {
            self.go(ALL[i]);
        }
        if ready && small(ui, pos2(area.right, HEAD), "Update ready", Look::Glass, true).clicked() {
            self.go(View::Maintenance);
        }
    }

    /// The bottom row of the two lists: add one on the left, install on the right, and how long
    /// that will take in between.
    fn list_buttons(&mut self, ui: &Ui, area: Area, add: &str, empty: bool) -> bool {
        if empty {
            return kit::spread(ui, area.left, area.right, area.foot, &[(add, Look::Primary, true)])[0];
        }
        let jobs = self.chosen();
        let apps = jobs.iter().filter(|j| matches!(j, Job::App(_))).count();
        let waiting = self.held.is_some();
        let text = match (apps, jobs.len() - apps) {
            _ if waiting => "Checking antivirus".to_owned(),
            (0, 0) => "Install".to_owned(),
            (a, 0) => format!("Install {}", plural(a, "app")),
            (0, c) => format!("Run {}", plural(c, "command")),
            (a, c) => format!("Install {a}, run {c}"),
        };
        // Commands that never ran could take any time.
        if !waiting && (apps > 0 || !jobs.is_empty() && jobs.iter().all(|j| matches!(j, Job::Command(c) if c.usual > 0))) {
            let time = eta::text(self.estimate(&jobs));
            let time = time[..1].to_uppercase() + &time[1..] + " on this PC";
            line(ui, pos2(area.full.center().x, area.foot + kit::PILL_H / 2.0), Align2::CENTER_CENTER, &time, body(14.0), DIM, area.right - area.left - 440.0);
        }
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[(add, Look::Glass, true), (&text, Look::Primary, !jobs.is_empty() && !waiting)]);
        if clicked[1] && !self.wait_to_install() {
            self.testing = false;
            self.install(jobs);
        }
        clicked[0]
    }

    /// The row above a list: presets, then one that ticks all of it. Returns where the list
    /// starts.
    fn pick_row(&mut self, ui: &Ui, area: Area, presets: &[String], ids: &[String]) -> f32 {
        let wide = if ids.is_empty() { 0.0 } else { kit::chip_width(ui, "Unselect all") };
        let places = kit::wrap(ui, area.left, area.right, TOP - 4.0, presets, wide, true);
        for (p, place) in presets.iter().zip(&places) {
            let members: Vec<String> = (self.book.apps.iter().filter(|a| a.presets.contains(p)).map(|a| format!("a:{}", a.id)))
                .chain(self.book.commands.iter().filter(|c| c.presets.contains(p)).map(|c| format!("c:{}", c.id)))
                .collect();
            let on = members.iter().all(|m| self.ticked.contains(m));
            if kit::chip(ui, *place, p, on).clicked() {
                for m in members {
                    if on {
                        self.ticked.remove(&m);
                    } else {
                        self.ticked.insert(m);
                    }
                }
            }
        }
        if !ids.is_empty() {
            let every = ids.iter().all(|id| self.ticked.contains(id));
            if kit::chip_of(ui, places[presets.len()], wide, if every { "Unselect all" } else { "Select all" }, false).clicked() {
                if every {
                    self.ticked.retain(|t| !ids.contains(t));
                } else {
                    self.ticked.extend(ids.iter().cloned());
                }
            }
        }
        places.last().map_or(TOP, |p| p.y + kit::CHIP_H + 16.0)
    }

    // ───────────────────────────────────────────────────────── apps

    pub(super) fn apps_page(&mut self, ui: &mut Ui, area: Area) {
        self.tabs(ui, area);
        let presets = self.book.presets();
        let ids: Vec<String> = self.book.apps.iter().map(|a| format!("a:{}", a.id)).collect();
        let top = self.pick_row(ui, area, &presets, &ids);
        let mut open = None;
        let opened = self.opened;
        if self.book.apps.is_empty() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, "No apps yet", body(15.0), DIM, 400.0);
        }
        scroll(ui, area, "apps", top, area.foot - 12.0, |ui| {
            grid(ui, area, self.book.apps.len(), 60.0, opened, |ui, i, rect| {
                let app = &self.book.apps[i];
                let id = Id::unique(("app", &app.id));
                let (r, h) = kit::touch(ui, id, rect, &app.name, true);
                let tick = format!("a:{}", app.id);
                let on = self.ticked.contains(&tick);
                kit::tile(ui, rect, h);
                let mid = rect.center().y;
                kit::icon(ui, pos2(rect.left() + PAD + 16.0, mid), self.icons.get(&app.id), &app.name);
                kit::checkbox(ui, id, pos2(rect.right() - PAD - 10.0, mid), on);
                let (x, right) = (rect.left() + 62.0, rect.right() - PAD - 32.0);
                let here = installer::is_installed(&self.installed, &app.name, &app.listed_as);
                let over = hovered(ui, rect);
                let (edit, edge) = kit::link(ui, pos2(right + 6.0, mid), id.with("edit"), "Edit", if over { 1.0 } else { 0.0 });
                // The name always leaves room for Edit, so it doesn't change under the mouse.
                let y = named(ui, pos2(x, mid), edge - x, &app.name, true);
                let after = kit::origin(ui, pos2(x, y), !app.link.is_empty(), DIM);
                let about = size_text(app.size()) + if here { ", installed" } else { "" };
                line(ui, pos2(after, y), Align2::LEFT_CENTER, &about, body(13.0), DIM, if over { edge } else { right } - after);
                if edit.clicked() {
                    open = Some(app.clone());
                } else if r.clicked() && !self.ticked.remove(&tick) {
                    self.ticked.insert(tick);
                }
            });
        });
        if let Some(app) = open {
            return self.open_app(app, false);
        }
        if self.list_buttons(ui, area, "Add app", self.book.apps.is_empty()) {
            self.open_starters();
        }
    }

    pub(super) fn open_app(&mut self, app: book::App, new: bool) {
        // One that was left during its download has this page until it's saved.
        let first = self.edit_app.as_ref().filter(|e| e.step.is_some() || self.unsaved()).map(|e| (e.app.id == app.id, e.step.is_some(), e.called().to_owned()));
        match first {
            Some((true, ..)) => return self.go(View::EditApp),
            Some((_, true, _)) => {
                self.wait();
                return;
            }
            Some((.., name)) => return self.say(format!("Save or cancel {name} first")),
            None => {}
        }
        self.edit_app = Some(EditApp::new(app, new));
        self.list_programs();
        self.go(View::EditApp);
    }

    pub(super) fn edit_app_page(&mut self, ui: &mut Ui, area: Area) {
        self.watch_folder(ui.input(|i| i.events.contains(&egui::Event::WindowFocused(true))));
        let Some(edit) = &self.edit_app else { return self.back(View::Apps) };
        let left = heading(ui, area, if edit.new { "Add app" } else { "Edit app" }) || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        let presets = with_new(self.book.presets(), &edit.app.presets);
        let (step, reading) = (edit.step, edit.reading);
        let (l, r) = (area.left, area.right);
        let half = (r - l - 20.0) / 2.0;
        // The left and right half of the page, or all of it for something that stands alone.
        let (one, two, all) = ((l, l + half), (r - half, r), (l, r));
        let zipped = edit.app.zipped();
        let program = edit.app.inside.to_lowercase().ends_with(".exe");
        // What there is to set, in two columns. The switch for the blocks of a license number is
        // beside it. The number stays where it is, whatever comes and goes when it's turned on.
        let before = [program, !edit.app.portable, edit.zip(&self.folders).is_none()].into_iter().filter(|there| *there).count();
        let mut asked = Vec::new();
        for (ask, wanted) in [
            (Set::Type, program),
            (Set::Installs, !edit.app.portable),
            (Set::From, edit.zip(&self.folders).is_none()),
            (Set::Pin, before % 2 == 1),
            (Set::License, true),
            (Set::Blocks, edit.licensed),
            (Set::Pin, before % 2 == 0),
            (Set::Switches, edit.app.silent && !edit.app.portable),
            (Set::Presets, true),
        ] {
            if wanted {
                asked.push(ask);
            }
        }
        let presets_in = if asked.len() % 2 == 0 { two } else { all };
        let more = extra_lines(ui, presets_in.0, presets_in.1, &presets);
        let opened = self.opened;
        let (mut pick, mut browse, mut why, mut change, mut fetch, mut copied) = (false, false, false, false, false, false);

        scroll(ui, area, "edit-app", TOP, area.foot - 12.0, |ui| {
            ui.scope(|ui| {
                let drop = kit::arrive(ui, opened, 0);
                let edit = self.edit_app.as_mut().unwrap();
                let from_new_file = edit.source.is_some();
                let second = zipped || from_new_file && !reading && edit.got.is_none() && !edit.source.as_ref().is_some_and(|s| zips::is_zip(s));
                // What someone changed in its folder by hand.
                let noted = if from_new_file { String::new() } else { edit.folder.text() };
                let refused = edit.folder.trouble.is_some();
                let noted_wide = r - l - 2.0 * PAD - if refused { 70.0 } else { 0.0 };
                let noted_h = if noted.is_empty() { 0.0 } else { kit::height(ui, &noted, body(14.0), noted_wide) };
                let above = if second { 108.0 } else { 64.0 };
                let head = above + if noted.is_empty() { 0.0 } else { noted_h + 12.0 };
                let fields = (2 + asked.len().div_ceil(2)) as f32 * BLOCK - LAST;
                let space = row(ui, area, head + 20.0 + fields + more).translate(vec2(0.0, drop));
                if edit.saving {
                    ui.disable();
                }

                let file = edit.source.as_ref().and_then(|s| s.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| edit.app.file.clone());
                let have = !file.is_empty();
                kit::tile(ui, Rect::from_min_size(space.min, vec2(space.width(), head)), 0.0);
                let mid = space.top() + 32.0;
                let b = small(ui, pos2(r - PAD, mid), if have { "Replace" } else { "Choose file" }, if have { Look::Glass } else { Look::Primary }, step.is_none());
                pick = b.clicked();
                let mut edge = b.rect.left();
                if !edit.new && !from_new_file {
                    let b = small(ui, pos2(edge - GAP, mid), "Open folder", Look::Glass, step.is_none());
                    (browse, edge) = (b.clicked(), b.rect.left());
                }
                let mut x = l + PAD;
                let mut wide = edge - x - 16.0;
                if have {
                    let picture = if from_new_file || edit.ico.is_some() { PICKED } else { &edit.app.id };
                    kit::icon(ui, pos2(x + 16.0, mid), if reading { None } else { self.icons.get(picture) }, &edit.app.name);
                    x += 46.0;
                    wide -= 46.0;
                    // A portable app has no kind of installer to name.
                    let kind = if edit.app.portable { "" } else { edit.app.kind.label() };
                    // It's over before anyone could read this, unless there's a lot to read.
                    const SOON: Duration = Duration::from_millis(400);
                    let looking = edit.watch.since.map(|s| s.elapsed());
                    if looking.is_some_and(|t| t < SOON) {
                        ui.ctx().request_repaint_after(SOON);
                    }
                    let about = if reading { "Looking inside".to_owned() } else if looking.is_some_and(|t| t >= SOON) { "Looking at its folder".to_owned() } else { [kind, edit.version()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ") };
                    line(ui, pos2(x, if about.is_empty() { mid } else { mid - 10.0 }), Align2::LEFT_CENTER, &file, body(15.0), TEXT, wide);
                    line(ui, pos2(x, mid + 11.0), Align2::LEFT_CENTER, &about, body(13.0), DIM, wide);
                } else {
                    line(ui, pos2(x, mid), Align2::LEFT_CENTER, "No installer chosen", body(15.0), DIM, wide);
                }
                let y = mid + 48.0;
                if zipped {
                    let several = edit.programs.len() > 1;
                    if several {
                        change = small(ui, pos2(r - PAD, y), "Change", Look::Glass, step.is_none() && !reading).clicked();
                    }
                    line(ui, pos2(l + PAD, y), Align2::LEFT_CENTER, &format!("Runs {}", edit.app.inside), body(14.0), TEXT, if several { r - l - 2.0 * PAD - SMALL.x - 16.0 } else { r - l - 2.0 * PAD });
                } else if second {
                    line(ui, pos2(l + PAD, y), Align2::LEFT_CENTER, "Copy everything in its folder", body(14.0), TEXT, wide);
                    if kit::switch(ui, pos2(r - PAD, y), "Copy everything in its folder", edit.whole_folder).clicked() {
                        edit.whole_folder ^= true;
                    }
                }
                if !noted.is_empty() {
                    let y = space.top() + above - 4.0;
                    kit::words(ui, pos2(l + PAD, y), &noted, body(14.0), if refused { DANGER } else { TEXT }, noted_wide);
                    why = refused && kit::link(ui, pos2(r - PAD + 8.0, y + 9.0), Id::unique("folder-why"), "Details", 1.0).0.clicked();
                }

                let mut y = space.top() + head + 20.0;
                let below = |(a, b): (f32, f32), y: f32| Rect::from_min_max(pos2(a, y + 22.0), pos2(b, y + 22.0 + kit::FIELD_H));
                kit::label(ui, pos2(l, y), "Download link");
                let link = below((l, r - SMALL.x - GAP), y);
                let ready = !edit.app.link.trim().is_empty() && step.is_none() && !reading;
                let typed = kit::field(ui, link, "link", &mut edit.app.link, "GitHub project, download page or link to the installer", body(15.0));
                fetch = small(ui, pos2(r, link.center().y), if edit.new { "Download" } else { "Update" }, Look::Glass, ready).clicked();
                fetch |= ready && typed.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                y += BLOCK;
                // A portable app is listed under the name it gets here.
                let alone = edit.new || edit.app.portable;
                let name_in = if alone { all } else { one };
                kit::label(ui, pos2(name_in.0, y), "Name");
                kit::field(ui, below(name_in, y), "name", &mut edit.app.name, "", body(15.0));
                if !alone {
                    kit::label(ui, pos2(two.0, y), "Name in Windows' app list");
                    kit::field(ui, below(two, y), "listed", &mut edit.app.listed_as, "Filled in by the first install", body(15.0));
                }

                for (i, ask) in asked.iter().enumerate() {
                    let left = i % 2 == 0;
                    if left {
                        y += BLOCK;
                    }
                    let at = if left { one } else { two };
                    let app = &mut edit.app;
                    match ask {
                        Set::Type => {
                            kit::label(ui, pos2(at.0, y), "Type");
                            if let Some(i) = kit::choice(ui, below(at, y), "type", &["Installer", "Portable app"], app.portable as usize) {
                                app.portable = i == 1;
                            }
                        }
                        Set::Installs => {
                            kit::label(ui, pos2(at.0, y), "Installs");
                            if let Some(i) = kit::choice(ui, below(at, y), "how", &["Silently", "In its own window"], !app.silent as usize) {
                                (app.silent, edit.windowed) = (i == 0, false);
                            }
                        }
                        Set::From => {
                            kit::label(ui, pos2(at.0, y), "Runs from");
                            if let Some(i) = kit::choice(ui, below(at, y), "from", &["A copy on the PC", "The drive"], app.from_drive as usize) {
                                app.from_drive = i == 1;
                            }
                        }
                        Set::Switches => {
                            kit::label(ui, pos2(at.0, y), "Silent switches");
                            kit::field(ui, below(at, y), "args", &mut app.args, "", mono(14.0));
                        }
                        Set::Pin => {
                            const PIN: &str = "Pin to taskbar";
                            let field = below(at, y);
                            line(ui, field.left_center(), Align2::LEFT_CENTER, PIN, body(15.0), TEXT, field.width() - 60.0);
                            if kit::switch(ui, field.right_center(), PIN, app.pin).clicked() {
                                app.pin ^= true;
                            }
                        }
                        Set::License => {
                            const LICENSE: &str = "License number";
                            let field = below(at, y);
                            if edit.licensed {
                                kit::label(ui, pos2(at.0, y), LICENSE);
                                kit::field(ui, Rect::from_min_max(field.min, field.max - vec2(60.0, 0.0)), "license", &mut app.license, "", mono(14.0));
                                let number = app.license.trim();
                                if !number.is_empty() && kit::link(ui, pos2(at.1 + 8.0, y + 8.0), Id::unique("copy-license"), "Copy", 1.0).0.clicked() {
                                    copied = true;
                                }
                            } else {
                                line(ui, field.left_center(), Align2::LEFT_CENTER, LICENSE, body(15.0), TEXT, field.width() - 60.0);
                            }
                            if kit::switch(ui, field.right_center(), LICENSE, edit.licensed).clicked() {
                                edit.licensed ^= true;
                                // Someone has to type the number in there.
                                if edit.licensed && app.silent && !app.portable {
                                    (app.silent, edit.windowed) = (false, true);
                                } else if !edit.licensed && std::mem::take(&mut edit.windowed) {
                                    app.silent = true;
                                }
                            }
                        }
                        Set::Blocks => {
                            const BLOCKS: &str = "Copy in blocks";
                            let field = below(at, y);
                            line(ui, field.left_center(), Align2::LEFT_CENTER, BLOCKS, body(15.0), TEXT, field.width() - 60.0);
                            if kit::switch(ui, field.right_center(), BLOCKS, app.license_blocks).clicked() {
                                app.license_blocks ^= true;
                            }
                        }
                        Set::Presets => {
                            kit::label(ui, pos2(presets_in.0, y), "Presets");
                            preset_picker(ui, presets_in.0, presets_in.1, y + 22.0, &presets, &mut app.presets, &mut edit.preset);
                        }
                    }
                }
            });
        });
        if copied {
            let app = self.edit_app.as_ref().unwrap().app.clone();
            self.copy_license(&app, None);
        }
        if change {
            return self.turn(View::Inside);
        }
        if pick {
            self.asks.push(Ask::Installer);
        }
        if browse {
            self.open_folder();
        }
        if why {
            self.dialog = self.edit_app.as_ref().and_then(|e| e.folder.trouble.clone()).map(Dialog::Trouble);
        }
        if fetch {
            return self.download(None);
        }

        let edit = self.edit_app.as_ref().unwrap();
        if let Some(step) = step {
            let (said, share) = words(step);
            if progress_row(ui, area, &said, share, edit.stop.load(Ordering::Relaxed)) {
                self.stop_download();
            } else if left {
                self.back(View::Apps);
            }
            return;
        }
        // While its folder is looked at, nobody knows yet what there is to save.
        let ready = !edit.app.name.trim().is_empty() && (edit.source.is_some() || !edit.app.file.is_empty() && edit.watch.since.is_none() && edit.folder.trouble.is_none()) && !edit.reading;
        let id = edit.app.id.clone();
        let cancel = ("Cancel", Look::Glass, true);
        let save = ("Save", Look::Primary, ready && self.unsaved());
        let [delete, back, test, keep] = if edit.new {
            let c = kit::spread(ui, l, r, area.foot, &[cancel, save]);
            [false, c[0], false, c[1]]
        } else {
            let c = kit::spread(ui, l, r, area.foot, &[("Delete", Look::Danger, true), ("Test install", Look::Glass, ready && edit.source.is_none() && !edit.folder.differs()), cancel, save]);
            [c[0], c[2], c[1], c[3]]
        };
        if keep || test {
            self.save_app(test);
        } else if left || back {
            self.edit_app = None;
            self.back(View::Apps);
        } else if delete && !self.wait() {
            self.dialog = Some(Dialog::DeleteApp(id));
        }
    }

    /// Sets an app to install in its own window from now on, and does that right away. The others
    /// that didn't work are still ticked.
    fn install_in_window(&mut self, id: &str) {
        if self.wait_to_install() {
            return;
        }
        let Some(app) = self.book.apps.iter_mut().find(|a| a.id == id) else { return };
        app.silent = false;
        let job = Job::App(app.clone());
        self.save();
        self.install(vec![job]);
    }

    pub(super) fn save_app(&mut self, test: bool) {
        // Only what was typed can be saved at any time.
        if test && self.wait_to_install() || self.edit_app.as_ref().is_some_and(|e| e.source.is_some() || e.folder.differs()) && self.wait() {
            return;
        }
        let edit = self.edit_app.as_mut().unwrap();
        let mut app = edit.app.clone();
        app.link = app.link.trim().to_owned();
        if !app.link.is_empty()
            && let Err(why) = source::read(&app.link)
        {
            return self.complain(why);
        }
        // What the server called the file only means something for that file and that link.
        if edit.source.is_some() {
            (app.version, app.mark) = edit.got.as_ref().map(|g| (g.version.clone(), if g.link == app.link { g.mark.clone() } else { String::new() })).unwrap_or_default();
        } else if self.book.apps.iter().any(|a| a.id == app.id && a.link != app.link) {
            app.mark.clear();
        }
        app.name = app.name.trim().to_owned();
        app.args = app.args.trim().to_owned();
        app.listed_as = app.listed_as.trim().to_owned();
        app.license = if edit.licensed { app.license.trim().to_owned() } else { String::new() };
        app.license_blocks &= !app.license.is_empty();
        let typed = edit.preset.trim();
        if !typed.is_empty() && !app.presets.iter().any(|p| p == typed) {
            app.presets.push(typed.to_owned());
        }
        // A zip can't be run where it is.
        app.from_drive &= !app.zipped();
        if edit.new {
            app.id = book::new_id(&app.name, self.book.apps.iter().map(|a| a.id.as_str()));
        }
        if let Some(source) = edit.source.clone() {
            (edit.step, edit.saving) = (Some(Step::Storing(0.0)), true);
            // A different installer takes its own time.
            app.usual = 0;
            let (whole, ico, stop, folders) = (edit.whole_folder, edit.ico.clone(), edit.stop.clone(), self.folders.clone());
            // A download stays until it's stored.
            let hold = edit.got.clone();
            self.spawn(move |send| {
                let mut last = Instant::now();
                let done = tasks::store(&folders, app, &source, whole, ico.as_deref(), &mut |share| {
                    if last.elapsed().as_millis() > 100 {
                        last = Instant::now();
                        send(super::Msg::Storing(share));
                    }
                    !stop.load(Ordering::Relaxed)
                });
                drop(hold);
                send(super::Msg::Stored(done));
            });
            return self.back(View::Apps);
        }
        if edit.folder.differs() {
            edit.folder.picture.keep(&self.folders, &app);
            let main = |app: &book::App| app.files.iter().find(|r| r.path == app.file).cloned();
            if self.book.apps.iter().any(|a| a.id == app.id && main(a) != main(&app)) {
                app.usual = 0;
            }
        }
        if let Some(ico) = &edit.ico {
            // Another file in the same zip, with its own icon and its own time.
            let _ = std::fs::write(app.ico(&self.folders), ico);
            app.usual = 0;
            app.listed_as.clear();
        }
        self.put(app.clone());
        self.edit_app = None;
        if test {
            // Forgetting the name makes the run find it again.
            app.listed_as.clear();
            self.back(View::Apps);
            self.testing = true;
            self.install(vec![Job::App(app)]);
        } else {
            self.back(View::Apps);
        }
    }

    /// All files in the zip that can be run, to pick another one.
    pub(super) fn inside_page(&mut self, ui: &mut Ui, area: Area) {
        let Some(edit) = &self.edit_app else { return self.back(View::Apps) };
        let back = heading(ui, area, "File to run");
        let opened = self.opened;
        let mut picked = None;
        scroll(ui, area, "inside", TOP, area.foot + kit::PILL_H, |ui| {
            grid(ui, area, edit.programs.len(), 60.0, opened, |ui, i, rect| {
                let entry = &edit.programs[i];
                let (folder, name) = entry.parts();
                let (r, h) = kit::touch(ui, Id::unique(("inside", &entry.path)), rect, &entry.path, true);
                kit::tile(ui, rect, h);
                let mid = rect.center().y;
                let mut right = rect.right() - PAD;
                if entry.path == edit.app.inside {
                    kit::tick(ui.painter(), pos2(right - 10.0, mid), ACCENT);
                    right -= 32.0;
                }
                let about = if folder.is_empty() { size_text(entry.size) } else { format!("{} in {folder}", size_text(entry.size)) };
                two_lines(ui, rect, rect.left() + PAD, right, name, &about, DIM);
                if r.clicked() {
                    picked = Some(entry.path.clone());
                }
            });
        });
        let same = picked.as_ref().is_some_and(|p| *p == edit.app.inside);
        if picked.is_some() || back || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            self.turn(View::EditApp);
        }
        if picked.is_some() && !same {
            self.look_inside(picked);
        }
    }

    // ───────────────────────────────────────────────────────── commands

    pub(super) fn commands_page(&mut self, ui: &mut Ui, area: Area) {
        self.tabs(ui, area);
        let ids: Vec<String> = self.book.commands.iter().map(|c| format!("c:{}", c.id)).collect();
        let top = self.pick_row(ui, area, &[], &ids);
        let (mut open, mut run, mut built_in) = (None, None, None);
        let opened = self.opened;
        scroll(ui, area, "commands", top, area.foot - 12.0, |ui| {
            // These are built in, and have a page of their own instead of an output.
            const BUILT_IN: [(&str, View); 2] = [("PC specs", View::Specs), ("Clean up", View::Cleanup)];
            grid(ui, area, BUILT_IN.len() + self.book.commands.len(), 60.0, opened, |ui, i, rect| {
                let Some(command) = i.checked_sub(BUILT_IN.len()).map(|i| &self.book.commands[i]) else {
                    let (name, page) = BUILT_IN[i];
                    let id = Id::unique(("built in", name));
                    let (r, h) = kit::touch(ui, id, rect, name, true);
                    kit::tile(ui, rect, h);
                    let mid = rect.center().y;
                    let (go, edge) = kit::link(ui, pos2(rect.right() - PAD + 8.0, mid), id.with("go"), "Open", 1.0);
                    line(ui, pos2(rect.left() + PAD, mid), Align2::LEFT_CENTER, name, body(15.0), TEXT, edge - rect.left() - PAD);
                    if r.clicked() || go.clicked() {
                        built_in = Some(page);
                    }
                    return;
                };
                let id = Id::unique(("command", &command.id));
                let (r, h) = kit::touch(ui, id, rect, &command.name, true);
                kit::tile(ui, rect, h);
                let tick = format!("c:{}", command.id);
                let mid = rect.center().y;
                kit::checkbox(ui, id, pos2(rect.right() - PAD - 10.0, mid), self.ticked.contains(&tick));
                let (go, edge) = kit::link(ui, pos2(rect.right() - PAD - 26.0, mid), id.with("run"), "Run", 1.0);
                let over = hovered(ui, rect);
                let (edit, before) = kit::link(ui, pos2(edge, mid), id.with("edit"), "Edit", if over { 1.0 } else { 0.0 });
                // The name always leaves room for Edit, so it doesn't change under the mouse.
                let (x, about) = (rect.left() + PAD, self.about_command(command));
                let y = named(ui, pos2(x, mid), before - x - 4.0, &command.name, !about.is_empty());
                line(ui, pos2(x, y), Align2::LEFT_CENTER, about, body(13.0), DIM, if over { before } else { edge } - x - 4.0);
                if edit.clicked() {
                    open = Some(command.clone());
                } else if go.clicked() {
                    run = Some(command.clone());
                } else if r.clicked() && !self.ticked.remove(&tick) {
                    self.ticked.insert(tick);
                }
            });
        });
        match built_in {
            Some(View::Cleanup) => return self.open_cleanup(),
            Some(page) => {
                if self.specs.is_empty() {
                    self.read_specs();
                }
                return self.go(page);
            }
            None => {}
        }
        if let Some(command) = open {
            return self.open_command(command, false);
        }
        if let Some(command) = run {
            return self.install(vec![Job::Command(command)]);
        }
        if self.list_buttons(ui, area, "Add command", self.book.commands.is_empty() && self.ticked.is_empty()) {
            self.open_more_commands();
        }
    }

    pub(super) fn open_command(&mut self, command: book::Command, new: bool) {
        // One that was left for another page still has what was typed.
        if let Some(name) = self.unsaved_command() {
            if self.edit_command.as_ref().is_some_and(|e| e.command.id != command.id) {
                return self.say(format!("Save or cancel {} first", if name.is_empty() { "the command" } else { name }));
            }
        } else {
            self.edit_command = Some(EditCommand { command, new, preset: String::new() });
        }
        self.go(View::EditCommand);
    }

    pub(super) fn edit_command_page(&mut self, ui: &mut Ui, area: Area) {
        let saved = self.book.presets();
        // One that was changed outside the app is put right by saving it again.
        let changed = self.unsaved_command().is_some() || self.edit_command.as_ref().is_some_and(|e| !e.new && !e.command.intact());
        let Some(edit) = &mut self.edit_command else { return self.go(View::Commands) };
        let presets = with_new(saved, &edit.command.presets);
        let left = heading(ui, area, if edit.new { "Add command" } else { "Edit command" });
        let (l, r) = (area.left, area.right);
        let half = (r - l - 20.0) / 2.0;
        kit::label(ui, pos2(l, TOP), "Name");
        kit::field(ui, Rect::from_min_size(pos2(l, TOP + 22.0), vec2(half, kit::FIELD_H)), "command-name", &mut edit.command.name, "", body(15.0));
        kit::label(ui, pos2(r - half, TOP), "Presets");
        preset_picker(ui, r - half, r, TOP + 22.0, &presets, &mut edit.command.presets, &mut edit.preset);
        let y = TOP + BLOCK + extra_lines(ui, r - half, r, &presets);
        const WITH: [Runs; 2] = [Runs::PowerShell, Runs::Cmd];
        let with = Rect::from_min_size(pos2(l, y), vec2(180.0, kit::SMALL_H));
        if let Some(i) = kit::choice(ui, with, "runs", &["PowerShell", "cmd"], WITH.iter().position(|w| *w == edit.command.runs).unwrap_or_default()) {
            edit.command.runs = WITH[i];
        }
        kit::text_box(ui, Rect::from_min_max(pos2(l, y + kit::SMALL_H + 10.0), pos2(r, area.foot - 20.0)), "script", &mut edit.command.script, true);

        let ready = changed && !edit.command.name.trim().is_empty() && !edit.command.script.trim().is_empty();
        let (cancel, save) = (("Cancel", Look::Glass, true), ("Save", Look::Primary, ready));
        let id = edit.command.id.clone();
        let [delete, back, keep] = if edit.new {
            let c = kit::spread(ui, l, r, area.foot, &[cancel, save]);
            [false, c[0], c[1]]
        } else {
            let c = kit::spread(ui, l, r, area.foot, &[("Delete", Look::Danger, true), cancel, save]);
            [c[0], c[1], c[2]]
        };
        if keep {
            let mut edit = self.edit_command.take().unwrap();
            edit.command.name = edit.command.name.trim().to_owned();
            edit.command.sha256 = hash_text(&edit.command.script);
            let typed = edit.preset.trim().to_owned();
            if !typed.is_empty() && !edit.command.presets.contains(&typed) {
                edit.command.presets.push(typed);
            }
            if edit.new {
                edit.command.id = book::new_id(&edit.command.name, self.book.commands.iter().map(|c| c.id.as_str()));
                self.book.commands.push(edit.command);
            } else if let Some(old) = self.book.commands.iter_mut().find(|c| c.id == id) {
                *old = edit.command;
            }
            self.save();
            self.go(View::Commands);
        } else if left || back || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            self.edit_command = None;
            self.go(View::Commands);
        } else if delete {
            self.dialog = Some(Dialog::DeleteCommand(id));
        }
    }

    // ───────────────────────────────────────────────────────── PC specs

    /// What the batteries do changes while someone looks, and with every plug.
    fn watch_batteries(&mut self) {
        const PAUSE: Duration = Duration::from_secs(2);
        if self.reading_specs || cfg!(test) || !self.specs.iter().any(|b| b.glyph == Glyph::Battery) {
            return;
        }
        self.ctx.request_repaint_after(PAUSE);
        if self.asked_batteries.is_none_or(|at| at.elapsed() >= PAUSE) {
            self.asked_batteries = Some(Instant::now());
            let here = self.checkup.here.clone();
            self.spawn(move |send| {
                let now = specs::batteries(&here);
                // One that doesn't answer right now keeps its card.
                if !now.is_empty() {
                    send(Msg::Batteries(now));
                }
            });
        }
    }

    pub(super) fn specs_page(&mut self, ui: &mut Ui, area: Area) {
        let back = heading(ui, area, "PC specs");
        let known = !self.specs.is_empty();
        self.watch_batteries();
        if !known {
            kit::wave(ui, area.full.center() - vec2(99.0, 0.0), 198.0, 0);
        }
        let simple = !self.all_specs;
        if known {
            let rect = Rect::from_min_size(pos2(area.right - 184.0, HEAD - 18.0), vec2(184.0, 36.0));
            if kit::choice(ui, rect, "specs view", &["Simple", "Detailed"], self.all_specs as usize).is_some() {
                self.all_specs ^= true;
            }
        }
        let opened = self.opened;
        scroll(ui, area, if simple { "specs" } else { "all specs" }, TOP, area.foot - 12.0, |ui| {
            let whole = area.right - area.left;
            let least = if simple { 300.0 } else { 340.0 };
            let columns = (((whole + GAP) / (least + GAP)) as usize).max(1);
            let wide = (whole - GAP * (columns as f32 - 1.0)) / columns as f32;
            // Read from left to right, in the same order on every PC. Those side by side are equally tall.
            for (line, blocks) in self.specs.chunks(columns).enumerate() {
                let tall = blocks.iter().map(|b| spec_tile(ui, Rect::from_min_size(Pos2::ZERO, vec2(wide, 0.0)), b, simple, false)).fold(0.0, f32::max);
                let space = row(ui, area, tall + GAP);
                for (i, block) in blocks.iter().enumerate() {
                    let rect = Rect::from_min_size(space.min + vec2((wide + GAP) * i as f32, 0.0), vec2(wide, tall));
                    if ui.is_rect_visible(rect) {
                        ui.scope(|ui| {
                            let drop = kit::arrive(ui, opened, line * 2 + i);
                            spec_tile(ui, rect.translate(vec2(0.0, drop)), block, simple, true);
                        });
                    }
                }
            }
        });
        let again = if self.reading_specs { "Reading" } else { "Read again" };
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[(again, Look::Glass, !self.reading_specs), ("Copy", Look::Primary, known)]);
        if clicked[1] {
            ui.ctx().copy_text(specs::text(&self.specs));
            self.say("Copied");
        } else if clicked[0] {
            self.read_specs();
        } else if back || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            self.go(View::Commands);
        }
    }

    // ───────────────────────────────────────────────────────── maintenance

    pub(super) fn maintenance_page(&mut self, ui: &mut Ui, area: Area) {
        self.tabs(ui, area);
        let opened = self.opened;
        scroll(ui, area, "maintenance", TOP, area.foot + kit::PILL_H, |ui| {
            for part in 0..9 {
                ui.scope(|ui| {
                    let drop = kit::arrive(ui, opened, part * 2);
                    match part {
                        0 => self.sync_part(ui, area, drop),
                        1 => self.antivirus_part(ui, area, drop),
                        2 => self.integrity_part(ui, area, drop),
                        3 => self.updates_part(ui, area, drop),
                        4 => self.shop_part(ui, area, drop),
                        5 => self.bookmarks_part(ui, area, drop),
                        6 => self.logs_part(ui, area, drop),
                        7 => self.records_part(ui, area, drop),
                        _ => self.update_part(ui, area, drop),
                    }
                });
            }
        });
    }

    fn antivirus_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let status = self.guard.clone();
        let folders = [self.folders.apps(), self.folders.work.clone()];
        let text;
        let (mut why, mut act) = (None, None);
        let (mut excluded, mut list) = (false, false);
        match &status {
            None => text = "Checking".into(),
            Some(g) if g.trouble.is_some() => {
                let t = g.trouble.as_ref().unwrap();
                (text, why) = (t.what.clone(), Some(t));
                act = Some(("Try again", Look::Glass));
            }
            Some(g) if g.defender => {
                let where_to = if g.excluded { "The installer folders are excluded in Windows Defender" } else { "Windows Defender scans the installer folders" };
                text = where_to.to_owned();
                act = Some(if g.excluded { ("Remove", Look::Glass) } else { ("Exclude", Look::Glass) });
                excluded = g.excluded;
            }
            Some(g) if g.active.is_empty() => text = "No antivirus is on".into(),
            Some(g) => {
                text = format!("{} is on. Exclude these folders in its own settings", g.active.join(" and "));
                list = true;
            }
        }
        let lines = 1 + if excluded { 1 } else if list { folders.len() } else { 0 };
        let mut part = Part::new(ui, area, drop, "Antivirus", &text, why, Part::room(lines), act.is_some() as usize);
        if part.why_clicked {
            self.dialog = why.cloned().map(Dialog::Trouble);
        }
        if let Some((label, look)) = act
            && part.button(ui, if self.guard_busy { "Working" } else { label }, look, !self.guard_busy)
            && !(self.busy() && self.wait())
        {
            match &status {
                Some(g) if g.trouble.is_none() => self.set_exclusion(!g.excluded, false),
                _ => {
                    self.guard = None;
                    self.look_around_guard();
                }
            }
        }
        if list {
            for path in folders {
                if part.copy(ui, &path.display().to_string()) {
                    self.say("Copied");
                }
            }
        }
        // The line above names it already, if it's on.
        let named = status.as_ref().is_some_and(|g| g.defender && g.trouble.is_none());
        let exclude = if named { "Exclude during installs" } else { "Exclude from Windows Defender during installs" };
        if part.switch(ui, exclude, !self.book.settings.scan) {
            self.book.settings.scan ^= true;
            self.save();
        }
        if excluded {
            let kept = !crate::guard::temporary(&self.folders);
            if part.switch(ui, "Keep excluded after closing", kept) && !self.guard_busy {
                self.set_exclusion(true, !kept);
            }
        }
    }

    fn integrity_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let total = tasks::count(&self.book);
        let commands = self.book.commands.len();
        let problems = if let Check::Over(p) = &self.check { p.clone() } else { Vec::new() };
        let text = match &self.check {
            Check::Never => format!("{}, {}", plural(total - commands, "file"), plural(commands, "command")),
            Check::Copying => "Copying the files back".into(),
            Check::Running(n) => format!("Checking {} of {total}", (n + 1).min(total)),
            Check::Over(p) if p.is_empty() => "Nothing has changed since it was added".into(),
            Check::Over(p) => plural(p.len(), "problem"),
        };
        let running = matches!(self.check, Check::Copying | Check::Running(_));
        let fixable = problems.iter().any(|p| p.file.is_some());
        let inside = area.right - area.left - 2.0 * (PAD + 4.0);
        // Files that are gone or changed for the same reason give it once.
        let reasons: Vec<&str> = problems.iter().enumerate().map(|(i, p)| if i > 0 && problems[i - 1].trouble.why == p.trouble.why { "" } else { p.trouble.why.as_str() }).collect();
        let heights: Vec<f32> = reasons.iter().map(|why| if why.is_empty() { 36.0 } else { 44.0 + kit::height(ui, why, body(13.0), inside - 90.0) }).collect();
        let more = if problems.is_empty() { 0.0 } else { heights.iter().sum::<f32>() + 8.0 };
        let mut part = Part::new(ui, area, drop, "File integrity", &text, None, more, 1 + fixable as usize);
        if fixable && part.button(ui, "Copy back", Look::Primary, true) && !self.wait() {
            self.asks.push(Ask::MainFolder);
        }
        let check = match self.check {
            Check::Copying => "Copying",
            Check::Running(_) => "Checking",
            _ => "Check",
        };
        if part.button(ui, check, Look::Glass, !running && total > 0) {
            self.check_files();
        }
        let mut y = part.more;
        for ((p, tall), why) in problems.iter().zip(heights).zip(reasons) {
            let rect = Rect::from_min_size(pos2(area.left + 8.0, y), vec2(area.right - area.left - 16.0, tall));
            let (r, h) = kit::touch(ui, Id::unique(("problem", &p.name, &p.file)), rect, &p.name, true);
            ui.painter().rect_filled(rect, 8.0, kit::glass(0.07 * h));
            let x = area.left + PAD + 4.0;
            let state = line(ui, pos2(area.right - PAD - 4.0, y + 18.0), Align2::RIGHT_CENTER, &p.trouble.what, body(13.0), DANGER, 90.0);
            let name = line(ui, pos2(x, y + 18.0), Align2::LEFT_CENTER, &p.name, body(15.0), TEXT, inside * 0.45);
            if let Some((_, file)) = &p.file {
                line(ui, pos2(name.right() + 12.0, y + 18.0), Align2::LEFT_CENTER, file, body(13.0), DIM, state.left() - name.right() - 28.0);
            }
            kit::words(ui, pos2(x, y + 32.0), why, body(13.0), DIM, inside - 90.0);
            if r.clicked() {
                let what = format!("{} {}", p.file.as_ref().map_or(p.name.as_str(), |f| f.1.as_str()), match p.trouble.what.as_str() {
                    "Changed" => tasks::ALTERED,
                    "Missing" => "is missing from the drive",
                    _ => "can't be read",
                });
                self.dialog = Some(Dialog::Trouble(Trouble { what, ..p.trouble.clone() }));
            }
            y += tall;
        }
    }

    fn logs_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let runs = self.logs.iter().filter(|e| e.run()).count();
        let text = match (self.logs.iter().find(|e| e.run()), self.logs.first()) {
            (None, None) => "No runs yet".to_owned(),
            (None, Some(last)) => format!("{}, {}", if last.crash() { "Only a crash" } else { "Only troubleshooting" }, last.when),
            (Some(last), _) => format!("{}, the last on {}", plural(runs, "run"), last.when.split(' ').next().unwrap_or_default()),
        };
        let some = !self.logs.is_empty();
        let mut part = Part::new(ui, area, drop, "Logs", &text, None, 0.0, some as usize);
        if some && part.button(ui, "Open", Look::Glass, true) {
            self.open_logs();
        }
    }

    pub(super) fn logs_page(&mut self, ui: &mut Ui, area: Area) {
        let back = heading(ui, area, "Logs");
        let opened = self.opened;
        let mut open = None;
        if self.logs.is_empty() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, "No logs", body(15.0), DIM, 400.0);
        }
        scroll(ui, area, "logs", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, self.logs.len(), 60.0, opened, |ui, i, rect| {
                let entry = &self.logs[i];
                let (r, h) = kit::touch(ui, Id::unique(("log", &entry.file)), rect, &format!("{} {}", entry.pc, entry.when), true);
                kit::tile(ui, rect, h);
                let mid = rect.center().y;
                let (ended, ink) = match entry.count {
                    Some(n) if n.failed > 0 => (format!("{} failed", n.failed), DANGER),
                    Some(n) if n.unsure > 0 => (format!("{} not confirmed", n.unsure), DIM),
                    Some(n) if n.ok > 0 => (format!("{} ok", n.ok), DIM),
                    Some(_) if entry.run() => ("Cancelled".to_owned(), DIM),
                    _ => (String::new(), DIM),
                };
                let said = line(ui, pos2(rect.right() - PAD, mid), Align2::RIGHT_CENTER, &ended, body(13.0), ink, 130.0);
                two_lines(ui, rect, rect.left() + PAD, said.left() - 12.0, &entry.pc, &entry.when, DIM);
                if r.clicked() {
                    open = Some(entry.clone());
                }
            });
        });
        if let Some(entry) = open {
            return self.open_log(entry);
        }

        // How old they have to be, and the button that says how many that is.
        let days: Option<i64> = self.log_days.parse().ok();
        let today = logs::day(&win::now().0).unwrap_or_default();
        let old = days.map(|days| logs::older(&self.logs, days, today)).unwrap_or_default();
        let delete = if self.deleting_logs { "Deleting".to_owned() } else if old.is_empty() { "Delete logs".to_owned() } else { format!("Delete {}", plural(old.len(), "log")) };
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[(&delete, Look::Danger, !old.is_empty() && !self.deleting_logs)]);
        if !self.logs.is_empty() {
            const FIELD: f32 = 72.0;
            let (mid, centre) = (area.foot + kit::PILL_H / 2.0, area.full.center().x);
            let field = Rect::from_center_size(pos2(centre + 16.0, mid), vec2(FIELD, kit::FIELD_H));
            line(ui, pos2(field.left() - 12.0, mid), Align2::RIGHT_CENTER, "Older than", body(14.0), DIM, 120.0);
            line(ui, pos2(field.right() + 12.0, mid), Align2::LEFT_CENTER, if days == Some(1) { "day" } else { "days" }, body(14.0), DIM, 60.0);
            kit::field(ui, field, "log-days", &mut self.log_days, "", body(15.0));
            self.log_days.retain(|c| c.is_ascii_digit());
            self.log_days.truncate(4);
        }
        if clicked[0] {
            let before = when::day_first(&logs::date(today - days.unwrap_or_default()));
            self.dialog = Some(Dialog::DeleteLogs(old, before));
        } else if back || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            self.go(View::Maintenance);
        }
    }

    pub(super) fn log_page(&mut self, ui: &mut Ui, area: Area) {
        let Some((entry, text)) = &self.log else { return self.go(View::Logs) };
        let back = heading(ui, area, &format!("{}, {}", entry.pc, entry.when));
        if let Some(text) = text {
            // Its first line is the heading.
            let mut rest = match text.split_once("\n\n") {
                Some((_, rest)) if !entry.crash() => rest.trim_end(),
                _ => text.trim_end(),
            }
            .to_owned();
            kit::text_box(ui, Rect::from_min_max(pos2(area.left, TOP), pos2(area.right, area.foot - 20.0)), &format!("log {}", entry.file.display()), &mut rest, false);
        }
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[("Copy", Look::Primary, text.is_some())]);
        if clicked[0] {
            ui.ctx().copy_text(text.clone().unwrap_or_default());
            self.say("Copied");
        } else if back || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            self.log = None;
            self.go(View::Logs);
        }
    }

    fn records_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let file = stats::file(&self.folders);
        let some = self.records > 0;
        let text = if some { format!("{} on record", plural(self.records, "install")) } else { "No installs on record yet".to_owned() };
        let mut part = Part::new(ui, area, drop, "Install data", &text, None, 0.0, some as usize);
        if some && part.button(ui, "Show file", Look::Glass, true) {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", file.display())).spawn();
        }
    }

    fn update_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let update = self.update.clone();
        let (text, why, label, look, enabled) = match &update {
            Update::Never => ("Not checked for a newer version yet".to_owned(), None, "Check", Look::Glass, true),
            Update::Checking => ("Looking for a newer version".to_owned(), None, "Checking", Look::Glass, false),
            Update::Newest => ("This is the newest version".to_owned(), None, "Check", Look::Glass, true),
            Update::Loading(v, share) => (format!("Downloading version {v}, {:.0}%", share * 100.0), None, "Loading", Look::Glass, false),
            Update::Ready(v) => (format!("Version {v} is ready and takes over the next time PM Installer opens"), None, "Update now", Look::Primary, true),
            Update::Failed(t) => (t.what.clone(), Some(t), "Try again", Look::Glass, true),
        };
        let mut part = Part::new(ui, area, drop, &format!("PM Installer {}", update::VERSION), &text, why, Part::room(1), 1);
        if part.why_clicked {
            self.dialog = why.cloned().map(Dialog::Trouble);
        }
        if part.button(ui, label, look, enabled) {
            if !matches!(update, Update::Ready(_)) {
                self.look_for_update(true);
            } else if !(self.working() && self.wait()) {
                self.restart_into_update();
            }
        }
        if part.switch(ui, "Look for updates when it opens", !self.book.settings.no_auto_update) {
            self.book.settings.no_auto_update ^= true;
            self.save();
        }
    }

    // ───────────────────────────────────────────────────────── a run

    pub(super) fn run_page(&mut self, ui: &mut Ui, area: Area) {
        let Some(queue) = &self.queue else { return self.back(View::Apps) };
        let slowness = self.pc.slowness();
        let run = queue.run.lock().unwrap();
        let (good, items, over, restart) = (run.good(), run.items.clone(), run.over, run.restart);
        let (steps, again) = (run.steps.clone(), run.again);
        let took = if over { run.took } else { run.so_far() };
        let known = eta::known(&run);
        let left = if over { 0.0 } else { eta::left(&run, self.pc.limit(), slowness) };
        let (drive_free, elsewhere) = (run.drive_free, run.log_elsewhere.clone());
        drop(run);
        let skipping = queue.skipping();
        let failed: Vec<Job> = items.iter().filter(|i| i.state == State::Failed).map(|i| i.job.clone()).collect();
        let only_apps = items.iter().all(|i| matches!(i.job, Job::App(_)));
        // The row of a single item has its name, so the title says how it's going.
        let title = match &items[..] {
            [one] => match (&one.state, only_apps) {
                (State::Done { sure: false, .. }, _) => "Not confirmed",
                (State::Done { .. }, true) => "Installed",
                (State::Done { .. }, false) => "Done",
                (State::Failed, true) => "Not installed",
                (State::Failed, false) => "Not finished",
                (State::Skipped, true) => "Not installed",
                (State::Skipped, false) => "Not run",
                (_, true) => "Installing",
                (_, false) => "Running",
            }
            .to_owned(),
            all => format!("{good} of {} {}", all.len(), if only_apps { "installed" } else { "done" }),
        };
        let centre = area.full.center().x;
        // Only what comes after the installs is left.
        let finishing = !over && items.iter().all(|i| i.state.over());
        let cancelling = !over && !finishing && items.iter().all(|i| i.state.over() || i.cancelling());
        let mut under = Vec::new();
        // The row of a single item shows its time already, or its details do.
        let timed = match &items[..] {
            [Item { state: State::Running(_) | State::Done { sure: true, .. }, .. }] => true,
            [one] => one.trouble.as_ref().is_some_and(|t| t.detail.contains("Ran for")),
            _ => false,
        };
        if finishing || !timed {
            under.push(match (over, cancelling) {
                (true, _) => format!("Took {}", clock(took)),
                (_, true) => format!("{} so far, cancelling", clock(took)),
                _ if finishing => format!("{} so far, almost done", clock(took)),
                _ if !known => format!("{} so far", clock(took)),
                _ => format!("{} so far, {} left", clock(took), eta::text(left)),
            });
        }
        if over && restart {
            under.push("This PC needs a restart".into());
        }
        if let (true, Some(dir)) = (over, elsewhere) {
            under.push(format!("The drive couldn't be written to, so the log is in {}", dir.display()));
        } else if !over && drive_free {
            under.push("The drive can be unplugged".into());
        }
        let up = ui.ctx().animate_value_with_time(Id::unique("run title"), if under.is_empty() { 0.0 } else { 8.0 }, 0.15);
        line(ui, pos2(centre, HEAD - up), Align2::CENTER_CENTER, &title, kit::title(), TEXT, title_width(area));
        line(ui, pos2(centre, HEAD + 18.0), Align2::CENTER_CENTER, &under.join(". "), body(14.0), DIM, title_width(area));
        // A step that's being tried again has the PC to itself.
        let free = !again;
        let back = kit::back(ui, pos2(area.left, HEAD)).clicked() || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        if !over {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }

        let opened = self.opened;
        let (mut cancel, mut retry, mut windowed) = (None, None, None);
        let (mut copied, mut license) = (false, None);
        // In the end, whatever needs attention comes first.
        let mut order: Vec<usize> = (0..items.len()).chain((items.len()..).zip(&steps).filter(|(_, s)| s.shown()).map(|(i, _)| i)).collect();
        if over {
            order.sort_by_key(|i| items.get(*i).map_or_else(|| steps[*i - items.len()].trouble.is_none(), |item| item.trouble.is_none()));
        }
        // A long list keeps the install that's going on in view. It only moves when the next one
        // starts, and not while someone reads an error.
        let going = |s: fn(&State) -> bool| items.iter().position(|i| s(&i.state));
        let ended = over && !self.followed.is_some_and(|(was_over, ..)| was_over);
        let target = match self.opened_row {
            Some(row) => Some(row),
            // The end starts at the top, where what needs attention is.
            None if ended => order.first().copied(),
            None if over => None,
            None => going(|s| matches!(s, State::Running(_) | State::Waiting)).or_else(|| going(|s| matches!(s, State::Copying(_)))).or_else(|| steps.iter().position(|s| s.how == How::Working && s.shown()).map(|i| items.len() + i)),
        };
        let prints = target.and_then(|t| items.get(t)).is_some_and(printing);
        let follow = target.filter(|t| self.followed != Some((over, *t, prints)));
        let reading = self.opened_row.is_some();
        // A lone command has the page to itself, and so has what it prints.
        let most = if items.len() == 1 && !only_apps { (area.foot - 12.0 - TOP - 60.0 - 26.0 - PAD - GAP).max(120.0) } else { BOX };
        scroll(ui, area, "run", TOP, area.foot - 12.0, |ui| {
            for (place, i) in order.into_iter().enumerate() {
                let mut entry = items.get(i).map_or_else(|| Entry::step(&steps[i - items.len()], over && !again), |item| Entry::item(item, slowness));
                // Until then the others have the PC.
                entry.again = entry.again.filter(|_| over).map(|(text, ok)| (text, ok && free));
                if let Some(Job::App(app)) = items.get(i).map(|item| &item.job).filter(|_| !entry.license.is_empty()) {
                    entry.blocks = in_blocks(app).then(|| self.taken.get(&app.license).cloned().unwrap_or_default());
                }
                let space = ui.scope(|ui| {
                    let drop = kit::arrive(ui, opened, place);
                    match run_row(ui, area, i, entry, drop, most, &self.icons, &mut self.opened_row) {
                        Some(Wish::Cancel) => cancel = Some(i),
                        Some(Wish::Again) if i < items.len() => windowed = Some(i),
                        Some(Wish::Again) => retry = Some(i - items.len()),
                        Some(Wish::Copied) => copied = true,
                        Some(Wish::License(block)) => license = Some((i, block)),
                        None => {}
                    }
                });
                if follow == Some(i) {
                    ui.scroll_to_rect(space.response.rect, if ended { Some(Align::Min) } else if reading { None } else { Some(Align::Center) });
                }
            }
        });
        if let Some(row) = follow {
            self.followed = Some((over, row, prints));
        }
        if copied {
            self.say("Copied");
        }
        if let Some((Item { job: Job::App(app), .. }, block)) = license.map(|(i, block)| (&items[i], block)) {
            self.copy_license(app, block);
        }
        if back {
            // It carries on without this page, which is only done with once the run is.
            if over && free && self.settled {
                self.queue = None;
            }
            return self.back(View::Apps);
        }
        if let Some(Job::App(app)) = windowed.map(|i| &items[i].job) {
            return self.install_in_window(&app.id);
        }
        if retry.is_some() && self.wait() {
            return;
        }
        let queue = self.queue.as_ref().unwrap();
        if let Some(step) = retry {
            queue.again(step);
            return;
        }
        if let Some(i) = cancel {
            if items[i].delicate() {
                self.dialog = Some(Dialog::CancelOne(i));
            } else {
                queue.cancel(i);
            }
            return;
        }

        if !over {
            let waiting = items.iter().any(|i| matches!(i.state, State::Queued | State::Copying(_) | State::Waiting));
            let several = items.len() > 1;
            let mut all = vec![("Cancel all", Look::Danger, !cancelling && !finishing)];
            if several && waiting && !cancelling {
                all.push((if skipping { "Skipping" } else { "Skip the rest" }, Look::Glass, !skipping));
            }
            // One app has its own Cancel button already.
            if several {
                let clicked = kit::spread(ui, area.left, area.right, area.foot, &all);
                if clicked[0] {
                    self.dialog = Some(Dialog::CancelAll);
                } else if clicked.get(1) == Some(&true) {
                    queue.skip_rest();
                }
            }
            return;
        }
        let mut all = Vec::new();
        if restart {
            all.push(("Restart", if failed.is_empty() { Look::Primary } else { Look::Glass }, free));
        }
        if !failed.is_empty() {
            all.push((if failed.len() == 1 { "Try again" } else { "Retry failed" }, Look::Primary, free));
        }
        let fine = all.is_empty();
        if fine {
            all.push(("OK", Look::Primary, free));
        }
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &all);
        if fine && clicked[0] {
            self.queue = None;
            self.back(View::Apps);
        } else if !failed.is_empty() && clicked.last() == Some(&true) {
            self.install(failed);
        } else if restart && clicked[0] && !self.wait() {
            self.dialog = Some(Dialog::Restart);
        }
    }
}

/// What the edit page asks, besides the name.
#[derive(Clone, Copy, PartialEq)]
enum Set {
    Type,
    Installs,
    From,
    Switches,
    Pin,
    License,
    Blocks,
    Presets,
}

/// One part of the PC. Returns how tall it is, and only draws it when `draw` is set.
fn spec_tile(ui: &Ui, rect: Rect, block: &Block, simple: bool, draw: bool) -> f32 {
    /// Where the values start, so they line up.
    const VALUES: f32 = 104.0;
    let (l, r) = (rect.left() + PAD, rect.right() - PAD);
    if draw {
        kit::tile(ui, rect, if block.glyph == Glyph::Stick { 1.0 } else { 0.0 });
        let mid = rect.top() + 32.0;
        kit::part_icon(ui, pos2(l + 16.0, mid), block.glyph);
        let (x, wide) = (l + 46.0, r - l - 46.0);
        let name = if block.name.is_empty() { block.title } else { &block.name };
        let under = if simple { &block.brief } else if block.name.is_empty() { "" } else { block.title };
        if under.is_empty() {
            line(ui, pos2(x, mid), Align2::LEFT_CENTER, name, body(15.0), TEXT, wide);
        } else {
            line(ui, pos2(x, mid - 10.0), Align2::LEFT_CENTER, name, body(15.0), TEXT, wide);
            line(ui, pos2(x, mid + 11.0), Align2::LEFT_CENTER, under, body(13.0), if simple && block.tight { DANGER } else { DIM }, wide);
        }
    }
    let rows: Vec<&Row> = block.rows.iter().filter(|r| !simple || r.matters()).collect();
    let mut y = rect.top() + 64.0;
    for (i, row) in rows.iter().enumerate() {
        y += match row {
            Row::Name(name) => {
                let gap = if i > 0 { 12.0 } else { 0.0 };
                if draw {
                    line(ui, pos2(l, y + gap), Align2::LEFT_TOP, name, semi(13.0), TEXT, r - l);
                }
                gap + 24.0
            }
            Row::Fact(what, value) => {
                let tall = kit::height(ui, value, body(13.0), r - l - VALUES);
                if draw {
                    line(ui, pos2(l, y), Align2::LEFT_TOP, what, body(13.0), DIM, VALUES - 8.0);
                    kit::words(ui, pos2(l + VALUES, y), value, body(13.0), TEXT, r - l - VALUES);
                }
                tall + 7.0
            }
            Row::Bar { left, right, share, tight } => {
                if draw {
                    let said = line(ui, pos2(r, y + 2.0), Align2::RIGHT_TOP, right, body(13.0), if *tight { DANGER } else { DIM }, (r - l) * 0.7);
                    line(ui, pos2(l, y + 2.0), Align2::LEFT_TOP, left, body(13.0), TEXT, said.left() - l - 12.0);
                    kit::dots_in(ui, pos2(l - 1.0, y + 28.0), r - l + 2.0, *share, if *tight { DANGER } else { ACCENT });
                }
                42.0
            }
            Row::Health { zone, at, said } => {
                if draw {
                    let zone = *zone as usize;
                    let said = line(ui, pos2(r, y + 2.0), Align2::RIGHT_TOP, said, body(13.0), if zone == 2 { DIM } else { kit::ZONES[zone] }, (r - l) * 0.75);
                    line(ui, pos2(l, y + 2.0), Align2::LEFT_TOP, "Health", body(13.0), TEXT, said.left() - l - 12.0);
                    kit::zones(ui, pos2(l - 1.0, y + 30.0), r - l + 2.0, zone, *at);
                }
                46.0
            }
            Row::Note(text) => {
                if draw {
                    line(ui, pos2(l, y), Align2::LEFT_TOP, text, body(13.0), DIM, r - l);
                }
                23.0
            }
            Row::Warning(text) => {
                let tall = kit::height(ui, text, body(13.0), r - l);
                if draw {
                    kit::words(ui, pos2(l, y), text, body(13.0), DANGER, r - l);
                }
                tall + 7.0
            }
        };
    }
    y - rect.top() + if rows.is_empty() { 0.0 } else { PAD - 7.0 }
}

/// One tile of the maintenance page: a title, how it's going, and buttons on the right.
pub(super) struct Part {
    /// Right end and middle of the next button.
    next: Pos2,
    /// Where anything below the head goes.
    more: f32,
    /// Left end and middle of the next line there.
    below: Pos2,
    /// What buttons and switches have their middle on.
    axis: f32,
    why_clicked: bool,
    id: Id,
}

impl Part {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ui: &mut Ui, area: Area, drop: f32, title: &str, text: &str, why: Option<&Trouble>, more: f32, buttons: usize) -> Part {
        let left = area.left + PAD + 4.0;
        let wide = area.right - PAD - buttons as f32 * (SMALL.x + GAP) - left - 10.0;
        let why_h = why.map_or(0.0, |t| kit::height(ui, &t.why, body(13.0), wide) + 6.0);
        let head = 76.0 + why_h;
        let rect = row(ui, area, head + more + GAP).translate(vec2(0.0, drop));
        let rect = Rect::from_min_max(rect.min, rect.max - vec2(0.0, GAP));
        kit::tile(ui, rect, 0.0);
        line(ui, pos2(left, rect.top() + 27.0), Align2::LEFT_CENTER, title, semi(15.0), TEXT, wide);
        let said = line(ui, pos2(left, rect.top() + 49.0), Align2::LEFT_CENTER, text, body(14.0), if why.is_some() { DANGER } else { DIM }, wide - if why.is_some() { 70.0 } else { 0.0 });
        let mut why_clicked = false;
        if let Some(t) = why {
            why_clicked = kit::link(ui, pos2(said.right() + 74.0, said.center().y), Id::unique(("why", title)), "Details", 1.0).0.clicked();
            kit::words(ui, pos2(left, rect.top() + 64.0), &t.why, body(13.0), DIM, wide);
        }
        let (next, more) = (pos2(area.right - PAD, rect.top() + 38.0), rect.top() + head);
        Part { next, more, below: pos2(left, more + 8.0), axis: next.x - SMALL.x / 2.0, why_clicked, id: Id::unique(("part", title.split(' ').next())) }
    }

    /// How much taller a part gets with this many lines under its head. There's as much space
    /// between them and the button as there is around all of it.
    pub(super) fn room(lines: usize) -> f32 {
        if lines == 0 { 0.0 } else { 38.0 + LINE * (lines - 1) as f32 }
    }

    /// The next line under the head, with a switch in the middle below the button. True when it's
    /// clicked.
    pub(super) fn switch(&mut self, ui: &Ui, name: &str, on: bool) -> bool {
        let at = self.below;
        self.below.y += LINE;
        line(ui, at, Align2::LEFT_CENTER, name, body(14.0), TEXT, self.axis - 36.0 - at.x);
        kit::switch(ui, pos2(self.axis + 20.0, at.y), name, on).clicked()
    }

    /// One of a few short names on the next line. Returns the one that was picked.
    pub(super) fn pick(&mut self, ui: &Ui, name: &str, options: &[&str], now: usize) -> Option<usize> {
        let at = self.below;
        self.below.y += LINE;
        kit::choice(ui, Rect::from_min_size(at - vec2(0.0, 16.0), vec2(72.0 * options.len() as f32, 32.0)), name, options, now)
    }

    /// The same with a path, and a link that copies it.
    fn copy(&mut self, ui: &Ui, path: &str) -> bool {
        const COPY: &str = "Copy";
        let at = self.below;
        self.below.y += LINE;
        let half = kit::galley(ui.painter(), COPY, semi(13.0), DIM).size().x / 2.0 + 8.0;
        let (r, edge) = kit::link(ui, pos2(self.axis + half, at.y), Id::unique(("copy", path)), COPY, 1.0);
        line(ui, at, Align2::LEFT_CENTER, path, mono(13.0), DIM, edge - 8.0 - at.x);
        if r.clicked() {
            ui.ctx().copy_text(path.to_owned());
        }
        r.clicked()
    }

    /// Adds a button to the left of the ones before it, so the affirmative one goes first.
    pub(super) fn button(&mut self, ui: &mut Ui, text: &str, look: Look, enabled: bool) -> bool {
        let r = ui.push_id(self.id, |ui| small(ui, self.next, text, look, enabled)).inner;
        self.next.x = r.rect.left() - GAP;
        r.clicked()
    }
}

enum Wish {
    Cancel,
    Again,
    Copied,
    /// Its license number, or the block of it that was clicked.
    License(Option<usize>),
}

#[derive(PartialEq)]
enum Mark {
    None,
    Tick,
    Dash,
    Cross,
}

/// One row of a run: an app, a command, or a step after them.
struct Entry<'a> {
    name: &'a str,
    said: String,
    ink: egui::Color32,
    /// Not its turn, or it never came.
    quiet: bool,
    trouble: Option<&'a Trouble>,
    output: &'a str,
    /// More of it may come any moment, so it's shown all the time.
    live: bool,
    /// To copy into its window, or into the app once it's installed.
    license: &'a str,
    /// How far that is, if it's copied in blocks.
    blocks: Option<Taken>,
    mark: Mark,
    /// It's at work, and how far if that's known.
    busy: Option<Option<f32>>,
    /// Whether these buttons work right now, if they're there. The second one has a name.
    cancel: Option<bool>,
    again: Option<(&'static str, bool)>,
    picture: Picture<'a>,
    key: String,
}

enum Picture<'a> {
    App(&'a book::App),
    Command,
    Step(Glyph),
}

/// The most of a command's output or an error's details that's shown at once.
const BOX: f32 = 230.0;

/// A command that's running and has something to show.
fn printing(item: &Item) -> bool {
    matches!(item.state, State::Running(_)) && !item.output.is_empty()
}

/// How a running item is doing against the time it usually takes.
fn progress(item: &Item, since: Instant, slowness: f32) -> String {
    let (so_far, usual) = (since.elapsed(), eta::usual(&item.job, slowness));
    let usual_text = clock(Duration::from_secs_f32(usual.max(1.0)));
    let known = match &item.job {
        Job::App(a) if !a.quiet() => return clock(so_far),
        Job::App(a) => a.usual > 0,
        Job::Command(c) if c.usual == 0 => return clock(so_far),
        Job::Command(_) => true,
    };
    let late = so_far.as_secs_f32() > usual * 1.5 + 5.0;
    match (late, known) {
        (true, true) => format!("{}, longer than the usual {usual_text}", clock(so_far)),
        (true, false) => format!("{}, longer than expected", clock(so_far)),
        _ if so_far.as_secs_f32() > usual => format!("{}, usually about {usual_text}", clock(so_far)),
        _ => format!("{} of about {usual_text}", clock(so_far)),
    }
}

impl<'a> Entry<'a> {
    fn item(item: &'a Item, slowness: f32) -> Entry<'a> {
        let trouble = item.trouble.as_ref();
        let from_drive = matches!(&item.job, Job::App(a) if a.from_drive) || !item.note.is_empty();
        let mut said = match &item.state {
            _ if item.cancelling() && !item.state.over() => "Cancelling".into(),
            State::Queued if item.ready => "Copied, waiting for its turn".into(),
            State::Queued => "Waiting for its turn".into(),
            State::Copying(p) if matches!(&item.job, Job::App(a) if a.zipped()) => format!("Unpacking to this PC, {:.0}%", p * 100.0),
            State::Copying(p) if from_drive => format!("Checking, {:.0}%", p * 100.0),
            State::Copying(p) => format!("Copying to this PC, {:.0}%", p * 100.0),
            State::Waiting => "Windows is busy with another install. Trying again every 10 seconds".into(),
            State::Running(_) | State::Done { sure: true, .. } if item.facts.opened.is_some() => format!("Its window opened after {}", seconds(item.facts.opened.unwrap_or_default())),
            State::Running(since) => progress(item, *since, slowness),
            State::Done { sure: false, .. } | State::Failed => trouble.map(|t| t.what.clone()).unwrap_or_default(),
            State::Done { took, .. } => format!("Took {}", clock(*took)),
            State::Skipped => "Cancelled before it started".into(),
        };
        if !item.state.over() && !item.note.is_empty() {
            said += &format!(". {}", item.note);
        }
        let quiet = matches!(item.state, State::Queued | State::Skipped);
        Entry {
            name: item.job.name(),
            said,
            ink: if item.state == State::Failed { DANGER } else if quiet { FAINT } else { DIM },
            quiet,
            trouble,
            output: &item.output,
            live: printing(item),
            license: match &item.job {
                Job::App(a) if item.state != State::Skipped => &a.license,
                _ => "",
            },
            blocks: None,
            mark: match item.state {
                State::Done { sure: true, .. } => Mark::Tick,
                State::Done { .. } | State::Skipped => Mark::Dash,
                State::Failed => Mark::Cross,
                _ => Mark::None,
            },
            busy: match item.state {
                State::Running(_) => Some(None),
                State::Copying(p) => Some(Some(p)),
                _ => None,
            },
            cancel: (!item.state.over()).then(|| item.can_cancel()),
            again: (item.state.over() && item.facts.try_window).then_some(("Own window", true)),
            picture: match &item.job {
                Job::App(a) => Picture::App(a),
                Job::Command(_) => Picture::Command,
            },
            key: key(&item.job),
        }
    }

    /// `free` is whether it could be tried again right now.
    fn step(step: &'a Extra, free: bool) -> Entry<'a> {
        let quiet = step.how == How::Waiting;
        Entry {
            name: step.which.name(),
            said: match step.how {
                How::Waiting => "Waiting for its turn".into(),
                How::Working => step.which.doing().into(),
                _ => step.said.clone(),
            },
            ink: if step.how == How::Failed { DANGER } else if quiet { FAINT } else { DIM },
            quiet,
            trouble: step.trouble.as_ref().filter(|_| step.over()),
            output: "",
            live: false,
            license: "",
            blocks: None,
            mark: match step.how {
                How::Waiting | How::Working => Mark::None,
                How::Done => Mark::Tick,
                How::Skipped => Mark::Dash,
                How::Failed => Mark::Cross,
            },
            busy: (step.how == How::Working).then_some(None),
            cancel: None,
            again: (step.over() && step.again).then_some(("Try again", free)),
            picture: Picture::Step(match step.which {
                Which::Defender => Glyph::Shield,
                Which::Bookmarks => Glyph::Bookmark,
                Which::Shop => Glyph::Card,
                Which::Websites => Glyph::Globe,
                Which::Clock => Glyph::Clock,
                Which::Icons => Glyph::Screen,
                Which::Wallpaper => Glyph::Picture,
                Which::Pins => Glyph::Pin,
            }),
            key: format!("s:{}", step.which.name()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_row(ui: &mut Ui, area: Area, index: usize, entry: Entry, drop: f32, most: f32, icons: &HashMap<String, Option<TextureHandle>>, opened: &mut Option<usize>) -> Option<Wish> {
    let mut wish = None;
    let Entry { name, trouble, output, license, live, .. } = entry;
    // Everything known about it, from the reason to what a command printed.
    let mut detail = trouble.map(|t| t.detail.clone()).unwrap_or_default();
    if !output.is_empty() {
        detail += &if detail.is_empty() { output.to_owned() } else { format!("\nOutput:\n{output}") };
    }
    let fix = trouble.map_or("", |t| t.fix.as_str());
    let more_to_say = !detail.is_empty() || !fix.is_empty();
    let open = (*opened == Some(index) || live) && more_to_say;

    let (l, r) = (area.left + PAD, area.right - PAD);
    let x = l + 46.0;
    // The second button goes below the first one where there's no room beside it.
    let first = entry.cancel.is_some() || more_to_say;
    let below = first && entry.again.is_some() && r - l < 520.0;
    let columns = if below { 1 } else { first as usize + entry.again.is_some() as usize };
    let button_left = r - columns.max(1) as f32 * (SMALL.x + GAP) + GAP;
    let why = trouble.map_or("", |t| t.why.as_str());
    let why_wide = button_left - x - 40.0;
    let why_h = if why.is_empty() { 0.0 } else { kit::height(ui, why, body(13.0), why_wide) + 4.0 };
    let copy = if entry.blocks.is_some() { "Copy next" } else { "Copy license" };
    let copy_wide = kit::galley(ui.painter(), copy, semi(13.0), DIM).size().x + 16.0;
    let blocks = if entry.blocks.is_some() { license::places(ui.painter(), license, r - x, copy_wide) } else { Vec::new() };
    let license_h = match blocks.last() {
        _ if license.is_empty() => 0.0,
        Some(last) => last.bottom() + 10.0,
        None => 28.0,
    };
    let head = 60.0 + why_h.max(if below { SMALL.y + 8.0 } else { 0.0 }) + license_h;
    let whole = detail.is_empty();
    let fix_wide = if fix.is_empty() { 0.0 } else if whole { r - x } else { (r - x) * 0.36 };
    let box_left = if fix.is_empty() { x } else { x + fix_wide + 20.0 };
    let more = if open {
        let text = match (whole, live && most == BOX) {
            (true, _) => 0.0,
            // Among others it doesn't push them down line by line.
            (_, true) => BOX,
            _ => (kit::height(ui, &detail, mono(13.0), r - box_left - 28.0) + 22.0).clamp(44.0, most),
        };
        text.max(kit::height(ui, fix, body(14.0), fix_wide)) + 26.0 + PAD
    } else {
        0.0
    };
    let space = row(ui, area, head + more + GAP).translate(vec2(0.0, drop));
    let rect = Rect::from_min_max(space.min, space.max - vec2(0.0, GAP));
    if !ui.is_rect_visible(rect) {
        return None;
    }
    kit::tile(ui, rect, 0.0);

    let mid = rect.top() + 30.0;
    let picture = pos2(l + 16.0, mid);
    match entry.picture {
        Picture::App(a) => kit::icon(ui, picture, icons.get(&a.id), &a.name),
        Picture::Command => {
            ui.painter().rect_filled(Rect::from_center_size(picture, Vec2::splat(kit::ICON)), 8.0, kit::glass(0.10));
            line(ui, picture, Align2::CENTER_CENTER, ">_", mono(13.0), DIM, kit::ICON);
        }
        Picture::Step(glyph) => kit::part_icon(ui, picture, glyph),
    }

    // Right side: what can be done about it, or how it ended.
    let key = ("run", index, &entry.key);
    if let Some(can) = entry.cancel {
        if ui.push_id(key, |ui| small(ui, pos2(r, mid), "Cancel", Look::Glass, can)).inner.clicked() {
            wish = Some(Wish::Cancel);
        }
    } else if more_to_say && ui.push_id(key, |ui| small(ui, pos2(r, mid), if open { "Hide" } else if trouble.is_some() { "Details" } else { "Output" }, Look::Glass, true)).inner.clicked() {
        *opened = if open { None } else { Some(index) };
    }
    if let Some((text, free)) = entry.again {
        let at = if below { pos2(r, mid + SMALL.y + 8.0) } else { pos2(button_left + SMALL.x, mid) };
        if ui.push_id((key, "again"), |ui| small(ui, at, text, Look::Glass, free)).inner.clicked() {
            wish = Some(Wish::Again);
        }
    }
    let edge = if columns > 0 { button_left } else { r };
    let mark = pos2(if edge < r { edge - 24.0 } else { r - 12.0 }, mid);
    match entry.mark {
        Mark::Tick => kit::tick(ui.painter(), mark, ACCENT),
        Mark::Dash => kit::dash(ui.painter(), mark, DIM),
        Mark::Cross => kit::cross(ui.painter(), mark, DANGER),
        Mark::None => {}
    }

    // Left side: its name and how it's going. The dots fill what's left between the two.
    let wide = mark.x - 24.0 - x;
    let title = line(ui, pos2(x, mid - 10.0), Align2::LEFT_CENTER, name, body(15.0), if entry.quiet { DIM } else { TEXT }, if entry.busy.is_some() { wide * 0.55 } else { wide });
    let text = line(ui, pos2(x, mid + 11.0), Align2::LEFT_CENTER, &entry.said, body(13.0), entry.ink, wide);
    if !why.is_empty() {
        kit::words(ui, pos2(x, mid + 23.0), why, body(13.0), DIM, why_wide);
    }
    if !license.is_empty() {
        let y = rect.top() + head - license_h;
        let end = if let Some(taken) = &entry.blocks {
            if let Some(block) = license::show(ui, Id::unique(("blocks", index)), pos2(x, y - 2.0), &blocks, license, taken) {
                wish = Some(Wish::License(Some(block)));
            }
            blocks.last().map_or(pos2(x, y), |last| pos2(x + last.right(), y - 2.0 + last.center().y))
        } else {
            let number = line(ui, pos2(x, y + 6.0), Align2::LEFT_CENTER, license, mono(13.0), TEXT, r - x - copy_wide - 4.0);
            pos2(number.right() + 4.0 + copy_wide, y + 6.0)
        };
        if kit::link(ui, end, Id::unique(("copy-license", index)), copy, 1.0).0.clicked() {
            wish = Some(Wish::License(None));
        }
    }
    let dots = (area.full.center().x - 20.0).max(title.right() + 20.0).max(text.right() + 20.0);
    match entry.busy {
        Some(None) => kit::wave(ui, pos2(dots, mid), (edge - 20.0 - dots).max(0.0), index),
        Some(Some(p)) => kit::dots(ui, pos2(dots, mid), (edge - 20.0 - dots).max(0.0), p),
        None => {}
    }

    if open {
        let top = rect.top() + head + 2.0;
        if !fix.is_empty() {
            kit::label(ui, pos2(x, top), "What to do");
            kit::words(ui, pos2(x, top + 22.0), fix, body(14.0), TEXT, fix_wide);
        }
        if whole {
            return wish;
        }
        kit::label(ui, pos2(box_left, top), if trouble.is_some() { "Details" } else { "Output" });
        if kit::link(ui, pos2(r + 8.0, top + 8.0), Id::unique(("copy-row", index)), "Copy", 1.0).0.clicked() {
            let all = trouble.map(|t| format!("{name}\n{}\n", Trouble { detail: detail.clone(), ..t.clone() }.text())).unwrap_or_else(|| detail.clone());
            ui.ctx().copy_text(all);
            wish = Some(Wish::Copied);
        }
        let (rect, id) = (Rect::from_min_max(pos2(box_left, top + 24.0), pos2(r, rect.bottom() - PAD)), format!("detail-{index}"));
        if live { kit::live_box(ui, rect, &id, &mut detail) } else { kit::text_box(ui, rect, &id, &mut detail, false) }
    }
    wish
}
