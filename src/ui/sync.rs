//! Sync with the flash drive: a card in Maintenance that's only there while one is plugged in, and a
//! page that says what a sync would do before it does it.

use super::{
    App, Area, Check, Msg, Update, View, ctx_time,
    kit::{self, DANGER, DIM, Look, TEXT, body, line, semi},
    links::{progress_row, two_lines},
    pages::{PAD, Part, TOP, grid, heading, plural, row, scroll},
};
use crate::{
    book::Book,
    files::size_text,
    icons, logs,
    specs::Glyph,
    stats,
    steps::listed,
    sync::{self, Found, Item, Outcome, Plan, Side, Why},
    trouble::Trouble,
    update, when, win,
};
use egui::{Align2, Key, Rect, Ui, pos2, vec2};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// The key of the picture of PM Installer itself.
const PROGRAM: &str = "?program";

#[derive(Default)]
pub(super) struct Sync {
    /// The flash drive that's plugged in.
    pub found: Option<Found>,
    /// What it was called when the page opened. It may be pulled out by now.
    letter: String,
    page: Page,
    /// Which comparison is still wanted.
    turn: u32,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
enum Page {
    #[default]
    Closed,
    Comparing,
    /// The drive has this newer version, in this file.
    Newer(String, PathBuf),
    /// That's being copied.
    Updating,
    Ready(Box<Plan>),
    Going { groups: Vec<Group>, name: String, share: f32 },
}

/// Tiles under one heading.
struct Group {
    title: &'static str,
    tall: f32,
    tiles: Vec<Tile>,
}

enum Picture {
    /// By its key.
    Icon(String),
    Drawn(Glyph),
}

struct Tile {
    picture: Picture,
    name: String,
    said: String,
    bad: bool,
    pick: Option<Pick>,
}

/// Two answers, and what each is about.
struct Pick {
    /// Which item of the plan it's for.
    item: usize,
    names: [&'static str; 2],
    notes: [String; 2],
    /// What each means.
    from: [Side; 2],
}

/// How tall a tile's name and the line under it are.
const HEAD: f32 = 60.0;

/// The key of the picture of an app that this PC doesn't have.
fn icon_key(id: &str) -> String {
    format!("?drive {id}")
}

fn picture(item: &Item) -> Picture {
    match (item.app(), item.kind()) {
        (Some(id), _) if item.on(Side::Pc) => Picture::Icon(id.to_owned()),
        (Some(id), _) => Picture::Icon(icon_key(id)),
        (_, "command") => Picture::Drawn(Glyph::Prompt),
        (_, "shop") => Picture::Drawn(Glyph::Card),
        (_, "bookmark") => Picture::Drawn(Glyph::Bookmark),
        (_, "website") => Picture::Drawn(Glyph::Globe),
        (_, "wallpaper") => Picture::Drawn(Glyph::Picture),
        (_, "driver") => Picture::Drawn(Glyph::Processor),
        (_, "settings") => Picture::Drawn(Glyph::Sliders),
        _ => Picture::Drawn(Glyph::Folder),
    }
}

/// All of a plan, by what it needs from someone and where it goes. Once it's `going` there's nothing
/// left to pick, and everything is where it goes.
fn groups(plan: &Plan, going: bool) -> Vec<Group> {
    let tile = |item: &Item, said: String, pick| Tile { picture: picture(item), name: item.name.clone(), bad: item.trouble().is_some(), said: item.trouble().map_or(said, |why| format!("Left out, {why}")), pick };
    let of = |why: Why| plan.items.iter().enumerate().filter(move |(_, i)| if going { why == Why::Clear } else { i.why == why });
    let both = of(Why::Both).map(|(n, i)| {
        let pick = Pick { item: n, names: ["This PC", "Flash drive"], notes: Side::BOTH.map(|s| i.happened(s)), from: Side::BOTH };
        tile(i, String::new(), Some(pick))
    });
    let extra = of(Why::Extra).map(|(n, i)| {
        let size = i.size();
        let pick = Pick { item: n, names: ["Keep", "Delete"], notes: Default::default(), from: [Side::Drive, Side::Pc] };
        tile(i, if size > 0 { size_text(size) } else { String::new() }, Some(pick))
    });
    let mut all = vec![Group { title: "Changed on both. Pick the one that counts", tall: HEAD + 64.0, tiles: both.collect() }, Group { title: "Only on the flash drive", tall: HEAD + 44.0, tiles: extra.collect() }];
    for to in [Side::Drive, Side::Pc] {
        let mut tiles: Vec<Tile> = of(Why::Clear).filter(|(_, i)| i.from == Some(to.other())).map(|(_, i)| tile(i, i.said(), None)).collect();
        let plain = |picture, name: &str, said: String| Tile { picture, name: name.to_owned(), said, bad: false, pick: None };
        if let Some(program) = plan.program.as_ref().filter(|_| to == Side::Drive) {
            let said = program.was.as_ref().map_or("New".to_owned(), |v| format!("{v} to {}", update::VERSION));
            tiles.insert(0, plain(Picture::Icon(PROGRAM.into()), "PM Installer", said));
        }
        let logs = &plan.logs[to as usize];
        let said: Vec<String> = [(logs.new.len(), "new"), (logs.gone.len(), "to delete")].into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
        if !said.is_empty() {
            tiles.push(plain(Picture::Drawn(Glyph::Page), "Logs", said.join(", ")));
        }
        let lines = plan.installs[to as usize];
        if lines > 0 {
            tiles.push(plain(Picture::Drawn(Glyph::Table), "Install data", format!("{lines} new")));
        }
        all.push(Group { title: if to == Side::Drive { "To the flash drive" } else { "To this PC" }, tall: HEAD, tiles });
    }
    all.retain(|g| !g.tiles.is_empty());
    all
}

/// Everything that went wrong, as one message. `what` is what to call it, and `rest` goes behind the
/// names.
pub(super) fn together(mut all: Vec<(String, Trouble)>, what: &str, rest: &str, fix: &str) -> Option<Trouble> {
    if all.len() < 2 {
        return all.pop().map(|(_, why)| why);
    }
    let mut names: Vec<String> = Vec::new();
    for (name, _) in &all {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    let count = names.len();
    if count > 5 {
        names.truncate(4);
        names.push(format!("{} more", count - 4));
    }
    let detail = all.iter().map(|(name, why)| format!("{name}: {}", why.text())).collect::<Vec<_>>().join("\n\n");
    Some(Trouble { detail, ..Trouble::new(what, format!("{}.{rest}", listed(&names)), fix) })
}

impl App {
    /// Looks for a flash drive with PM Installer on it. Windows says when one is plugged in.
    pub fn look_for_drive(&mut self) {
        // Tests bring their own.
        if cfg!(test) {
            return;
        }
        let ours = self.folders.clone();
        self.spawn(move |send| send(Msg::Drive(sync::find_drive(&ours))));
    }

    pub(super) fn drive_found(&mut self, found: Option<Found>) {
        let root = |f: &Option<Found>| f.as_ref().map(|f| f.root.clone());
        let gone = self.sync.found.is_some() && root(&found) != root(&self.sync.found);
        self.sync.found = found;
        if gone && self.view == View::Sync && !self.syncing() {
            self.sync.page = Page::Closed;
            self.back(View::Maintenance);
            self.say("The flash drive was unplugged");
        }
    }

    pub(super) fn syncing(&self) -> bool {
        matches!(self.sync.page, Page::Going { .. } | Page::Updating)
    }

    /// How much of the sync is done, while there's one.
    pub(super) fn synced_share(&self) -> Option<f32> {
        if let Page::Going { share, .. } = &self.sync.page { Some(*share) } else { None }
    }

    pub(super) fn stop_sync(&self) {
        self.sync.stop.store(true, Ordering::Relaxed);
    }

    pub(super) fn sync_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let Some(found) = &self.sync.found else { return };
        let text = found.last.as_ref().map_or("Not synced yet".to_owned(), |date| format!("Last synced on {}", when::day_first(date)));
        let title = format!("Flash drive {}", found.letter());
        if Part::new(ui, area, drop, title.trim(), &text, None, 0.0, 1).button(ui, "Sync", Look::Glass, true) {
            self.open_sync();
        }
    }

    pub(super) fn open_sync(&mut self) {
        let Some(found) = &self.sync.found else { return };
        let letter = found.letter();
        if self.wait() || self.save_first() {
            return;
        }
        self.sync.letter = letter;
        self.sync.page = Page::Closed;
        self.go(View::Sync);
    }

    /// Whether an edit page has something that isn't saved. A sync could change the very same thing.
    fn save_first(&mut self) -> bool {
        let what = if self.unsaved() {
            self.edit_app.as_ref().map_or("the app", |e| e.called()).to_owned()
        } else if let Some(name) = self.unsaved_command() {
            if name.is_empty() { "the command".to_owned() } else { name.to_owned() }
        } else if self.unsaved_shop() {
            "the shop details".to_owned()
        } else if self.unsaved_bookmarks() {
            "the bookmarks".to_owned()
        } else if self.unsaved_walls() {
            "the wallpapers".to_owned()
        } else {
            return false;
        };
        self.say(format!("Save or cancel {what} first"));
        true
    }

    fn compare(&mut self) {
        let Some(found) = self.sync.found.clone() else { return self.back(View::Maintenance) };
        self.sync.page = Page::Comparing;
        self.sync.turn += 1;
        let (turn, ours, book) = (self.sync.turn, self.folders.clone(), self.book.clone());
        self.spawn(move |send| {
            // A test is no PM Installer, and one belongs on every drive.
            let exe = std::env::current_exe().ok().filter(|_| !cfg!(test));
            send(Msg::Compared(turn, sync::look(&ours, &book, &found.root, exe.as_deref())));
        });
    }

    pub(super) fn compared(&mut self, turn: u32, result: Result<sync::Look, Trouble>) {
        if turn != self.sync.turn || !matches!(self.sync.page, Page::Comparing) {
            return;
        }
        self.opened = ctx_time(&self.ctx);
        match result {
            Ok(sync::Look::Newer(version, exe)) => self.sync.page = Page::Newer(version, exe),
            Ok(sync::Look::Plan(plan)) => {
                self.read_sync_icons(&plan);
                self.sync.page = Page::Ready(plan);
            }
            Err(why) => {
                self.sync.page = Page::Closed;
                self.back(View::Maintenance);
                self.complain(why);
            }
        }
    }

    /// The pictures this PC doesn't have yet. They're only read, never renewed.
    fn read_sync_icons(&self, plan: &Plan) {
        let mut wanted: Vec<(String, PathBuf)> = Vec::new();
        for (item, id) in plan.items.iter().filter(|i| !i.on(Side::Pc)).filter_map(|i| Some((i, i.app()?))) {
            #[cfg(feature = "dev")]
            if crate::demo::on()
                && let Some(file) = crate::demo::icon_file(id)
            {
                wanted.push((icon_key(id), file));
                continue;
            }
            wanted.extend(plan.icon(item).map(|file| (icon_key(id), file)));
        }
        wanted.extend(std::env::current_exe().ok().filter(|_| plan.program.is_some()).map(|exe| (PROGRAM.to_owned(), exe)));
        let (side, scratch) = (self.icon_side, self.folders.work.clone());
        if side > 0 && !wanted.is_empty() {
            self.spawn(move |send| wanted.into_iter().for_each(|(key, file)| send(Msg::Icon(key, side, icons::read(&file, side, &scratch)))));
        }
    }

    /// Copies the newer PM Installer from the drive, and opens it in place of this one.
    fn take_newer(&mut self, version: String, from: PathBuf) {
        match self.update {
            Update::Ready(_) => return self.restart_into_update(),
            // It would write to the same file.
            Update::Checking | Update::Loading(..) => return self.say("Wait until the update is downloaded"),
            _ => {}
        }
        self.sync.page = Page::Updating;
        self.spawn(move |send| {
            let exe = std::env::current_exe().map_err(|e| Trouble::io("Couldn't find PM Installer's own file", &e));
            send(Msg::Taken(exe.and_then(|exe| update::take(&from, &exe)).map(|()| version)));
        });
    }

    pub(super) fn taken(&mut self, result: Result<String, Trouble>) {
        self.sync.page = Page::Closed;
        self.back(View::Maintenance);
        match result {
            Ok(version) => {
                self.update = Update::Ready(version);
                self.restart_into_update();
            }
            Err(why) => self.complain(why),
        }
    }

    fn start_sync(&mut self) {
        if self.wait() || self.save_first() {
            return;
        }
        let Page::Ready(plan) = std::mem::take(&mut self.sync.page) else { return };
        let stop: Arc<AtomicBool> = Arc::default();
        self.sync.stop = stop.clone();
        self.sync.page = Page::Going { groups: groups(&plan, true), name: String::new(), share: 0.0 };
        self.spawn(move |send| {
            win::stay_awake(true);
            let (mut last, mut at) = (Instant::now(), String::new());
            let out = plan.run(&mut |name, share| {
                if name != at || last.elapsed() > Duration::from_millis(100) {
                    last = Instant::now();
                    name.clone_into(&mut at);
                    send(Msg::Syncing(at.clone(), share));
                }
                !stop.load(Ordering::Relaxed)
            });
            win::stay_awake(false);
            send(Msg::Synced(Box::new(out)));
        });
    }

    pub(super) fn sync_step(&mut self, now: String, done: f32) {
        if let Page::Going { name, share, .. } = &mut self.sync.page {
            (*name, *share) = (now, done);
        }
    }

    pub(super) fn synced(&mut self, out: Outcome) {
        self.sync.page = Page::Closed;
        if let Some(book) = out.book {
            self.take_book(book);
        }
        let folders = self.folders.clone();
        self.spawn(move |send| {
            send(Msg::Records(stats::count(&folders)));
            send(Msg::Logs(logs::list(&folders, false)));
        });
        if out.stopped {
            // The page compares again, and shows what's left.
            return self.say("Cancelled. What was copied stays");
        }
        self.look_for_drive();
        if self.view == View::Sync {
            self.back(View::Maintenance);
        }
        let what = format!("{} weren't synced", plural(out.left_out.len(), "thing"));
        match out.trouble.or_else(|| together(out.left_out, &what, " The rest is the same on both sides now.", "Look at the details, put it right and sync again.")) {
            Some(why) => self.complain(why),
            None => {
                if let Some(found) = &mut self.sync.found {
                    found.last = Some(win::now().0);
                }
                self.say("Both sides are the same now");
            }
        }
    }

    /// The list as a sync left it. Pages that were opened with the old one start over.
    fn take_book(&mut self, book: Book) {
        self.book = book;
        self.estimate = None;
        let known: Vec<String> = self.book.apps.iter().map(|a| format!("a:{}", a.id)).chain(self.book.commands.iter().map(|c| format!("c:{}", c.id))).collect();
        self.ticked.retain(|t| known.contains(t));
        (self.edit_app, self.edit_command, self.edit_shop, self.edit_bookmarks) = (None, None, None, None);
        (self.updates, self.shelf, self.edit_walls) = (None, None, None);
        if matches!(self.check, Check::Over(_)) {
            (self.check, self.unseen) = (Check::Never, false);
        }
        self.icons.retain(|key, _| !key.starts_with("?drive "));
        self.read_icons(self.book.apps.iter().map(|a| self.icon_file(a)).collect());
    }

    /// What was compared may not be true any more once someone was on another page.
    pub(super) fn forget_plan(&mut self) {
        if self.view != View::Sync && !self.syncing() {
            self.sync.page = Page::Closed;
        }
    }

    pub(super) fn sync_page(&mut self, ui: &mut Ui, area: Area) {
        let back = heading(ui, area, format!("Sync with {}", self.sync.letter).trim_end()) || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        if matches!(self.sync.page, Page::Closed) {
            self.compare();
        }
        let centre = area.full.center();
        let mid = pos2(centre.x, area.foot + kit::PILL_H / 2.0);
        let opened = self.opened;
        let (mut go, mut stop, mut picked) = (false, false, None);
        match &self.sync.page {
            Page::Closed => {}
            Page::Comparing | Page::Updating => {
                let said = if matches!(self.sync.page, Page::Updating) { "Copying the new version" } else { "Comparing" };
                line(ui, centre - vec2(0.0, 14.0), Align2::CENTER_CENTER, said, body(15.0), DIM, 440.0);
                kit::wave(ui, centre + vec2(-99.0, 16.0), 198.0, 0);
            }
            Page::Newer(version, _) => {
                let said = format!("The flash drive has version {version} of PM Installer, this PC has {}", update::VERSION);
                line(ui, centre, Align2::CENTER_CENTER, &said, body(15.0), TEXT, area.right - area.left);
                go = kit::spread(ui, area.left, area.right, area.foot, &[("Update now", Look::Primary, true)])[0];
            }
            Page::Ready(plan) if plan.empty() && !plan.quiet => _ = line(ui, centre, Align2::CENTER_CENTER, "Both sides are the same", body(15.0), DIM, 440.0),
            Page::Ready(plan) => {
                let groups = groups(plan, false);
                if groups.is_empty() {
                    line(ui, centre, Align2::CENTER_CENTER, "Only the usual install times are new", body(15.0), DIM, 440.0);
                }
                let chosen = |item: usize| plan.items[item].from;
                scroll(ui, area, "sync", TOP, area.foot - 12.0, |ui| picked = self.sync_tiles(ui, area, &groups, opened, &chosen));
                let (new, gone) = plan.weight();
                let said: Vec<String> = [(new, "to copy"), (gone, "to delete")].into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{} {what}", size_text(n))).collect();
                line(ui, mid, Align2::CENTER_CENTER, &said.join(", "), body(14.0), DIM, area.right - area.left - 440.0);
                go = kit::spread(ui, area.left, area.right, area.foot, &[("Sync", Look::Primary, plan.decided())])[0];
            }
            Page::Going { groups, name, share } => {
                scroll(ui, area, "sync", TOP, area.foot - 12.0, |ui| _ = self.sync_tiles(ui, area, groups, opened, &|_| None));
                stop = progress_row(ui, area, name, Some(*share), self.sync.stop.load(Ordering::Relaxed));
            }
        }
        if let (Some((item, from)), Page::Ready(plan)) = (picked, &mut self.sync.page) {
            plan.items[item].from = Some(from);
        }
        if stop {
            self.stop_sync();
        } else if go {
            match &self.sync.page {
                Page::Newer(version, exe) => self.take_newer(version.clone(), exe.clone()),
                _ => self.start_sync(),
            }
        } else if back && self.syncing() {
            self.say("Wait until the sync is over");
        } else if back {
            self.sync.page = Page::Closed;
            self.back(View::Maintenance);
        }
    }

    /// Draws them, and returns the answer that was just picked.
    fn sync_tiles(&self, ui: &mut Ui, area: Area, groups: &[Group], opened: f64, chosen: &dyn Fn(usize) -> Option<Side>) -> Option<(usize, Side)> {
        let mut picked = None;
        for (n, group) in groups.iter().enumerate() {
            let head = row(ui, area, if n == 0 { 28.0 } else { 42.0 });
            line(ui, pos2(area.left, head.bottom() - 18.0), Align2::LEFT_CENTER, group.title, semi(14.0), DIM, area.right - area.left);
            grid(ui, area, group.tiles.len(), group.tall, opened, |ui, i, rect| {
                let tile = &group.tiles[i];
                kit::tile(ui, rect, 0.0);
                let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD));
                let at = pos2(rect.left() + PAD + 16.0, head.center().y);
                match &tile.picture {
                    Picture::Icon(key) => kit::icon(ui, at, self.icons.get(key), &tile.name),
                    Picture::Drawn(glyph) => kit::part_icon(ui, at, *glyph),
                }
                two_lines(ui, head, rect.left() + 62.0, rect.right() - PAD, &tile.name, &tile.said, if tile.bad { DANGER } else { DIM });
                let Some(pick) = &tile.pick else { return };
                let bar = Rect::from_min_size(pos2(rect.left() + PAD, head.bottom()), vec2(rect.width() - 2.0 * PAD, 32.0));
                let now = chosen(pick.item).and_then(|from| pick.from.iter().position(|f| *f == from));
                if let Some(side) = kit::choice(ui, bar, &format!("{} {}", group.title, pick.item), &pick.names, now.unwrap_or(usize::MAX)) {
                    picked = Some((pick.item, pick.from[side]));
                }
                for (note, x) in pick.notes.iter().zip([0.25, 0.75]) {
                    line(ui, pos2(bar.left() + bar.width() * x, bar.bottom() + 14.0), Align2::CENTER_CENTER, note, body(12.0), DIM, bar.width() / 2.0 - 8.0);
                }
            });
        }
        picked
    }
}

/// For tests, and pictures of the page.
#[cfg(feature = "dev")]
impl App {
    /// Puts a comparison on the page. With a name and a share it's halfway through the sync.
    pub(super) fn show_sync(&mut self, look: sync::Look, going: Option<(&str, f32)>) {
        self.view = View::Sync;
        self.sync.letter = "E:".into();
        self.sync.page = Page::Comparing;
        self.compared(self.sync.turn, Ok(look));
        if let (Some((name, share)), Page::Ready(plan)) = (going, &mut self.sync.page) {
            plan.items.iter_mut().filter(|i| i.from.is_none()).for_each(|i| i.from = Some(Side::Drive));
            self.sync.page = Page::Going { groups: groups(plan, true), name: name.into(), share };
        }
    }

    #[cfg(test)]
    pub(super) fn plan(&self) -> Option<&Plan> {
        if let Page::Ready(plan) = &self.sync.page { Some(plan) } else { None }
    }
}
