//! Newer installers from their download links: for one app on its own page, and for all of them on
//! a page under Maintenance. Nothing is installed here, only what's stored gets replaced.

use super::{
    App, Area, Dialog, Msg, View,
    kit::{self, DANGER, DIM, Look, TEXT, body, line},
    pages::{PAD, Part, TOP, grid, heading, plural, scroll},
    starters::Shelf,
};
use crate::{
    book,
    files::size_text,
    source::{self, Got, Have, Offer, Step},
    tasks::{self, Updated},
    trouble::Trouble,
    zips,
};
use egui::{Align2, Id, Key, Pos2, Rect, Ui, pos2};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// What a download has to say.
pub(super) enum Fetch {
    Step(Step),
    /// Any of these could be it.
    Several(Vec<Offer>),
    /// For an app that isn't on the list yet.
    Got(Got),
    /// Nothing newer, or something newer. Each has the app as it was on the list when this began,
    /// and as it is now.
    Same(book::App, book::App),
    New(book::App, book::App),
    /// A ready-made app that's on the drive now.
    Added(book::App),
    Failed(Trouble),
}

pub(super) enum Row {
    Idle,
    Waiting,
    Going(Step),
    New,
    Same,
    Failed(Trouble),
}

impl Row {
    pub fn busy(&self) -> bool {
        matches!(self, Row::Waiting | Row::Going(_))
    }

    pub fn failed(&self) -> bool {
        matches!(self, Row::Failed(_))
    }
}

/// How much of a round is done. The one that's going on counts for as much as it has done.
pub(super) fn share_of<'a>(mut rows: impl Iterator<Item = &'a Row>, (done, all): (usize, usize)) -> f32 {
    let part = rows.find_map(|r| if let Row::Going(step) = r { words(*step).1 } else { None }).unwrap_or(0.0);
    (done as f32 + part * 0.95) / all.max(1) as f32
}

/// The page with every app that has a link.
pub(super) struct Updates {
    pub rows: Vec<(String, Row)>,
    /// How many are done, and of how many.
    pub round: (usize, usize),
    pub stop: Arc<AtomicBool>,
}

impl Updates {
    pub fn busy(&self) -> bool {
        self.rows.iter().any(|(_, r)| r.busy())
    }

    pub fn failed(&self) -> bool {
        self.rows.iter().any(|(_, r)| r.failed())
    }
}

/// Passes on how far it is ten times a second, and whether to go on.
pub(super) fn teller<'a>(send: &'a dyn Fn(Msg), stop: &'a Arc<AtomicBool>, id: &'a str) -> impl FnMut(Step) -> bool + 'a {
    let mut last = None;
    move |step| {
        let kind = std::mem::discriminant(&step);
        if last.is_none_or(|(k, at): (_, Instant)| k != kind || at.elapsed().as_millis() > 100) {
            last = Some((kind, Instant::now()));
            send(Msg::Fetch(stop.clone(), id.to_owned(), Fetch::Step(step)));
        }
        !stop.load(Ordering::Relaxed)
    }
}

/// A step in words, and its share if that's known.
pub(super) fn words(step: Step) -> (String, Option<f32>) {
    match step {
        Step::Looking => ("Looking for the newest version".into(), None),
        Step::Loading(got, 0) => (format!("Downloading, {} so far", size_text(got)), None),
        Step::Loading(got, total) => {
            let share = (got as f32 / total as f32).min(1.0);
            (format!("Downloading {:.0}% of {}", share * 100.0, size_text(total)), Some(share))
        }
        Step::Storing(share) => (format!("Copying {:.0}%", share * 100.0), Some(share)),
    }
}

