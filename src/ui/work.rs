//! What goes on by itself: a run, downloads, a new app on its way to the drive, the file check.
//! None of it needs its page to stay open. Every other page has a line at the bottom that says how
//! far it is and opens that page. Only one of them goes on at a time, so whatever would start
//! another one says what to wait for.

use super::{
    App, Check, MARGIN, View,
    kit::{self, TEXT, line, semi},
    links::{Row, share_of, words},
    pages::plural,
};
use crate::{
    bookmarks::Bookmark,
    check::Part,
    eta,
    queue::{Job, State},
    steps::How,
    tasks,
};
use egui::{Align2, Id, Rect, Ui, pos2, vec2};
use std::time::Duration;

/// The line and the space above it.
const TALL: f32 = 44.0;

pub(super) struct Work {
    pub said: String,
    /// How much of it is done, if that's known.
    share: Option<f32>,
    /// Where all of it is shown, and where it can be stopped.
    page: View,
    /// What to say to someone who wants to start something else. None once it's over and only has
    /// to be looked at.
    pub wait: Option<String>,
}

/// The edit page of an app, and the two that belong to it.
fn edits(page: View) -> bool {
    matches!(page, View::EditApp | View::Inside | View::Download)
}

fn percent(share: Option<f32>) -> String {
    share.map_or(String::new(), |s| format!(", {:.0}%", s * 100.0))
}

/// Apps that are downloaded one after another.
fn round<'a>(rows: impl Iterator<Item = (&'a str, &'a Row)> + Clone, round: (usize, usize), (doing, done): (&str, &str), page: View) -> Option<Work> {
    let Some((name, _)) = rows.clone().find(|(_, r)| r.busy()) else {
        let failed = rows.filter(|(_, r)| r.failed()).count();
        return (failed > 0).then(|| Work { said: format!("{} failed", plural(failed, "download")), share: None, page, wait: None });
    };
    let share = Some(share_of(rows.clone().map(|(_, r)| r), round));
    let (said, wait) = if round.1 > 1 {
        (format!("{doing} apps, {} of {} done", round.0, round.1), format!("Wait until the apps are {done}"))
    } else {
        (format!("{doing} {name}{}", percent(share)), format!("Wait until {name} is {done}"))
    };
    Some(Work { said, share, page, wait: Some(wait) })
}

impl App {
    /// All of it, with what's still going on first.
    pub(super) fn works(&self) -> Vec<Work> {
        let shelf = self.shelf.as_ref().and_then(|s| round(s.apps.iter().map(|(a, r)| (a.name.as_str(), r)), s.round, ("Adding", "added"), View::Starters));
        let name = |id: &str| self.book.apps.iter().find(|a| a.id == id).map_or("", |a| a.name.as_str());
        let updates = self.updates.as_ref().and_then(|u| round(u.rows.iter().map(|(id, r)| (name(id), r)), u.round, ("Updating", "updated"), View::Updates));
        let mut all: Vec<Work> = [self.run_work(), shelf, updates, self.edit_work(), self.check_work(), self.sync_work(), self.driver_work(), self.part_work(), self.removing_work()].into_iter().flatten().chain(self.typed()).collect();
        all.sort_by_key(|w| w.wait.is_none());
        all
    }

    fn run_work(&self) -> Option<Work> {
        let run = self.queue.as_ref()?.run.lock().unwrap();
        let (good, all) = (run.good(), run.items.len());
        let apps = run.items.iter().all(|i| matches!(i.job, Job::App(_)));
        let one = if all == 1 { run.items.first() } else { None };
        let page = View::Run;
        if run.again {
            let step = run.steps.iter().find(|s| s.how == How::Working).map_or("", |s| s.which.name());
            return Some(Work { said: format!("Trying again: {step}"), share: None, page, wait: Some("Wait until the last step is done".into()) });
        }
        if run.over {
            let said = match one {
                Some(item) => {
                    let how = match (&item.state, apps) {
                        (State::Done { sure: true, .. }, true) => "installed",
                        (State::Done { sure: true, .. }, false) => "done",
                        (State::Done { .. }, _) => "not confirmed",
                        (_, true) => "not installed",
                        (_, false) => "not finished",
                    };
                    format!("{} {how}", item.job.name())
                }
                None => format!("{good} of {all} {}", if apps { "installed" } else { "done" }),
            };
            return Some(Work { said, share: None, page, wait: None });
        }
        let left = eta::left(&run, self.pc.limit(), self.pc.slowness());
        let (so_far, known) = (run.so_far().as_secs_f32(), eta::known(&run));
        let rest = if run.items.iter().all(|i| i.state.over()) { "almost done".to_owned() } else { format!("{} left", eta::text(left)) };
        let share = known.then(|| so_far / (so_far + left).max(1.0));
        let (said, share, wait) = match one.map(|i| i.job.name()) {
            // It could take any time.
            Some(name) if !apps => (format!("Running {name}"), None, format!("Wait until {name} is done")),
            Some(name) => (format!("Installing {name}, {rest}"), share, format!("Wait until {name} is installed")),
            None => {
                let wait = if run.items.iter().any(|i| matches!(i.job, Job::App(_))) { "Wait until the installs are over" } else { "Wait until the commands are done" };
                let rest = if known { format!(", {rest}") } else { String::new() };
                (format!("{good} of {all} {}{rest}", if apps { "installed" } else { "done" }), share, wait.to_owned())
            }
        };
        Some(Work { said, share, page, wait: Some(wait) })
    }