/// The bottom row while something is on its way: Cancel, and how far it is. True once it's cancelled.
pub(super) fn progress_row(ui: &Ui, area: Area, said: &str, share: Option<f32>, stopping: bool) -> bool {
    let (l, r) = (area.left, area.right);
    let cancel = kit::spread(ui, l, r, area.foot, &[("Cancel", Look::Glass, !stopping)])[0];
    let mid = area.foot + kit::PILL_H / 2.0;
    let text = line(ui, pos2(r, mid), Align2::RIGHT_CENTER, said, body(14.0), TEXT, r - l - 300.0);
    let (from, end) = (l + 184.0, if said.is_empty() { r } else { text.left() - 20.0 });
    match share {
        Some(share) => kit::dots(ui, pos2(from, mid), end - from, share),
        None => kit::wave(ui, pos2(from, mid), end - from, 0),
    }
    cancel
}

impl App {
    /// Gets the newest installer for the app on the edit page. One that's on the list has it from
    /// then on, a new one once it's saved.
    pub(super) fn download(&mut self, chosen: Option<Offer>) {
        if self.wait() {
            return;
        }
        let Some(edit) = &mut self.edit_app else { return };
        let link = edit.app.link.trim().to_owned();
        if let Err(why) = source::read(&link) {
            return self.complain(why);
        }
        let stop = Arc::<AtomicBool>::default();
        (edit.step, edit.stop) = (Some(Step::Looking), stop.clone());
        if !edit.new {
            let Some(mut app) = self.book.apps.iter().find(|a| a.id == edit.app.id).cloned() else { return };
            if app.link != link {
                app.link = link;
                app.mark.clear();
            }
            return self.update_apps(vec![app], chosen, stop);
        }
        let work = self.folders.work.clone();
        self.spawn(move |send| {
            let what = match source::fetch(&link, chosen, &Have::default(), &work, &mut teller(send, &stop, "")) {
                Ok(source::Fetched::New(got)) => Fetch::Got(got),
                Ok(source::Fetched::Several(all)) => Fetch::Several(all),
                Ok(source::Fetched::Same { .. }) => Fetch::Failed(source::stopped()),
                Err(why) => Fetch::Failed(why),
            };
            send(Msg::Fetch(stop.clone(), String::new(), what));
        });
    }

    fn update_apps(&self, apps: Vec<book::App>, mut chosen: Option<Offer>, stop: Arc<AtomicBool>) {
        let folders = self.folders.clone();
        let were: Vec<book::App> = apps.iter().map(|a| self.book.apps.iter().find(|b| b.id == a.id).unwrap_or(a).clone()).collect();
        self.spawn(move |send| {
            for (was, app) in were.into_iter().zip(apps) {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let id = app.id.clone();
                let what = match tasks::update(&folders, app, chosen.take(), &mut teller(send, &stop, &id)) {
                    Ok(Updated::Same(app)) => Fetch::Same(was, app),
                    Ok(Updated::New(app)) => Fetch::New(was, app),
                    Ok(Updated::Several(all)) => Fetch::Several(all),
                    Err(why) => Fetch::Failed(why),
                };
                send(Msg::Fetch(stop.clone(), id, what));
            }
        });
    }

    /// The list has to match what's on the drive, whatever page is open by now. So does the edit
    /// page if it's about this app. Both may have been changed since the update began.
    fn updated(&mut self, token: &Arc<AtomicBool>, was: &book::App, new: &book::App, newer: bool) {
        if let Some(old) = self.book.apps.iter().find(|a| a.id == new.id) {
            let mut app = old.clone();
            app.take_over(was, new);
            if app != *old {
                self.put(app);
            }
        }
        let Some(edit) = self.edit_app.as_mut().filter(|e| !e.new && e.app.id == new.id) else { return };
        // Another file that was picked there only goes if the update was asked for on that page.
        let picked = edit.source.is_some();
        if picked && !Arc::ptr_eq(&edit.stop, token) {
            return;
        }
        if !newer {
            if edit.app.link.trim() == new.link {
                (edit.app.link, edit.app.version, edit.app.mark) = (new.link.clone(), new.version.clone(), new.mark.clone());
            }
            return;
        }
        edit.app.take_over(was, new);
        if picked {
            (edit.app.args, edit.app.silent, edit.app.portable, edit.app.from_drive) = (new.args.clone(), new.silent, new.portable, new.from_drive);
        }
        (edit.source, edit.got, edit.ico, edit.programs) = (None, None, None, Vec::new());
        edit.folder.taken_in();
        self.list_programs();
    }

    pub(super) fn fetched(&mut self, token: Arc<AtomicBool>, id: String, what: Fetch) {
        if let Fetch::Same(was, app) | Fetch::New(was, app) = &what {
            self.updated(&token, was, app, matches!(what, Fetch::New(..)));
        }
        if let Fetch::Added(app) = &what {
            self.put(app.clone());
        }
        if self.shelf.as_ref().is_some_and(|s| Arc::ptr_eq(&s.stop, &token)) {
            return self.starter_fetched(&id, what);
        }
        let (stopped, here) = (token.load(Ordering::Relaxed), self.editing());
        if let Some(edit) = self.edit_app.as_mut().filter(|e| Arc::ptr_eq(&e.stop, &token)) {
            edit.step = None;
            match what {
                Fetch::Step(step) => edit.step = Some(step),
                Fetch::Several(all) => {
                    edit.offers = all;
                    if here {
                        self.turn(View::Download);
                    }
                }
                Fetch::Got(got) => self.take(got.file.clone(), Some(got)),
                Fetch::Same(_, app) => {
                    let which = if here { app.version } else { app.name };
                    self.say(if which.is_empty() { "Already the newest".to_owned() } else { format!("{which} is already the newest") });
                }
                Fetch::New(_, app) => self.say(if app.version.is_empty() { format!("{} updated", app.name) } else { format!("{} updated to {}", app.name, app.version) }),
                Fetch::Added(_) => {}
                Fetch::Failed(_) if stopped => edit.stop = Arc::default(),
                Fetch::Failed(why) => self.complain(why),
            }
            // Files that were changed by hand are still there.
            if self.edit_app.as_ref().is_some_and(|e| e.step.is_none() && e.source.is_none()) {
                self.look_at_folder();
            }
            return;
        }
        let Some(updates) = self.updates.as_mut().filter(|u| Arc::ptr_eq(&u.stop, &token)) else { return };
        let Some(row) = updates.rows.iter_mut().find(|(i, _)| *i == id) else { return };
        if !matches!(what, Fetch::Step(_)) {
            updates.round.0 += 1;
        }
        row.1 = match what {
            Fetch::Step(step) => Row::Going(step),
            Fetch::New(..) | Fetch::Added(_) => Row::New,
            Fetch::Same(..) | Fetch::Got(_) => Row::Same,
            Fetch::Failed(_) if stopped => Row::Idle,
            Fetch::Failed(why) => Row::Failed(why),
            Fetch::Several(all) => {
                let file = self.book.apps.iter().find(|a| a.id == id).map(|a| a.file.clone()).unwrap_or_default();
                let version = all.first().map(|o| o.version.clone()).unwrap_or_default();
                Row::Failed(Trouble::new("Its file has another name now", format!("Nothing in version {version} is named like {file}, so it isn't clear which file belongs here."), "Edit the app, press Update there and pick the file.").fact("Files there", all.iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(", ")))
            }
        };
        if stopped {
            updates.rows.iter_mut().filter(|(_, r)| matches!(r, Row::Waiting)).for_each(|(_, r)| *r = Row::Idle);
        }
        if updates.busy() {
            return;
        }
        if updates.round.1 > 1 {
            // What needs attention comes first.
            updates.rows.sort_by_key(|(_, r)| !r.failed());
        }
        // Without its page, only what went wrong is still worth a look.
        if self.view != View::Updates && !updates.failed() {
            let new = updates.rows.iter().filter(|(_, r)| matches!(r, Row::New)).count();
            self.updates = None;
            self.say(if new == 0 { "No app has a newer version".to_owned() } else { format!("{} updated", plural(new, "app")) });
        }
    }