    fn edit_work(&self) -> Option<Work> {
        let edit = self.edit_app.as_ref()?;
        let name = edit.called();
        let Some(step) = edit.step else {
            if !self.unsaved() {
                return None;
            }
            let (said, page) = match (edit.offers.is_empty(), edit.app.name.trim()) {
                (false, _) => (format!("Pick the file for {name}"), View::Download),
                (_, "") => ("The new app isn't saved yet".to_owned(), View::EditApp),
                _ => (format!("{name} isn't saved yet"), View::EditApp),
            };
            return Some(Work { said, share: None, page, wait: None });
        };
        let (doing, done) = match (edit.saving, edit.new) {
            (true, _) => ("Saving", "saved"),
            (_, true) => ("Downloading", "downloaded"),
            _ => ("Updating", "updated"),
        };
        let share = words(step).1;
        Some(Work { said: format!("{doing} {name}{}", percent(share)), share, page: View::EditApp, wait: Some(format!("Wait until {name} is {done}")) })
    }

    fn check_work(&self) -> Option<Work> {
        let (said, share, wait) = match self.check {
            Check::Running(n) => {
                let all = tasks::count(&self.book);
                (format!("Checking file {} of {all}", (n + 1).min(all)), Some(n as f32 / all.max(1) as f32), "Wait until the file check is over")
            }
            Check::Copying => ("Copying the files back".to_owned(), None, "Wait until the files are copied back"),
            Check::Over(ref found) if self.unseen => return Some(Work { said: format!("File check: {}", plural(found.len(), "problem")), share: None, page: View::Maintenance, wait: None }),
            _ => return None,
        };
        Some(Work { said, share, page: View::Maintenance, wait: Some(wait.into()) })
    }

    fn sync_work(&self) -> Option<Work> {
        let share = self.synced_share();
        self.syncing().then(|| Work { said: format!("Syncing{}", percent(share)), share, page: View::Sync, wait: Some("Wait until the sync is over".into()) })
    }

    fn driver_work(&self) -> Option<Work> {
        let (said, share) = self.drivers.job.as_ref()?;
        let page = if self.checkup.open == Part::Drivers { View::Part } else { View::Parts };
        Some(Work { said: format!("{said}{}", percent(*share)), share: *share, page, wait: Some("Wait until the drivers are installed".into()) })
    }

    /// A test, or a step of a fix.
    fn part_work(&self) -> Option<Work> {
        let job = self.checkup.job.as_ref()?;
        let said = if job.said == "Testing" { format!("Testing: {}", job.part.name()) } else { format!("{}: {}", job.part.name(), job.said) };
        let page = if self.checkup.open == job.part { View::Part } else { View::Parts };
        let wait = if job.step.is_some() { "Wait until the fix is over" } else { "Wait until the test is over" };
        Some(Work { said: format!("{said}{}", percent(job.share)), share: job.share, page, wait: Some(wait.into()) })
    }

    fn removing_work(&self) -> Option<Work> {
        let (said, share) = self.cleanup.job.as_ref()?;
        Some(Work { said: format!("{said}{}", percent(*share)), share: *share, page: View::Cleanup, wait: Some("Wait until the apps are removed".into()) })
    }

    /// The other pages that were left with something on them that isn't saved.
    fn typed(&self) -> impl Iterator<Item = Work> {
        let command = self.unsaved_command().map(|name| (format!("{} isn't saved yet", if name.is_empty() { "The command" } else { name }), View::EditCommand));
        let shop = self.unsaved_shop().then(|| ("The shop details aren't saved yet".to_owned(), View::EditShop));
        let bookmarks = self.unsaved_bookmarks().then(|| ("The bookmarks aren't saved yet".to_owned(), View::Bookmarks));
        [command, shop, bookmarks].into_iter().flatten().map(|(said, page)| Work { said, share: None, page, wait: None })
    }

    /// The name of the command that would be lost without its page. It may not have one yet.
    pub(super) fn unsaved_command(&self) -> Option<&str> {
        let edit = self.edit_command.as_ref()?;
        let (command, name) = (&edit.command, edit.command.name.trim());
        let same = match self.book.commands.iter().find(|c| c.id == command.id) {
            Some(saved) => saved == command,
            None => name.is_empty() && command.script.trim().is_empty() && command.presets.is_empty(),
        };
        (!same || !edit.preset.trim().is_empty()).then_some(name)
    }