    /// Ends the download on the edit page. Copying to the drive finishes the block it's on first.
    pub(super) fn stop_download(&mut self) {
        let Some(edit) = &mut self.edit_app else { return };
        edit.stop.store(true, Ordering::Relaxed);
        if !matches!(edit.step, Some(Step::Storing(_))) {
            (edit.step, edit.stop) = (None, Arc::default());
        }
    }

    fn stop_updates(&mut self) {
        let Some(updates) = &mut self.updates else { return };
        updates.stop.store(true, Ordering::Relaxed);
        let storing = |r: &Row| matches!(r, Row::Going(Step::Storing(_)));
        updates.rows.iter_mut().filter(|(_, r)| r.busy() && !storing(r)).for_each(|(_, r)| *r = Row::Idle);
        if !updates.busy() {
            updates.stop = Arc::default();
        }
    }

    /// Something is being downloaded or put on a drive.
    pub(super) fn fetching(&self) -> bool {
        self.syncing() || self.edit_app.as_ref().is_some_and(|e| e.step.is_some()) || self.updates.as_ref().is_some_and(Updates::busy) || self.shelf.as_ref().is_some_and(Shelf::busy) || self.drivers.job.is_some() || self.cleanup.job.is_some() || self.checkup.job.as_ref().is_some_and(|j| j.step.is_some())
    }

    /// Before the app closes: an installer that's being swapped in right now has to end up in the
    /// list as well, and a download has to take its files with it.
    pub(super) fn wind_down(&mut self) {
        let stops = [self.edit_app.as_ref().map(|e| &e.stop), self.updates.as_ref().map(|u| &u.stop), self.shelf.as_ref().map(|s| &s.stop), Some(&self.drivers.stop), Some(&self.cleanup.stop), self.checkup.job.as_ref().map(|j| &j.stop)];
        stops.into_iter().flatten().for_each(|stop| stop.store(true, Ordering::Relaxed));
        self.checkup.hands.stop();
        self.stop_sync();
        let begun = Instant::now();
        while (self.fetching() || self.switching()) && begun.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(10));
            self.receive();
        }
    }

    /// The files in the zip on the edit page. Without them there's only no way to pick another one.
    pub(super) fn list_programs(&self) {
        if let Some(zip) = self.edit_app.as_ref().and_then(|e| e.zip(&self.folders)) {
            self.spawn(move |send| {
                if let Ok(list) = zips::programs(&zip) {
                    send(Msg::Programs(zip, list));
                }
            });
        }
    }

    // ───────────────────────────────────────────────────────── pages

    /// The files of a release, when only a person can tell which one it is.
    pub(super) fn download_page(&mut self, ui: &mut Ui, area: Area) {
        let Some(edit) = &self.edit_app else { return self.back(View::Apps) };
        let back = heading(ui, area, "File to download");
        let opened = self.opened;
        let mut picked = None;
        scroll(ui, area, "download", TOP, area.foot + kit::PILL_H, |ui| {
            grid(ui, area, edit.offers.len(), 60.0, opened, |ui, i, rect| {
                let offer = &edit.offers[i];
                let (r, h) = kit::touch(ui, Id::unique(("offer", &offer.url)), rect, &offer.name, true);
                kit::tile(ui, rect, h);
                two_lines(ui, rect, rect.left() + PAD, rect.right() - PAD, &offer.name, &if offer.size > 0 { size_text(offer.size) } else { String::new() }, DIM);
                if r.clicked() {
                    picked = Some(offer.clone());
                }
            });
        });
        if picked.is_some() && self.wait() {
            return;
        }
        if picked.is_some() || back || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            if let Some(edit) = &mut self.edit_app {
                edit.offers = Vec::new();
            }
            self.turn(View::EditApp);
        }
        if picked.is_some() {
            self.download(picked);
        }
    }

    pub(super) fn updates_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let linked = self.book.apps.iter().filter(|a| !a.link.is_empty()).count();
        if linked == 0 {
            return;
        }
        let text = format!("{} a download link", if linked == 1 { "1 app has".to_owned() } else { format!("{} have", plural(linked, "app")) });
        if Part::new(ui, area, drop, "App updates", &text, None, 0.0, 1).button(ui, "Open", Look::Glass, true) {
            self.open_updates();
        }
    }

    pub(super) fn open_updates(&mut self) {
        let linked: Vec<&String> = self.book.apps.iter().filter(|a| !a.link.is_empty()).map(|a| &a.id).collect();
        // One that was left while it was going on is still there. Links may have come and gone since.
        let old = self.updates.take().filter(|u| u.busy() || u.failed());
        let mut updates = old.unwrap_or_else(|| Updates { rows: Vec::new(), round: (0, 0), stop: Arc::default() });
        updates.rows.retain(|(id, row)| row.busy() || linked.contains(&id));
        for id in linked {
            if !updates.rows.iter().any(|(i, _)| i == id) {
                updates.rows.push((id.clone(), Row::Idle));
            }
        }
        self.updates = Some(updates);
        self.go(View::Updates);
    }

    /// Updates one app on that page, or all of them.
    pub(super) fn update_linked(&mut self, only: Option<String>) {
        if self.wait() {
            return;
        }
        let Some(updates) = &mut self.updates else { return };
        let mut apps = Vec::new();
        for (id, row) in updates.rows.iter_mut().filter(|(id, _)| only.as_ref().is_none_or(|o| o == id)) {
            if let Some(app) = self.book.apps.iter().find(|a| a.id == *id) {
                apps.push(app.clone());
                *row = Row::Waiting;
            }
        }
        updates.round = (0, apps.len());
        updates.stop = Arc::default();
        let stop = updates.stop.clone();
        self.update_apps(apps, None, stop);
    }

    pub(super) fn updates_page(&mut self, ui: &mut Ui, area: Area) {
        let Some(updates) = &self.updates else { return self.back(View::Maintenance) };
        let (opened, busy) = (self.opened, updates.busy());
        let back = heading(ui, area, "App updates") || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        let (mut why, mut one) = (None, None);
        scroll(ui, area, "updates", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, updates.rows.len(), 60.0, opened, |ui, i, rect| {
                let (id, row) = &updates.rows[i];
                let Some(app) = self.book.apps.iter().find(|a| a.id == *id) else { return };
                kit::tile(ui, rect, 0.0);
                kit::icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), self.icons.get(id), &app.name);
                let version = app.version.as_str();
                let (said, ink, button) = match row {
                    Row::Idle if version.is_empty() => (String::new(), DIM, "Update"),
                    Row::Idle => (format!("Version {version}"), DIM, "Update"),
                    Row::Waiting => ("Waiting for its turn".into(), DIM, ""),
                    Row::Going(step) => (words(*step).0, TEXT, ""),
                    Row::New if version.is_empty() => ("Updated".into(), TEXT, ""),
                    Row::New => (format!("Updated to {version}"), TEXT, ""),
                    Row::Same if version.is_empty() => ("Already the newest".into(), DIM, ""),
                    Row::Same => (format!("{version} is the newest"), DIM, ""),
                    Row::Failed(t) => (t.what.clone(), DANGER, "Details"),
                };
                let mut right = rect.right() - PAD;
                if !button.is_empty() && !(busy && button == "Update") {
                    let (r, edge) = kit::link(ui, pos2(right + 8.0, rect.center().y), Id::unique(("update", id)), button, 1.0);
                    right = edge - 4.0;
                    if r.clicked() {
                        match row {
                            Row::Failed(t) => why = Some(t.clone()),
                            _ => one = Some(id.clone()),
                        }
                    }
                }
                two_lines(ui, rect, rect.left() + 62.0, right, &app.name, &said, ink);
            });
        });
        let (done, all) = updates.round;
        if busy {
            let said = if all > 1 { format!("{done} of {all} done") } else { String::new() };
            let share = share_of(updates.rows.iter().map(|(_, r)| r), updates.round);
            if progress_row(ui, area, &said, Some(share), updates.stop.load(Ordering::Relaxed)) {
                self.stop_updates();
            } else if back {
                self.back(View::Maintenance);
            }
            return;
        }
        if all > 1 && done == all {
            let count = |is: fn(&Row) -> bool| updates.rows.iter().filter(|(_, r)| is(r)).count();
            let (new, failed) = (count(|r| matches!(r, Row::New)), count(Row::failed));
            let said = match (new, failed) {
                (0, 0) => "Nothing newer".to_owned(),
                (0, f) => format!("{f} failed"),
                (n, 0) => format!("{n} updated"),
                (n, f) => format!("{n} updated, {f} failed"),
            };
            line(ui, pos2(area.full.center().x, area.foot + kit::PILL_H / 2.0), Align2::CENTER_CENTER, &said, body(14.0), DIM, area.right - area.left - 440.0);
        }
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[("Update all", Look::Primary, true)]);
        if let Some(why) = why {
            self.dialog = Some(Dialog::Trouble(why));
        } else if clicked[0] || one.is_some() {
            self.update_linked(one);
        } else if back {
            self.updates = None;
            self.back(View::Maintenance);
        }
    }
}