    pub(super) fn unsaved_bookmarks(&self) -> bool {
        // A row nobody has typed in yet is nothing to save.
        self.edit_bookmarks.as_ref().is_some_and(|e| e.on == self.book.settings.no_bookmarks || !e.rows.iter().filter(|b| **b != Bookmark::default()).eq(&self.book.bookmarks))
    }

    /// Whether something else has to be over first. If so it says what, and the caller does nothing.
    pub(super) fn wait(&mut self) -> bool {
        let first = if self.held.is_some() { Some("Wait until the antivirus is checked".to_owned()) } else { self.works().into_iter().find_map(|w| w.wait) };
        let Some(first) = first else { return false };
        self.say(first);
        true
    }

    /// The same for a run, which can go on beside the file check. That only reads.
    pub(super) fn wait_to_install(&mut self) -> bool {
        let only_checking = matches!(self.check, Check::Running(_)) && self.held.is_none() && !self.working();
        !only_checking && self.wait()
    }

    pub(super) fn editing(&self) -> bool {
        edits(self.view)
    }

    /// The edit page has something that would be lost without it.
    pub(super) fn unsaved(&self) -> bool {
        let Some(edit) = &self.edit_app else { return false };
        let saved = self.book.apps.iter().find(|a| a.id == edit.app.id);
        let picked = edit.source.is_some() || edit.ico.is_some() || !edit.offers.is_empty();
        let typed = !edit.preset.trim().is_empty() || !edit.licensed && !edit.app.license.is_empty();
        edit.new || picked || typed || saved != Some(&edit.app)
    }

    /// An edit page that was left during its download goes once that's over, unless something on it
    /// still has to be saved.
    pub(super) fn close_edit(&mut self) {
        let left = !self.editing() && !self.below.iter().any(|page| edits(*page));
        if left && self.edit_app.as_ref().is_some_and(|e| e.step.is_none() && !e.reading) && !self.unsaved() {
            self.edit_app = None;
        }
    }

    /// Opens a page whose arrow leads back to this one, and not to where it belongs.
    pub(super) fn over(&mut self, page: View) {
        let mut below = std::mem::take(&mut self.below);
        below.push(self.view);
        // One that's in there already is gone back to, or the arrow would lead around in circles.
        if let Some(at) = below.iter().position(|p| *p == page || edits(*p) && edits(page)) {
            below.truncate(at);
        }
        self.go(page);
        self.below = below;
    }

    /// Goes on to a page that takes the place of this one.
    pub(super) fn turn(&mut self, page: View) {
        let below = std::mem::take(&mut self.below);
        self.go(page);
        self.below = below;
    }

    /// Leaves a page. `usual` is where it belongs.
    pub(super) fn back(&mut self, usual: View) {
        let mut below = std::mem::take(&mut self.below);
        self.go(below.pop().unwrap_or(usual));
        self.below = below;
    }

    /// The line at the bottom of every other page. Returns how much room it takes.
    pub(super) fn strip(&mut self, ui: &mut Ui, full: Rect) -> f32 {
        // The list of parts says on its own which of them is being tested.
        let here = |page: View| self.view == page || self.view == View::Parts && page == View::Part || self.editing() && matches!(page, View::EditApp | View::Download);
        // Nobody leaves the page of a sync, since that changes what the others show.
        let work = self.works().into_iter().find(|w| !here(w.page)).filter(|_| !self.syncing());
        let notice = if work.is_none() { self.sync_notice() } else { None };
        let tall = ui.ctx().animate_value_with_time(Id::unique("strip"), if work.is_some() || notice.is_some() { TALL } else { 0.0 }, 0.15);
        let rect = Rect::from_min_max(pos2(MARGIN, full.bottom() - 16.0 - TALL), pos2(full.right() - MARGIN, full.bottom() - 16.0));
        if let Some(said) = notice {
            let clicked = ui.scope(|ui| {
                ui.set_opacity(tall / TALL);
                let (r, h) = kit::touch(ui, Id::unique("work"), rect, &said, true);
                kit::notice(ui, rect, &said, "Sync", h);
                r.clicked()
            });
            if clicked.inner {
                self.open_sync();
            }
            return tall;
        }
        let Some(work) = work else { return tall };
        let clicked = ui.scope(|ui| {
            ui.set_opacity(tall / TALL);
            let id = Id::unique("work");
            let (r, h) = kit::touch(ui, id, rect, &work.said, true);
            if work.wait.is_some() {
                kit::bar(ui, rect, work.share, &work.said, h, 70.0);
            } else {
                kit::tile(ui, rect, h);
                line(ui, rect.left_center() + vec2(20.0, 0.0), Align2::LEFT_CENTER, &work.said, semi(15.0), TEXT, rect.width() - 110.0);
            }
            line(ui, rect.right_center() - vec2(20.0, 0.0), Align2::RIGHT_CENTER, "Open", semi(14.0), TEXT, 60.0);
            r.clicked()
        });
        if work.wait.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        if clicked.inner {
            self.over(work.page);
        }
        tall
    }
}