/// A tile's name, and what there is to say about it.
pub(super) fn two_lines(ui: &Ui, tile: Rect, left: f32, right: f32, name: &str, about: &str, ink: egui::Color32) {
    let wide = |text: &str, size: f32| kit::galley(ui.painter(), text, body(size), ink).size().x;
    // A short name leaves room for a second line below it.
    if tile.height() >= 60.0 && wide(about, 13.0) > right - left && wide(name, 14.0) <= right - left {
        let size = if wide(name, 15.0) <= right - left { 15.0 } else { 14.0 };
        // A unit stays with its number.
        let kept = about.rsplit_once(' ').filter(|(_, last)| last.len() < 3).map(|(rest, last)| format!("{rest}\u{a0}{last}"));
        line(ui, pos2(left, tile.center().y - 17.0), Align2::LEFT_CENTER, name, body(size), TEXT, right - left);
        kit::lines(ui, pos2(left, tile.center().y + 9.0), Align2::LEFT_CENTER, kept.as_deref().unwrap_or(about), body(13.0), ink, right - left, 2);
        return;
    }
    let y = named(ui, pos2(left, tile.center().y), right - left, name, !about.is_empty());
    line(ui, pos2(left, y), Align2::LEFT_CENTER, about, body(13.0), ink, right - left);
}

/// A tile's name in the space it has, over two lines if it's long. Returns the middle of the line
/// under it, if there's `more` to say.
pub(super) fn named(ui: &Ui, left: Pos2, wide: f32, name: &str, more: bool) -> f32 {
    let mid = left.y;
    let one = |size: f32| kit::galley(ui.painter(), name, body(size), TEXT).size();
    if let Some(size) = [15.0, 14.0].into_iter().find(|s| one(*s).x <= wide) {
        line(ui, pos2(left.x, if more { mid - 10.0 } else { mid }), Align2::LEFT_CENTER, name, body(size), TEXT, wide);
        return mid + 11.0;
    }
    // The end of a name can matter as much as its start, such as x64 or x86.
    let size = if kit::height(ui, name, body(14.0), wide) < 2.5 * one(14.0).y { 14.0 } else { 13.0 };
    kit::lines(ui, pos2(left.x, if more { mid - 9.0 } else { mid }), Align2::LEFT_CENTER, name, body(size), TEXT, wide, 2);
    mid + 16.0
}
