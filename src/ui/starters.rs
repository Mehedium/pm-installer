//! The page behind "Add app": ready-made apps to tick, which are then downloaded one after another
//! and put on the list with everything filled in.

use super::{
    App, Area, Dialog, Msg, View,
    kit::{self, DANGER, DIM, Look, TEXT, body, line},
    links::{Fetch, Row, progress_row, share_of, teller, two_lines, words},
    pages::{PAD, TOP, grid, heading, plural, scroll},
};
use crate::{book, icons, starter::{self, Starter}, tasks};
use egui::{Align2, Id, Key, Ui, pos2};
use std::{
    collections::BTreeSet,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Shelf {
    pub apps: Vec<(Starter, Row)>,
    /// By id.
    pub ticked: BTreeSet<String>,
    /// How many are done, and of how many.
    pub round: (usize, usize),
    pub stop: Arc<AtomicBool>,
}

impl Shelf {
    pub fn busy(&self) -> bool {
        self.apps.iter().any(|(_, row)| row.busy())
    }

    fn failed(&self) -> bool {
        self.apps.iter().any(|(_, row)| row.failed())
    }
}

/// The icon of a ready-made app isn't the one of an app on the list, even when they look the same.
fn icon_key(id: &str) -> String {
    format!("?starter {id}")
}

impl App {
    pub(super) fn open_starters(&mut self) {
        // One that was left while it was going on is still there.
        if self.shelf.as_ref().is_some_and(|s| s.busy() || s.failed()) {
            return self.go(View::Starters);
        }
        let apps = self.starters.iter().map(|s| (s.clone(), Row::Idle)).collect();
        self.shelf = Some(Shelf { apps, ticked: BTreeSet::new(), round: (0, 0), stop: Arc::default() });
        self.read_starter_icons();
        self.spawn(|send| {
            if let Some(list) = starter::newest() {
                send(Msg::Starters(list));
            }
        });
        self.go(View::Starters);
    }

    /// Takes in the list from GitHub. What's ticked stays ticked.
    pub(super) fn restock(&mut self, list: Vec<Starter>) {
        if self.starters == list {
            return;
        }
        self.starters = list;
        // Not under the hands of a download. The next visit shows it.
        let Some(shelf) = self.shelf.as_mut().filter(|s| !s.busy()) else { return };
        let mut old = std::mem::take(&mut shelf.apps);
        // One that failed still says so.
        let mut row = |new: &Starter| old.iter().position(|(s, _)| s == new).map_or(Row::Idle, |i| std::mem::replace(&mut old[i].1, Row::Idle));
        shelf.apps = self.starters.iter().map(|s| (s.clone(), row(s))).collect();
        shelf.ticked.retain(|id| self.starters.iter().any(|s| s.id() == *id));
        self.read_starter_icons();
    }

    pub(super) fn read_starter_icons(&self) {
        let (side, work) = (self.icon_side, self.folders.work.clone());
        let Some(shelf) = self.shelf.as_ref().filter(|_| side > 0) else { return };
        let wanted: Vec<Starter> = shelf.apps.iter().map(|(s, _)| s.clone()).collect();
        self.spawn(move |send| {
            for starter in wanted {
                let id = starter.id();
                // Windows only reads icons from files.
                let file = work.join(format!("starter-{}-{side}-{id}.ico", std::process::id()));
                let picture = starter.icon().and_then(|data| {
                    fs::create_dir_all(&work).and_then(|()| fs::write(&file, data)).ok()?;
                    let picture = icons::read(&file, side, &work);
                    let _ = fs::remove_file(&file);
                    picture
                });
                send(Msg::Icon(icon_key(&id), side, picture));
            }
            // Only if nothing else is in it.
            let _ = fs::remove_dir(&work);
        });
    }

    /// Downloads everything that's ticked.
    pub(super) fn add_starters(&mut self) {
        if self.wait() {
            return;
        }
        let Some(shelf) = &mut self.shelf else { return };
        let mut taken: Vec<String> = self.book.apps.iter().map(|a| a.id.clone()).collect();
        let mut wanted = Vec::new();
        for (starter, row) in shelf.apps.iter_mut().filter(|(s, _)| shelf.ticked.contains(&s.id()) && !self.book.apps.iter().any(|a| s.is(a))) {
            let id = book::new_id(&starter.name, taken.iter().map(String::as_str));
            taken.push(id.clone());
            wanted.push((starter.clone(), id));
            *row = Row::Waiting;
        }
        if wanted.is_empty() {
            return;
        }
        (shelf.round, shelf.stop) = ((0, wanted.len()), Arc::default());
        let (stop, folders) = (shelf.stop.clone(), self.folders.clone());
        self.spawn(move |send| {
            for (starter, id) in wanted {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let row = starter.id();
                let what = match tasks::add(&folders, &starter, id, &mut teller(send, &stop, &row)) {
                    Ok(app) => Fetch::Added(app),
                    Err(why) => Fetch::Failed(why),
                };
                send(Msg::Fetch(stop.clone(), row, what));
            }
        });
    }

    /// News about one of them. `id` is the ready-made app's.
    pub(super) fn starter_fetched(&mut self, id: &str, what: Fetch) {
        let added = if let Fetch::Added(app) = &what { Some(app.name.clone()) } else { None };
        let Some(shelf) = &mut self.shelf else { return };
        let stopped = shelf.stop.load(Ordering::Relaxed);
        let Some((_, row)) = shelf.apps.iter_mut().find(|(s, _)| s.id() == id) else { return };
        if !matches!(what, Fetch::Step(_)) {
            shelf.round.0 += 1;
        }
        *row = match what {
            Fetch::Step(step) => Row::Going(step),
            Fetch::Failed(why) if !stopped => Row::Failed(why),
            _ => Row::Idle,
        };
        if added.is_some() {
            shelf.ticked.remove(id);
        }
        if stopped {
            shelf.apps.iter_mut().filter(|(_, r)| matches!(r, Row::Waiting)).for_each(|(_, r)| *r = Row::Idle);
        }
        if shelf.busy() || stopped {
            return;
        }
        // Nothing left to do here once they're all in.
        if !shelf.failed() {
            let n = shelf.round.1;
            self.shelf = None;
            if self.view == View::Starters {
                self.back(View::Apps);
            }
            self.say(match added {
                Some(name) if n == 1 => format!("{name} added"),
                _ => format!("{} added", plural(n, "app")),
            });
        }
    }

    fn stop_starters(&mut self) {
        let Some(shelf) = &mut self.shelf else { return };
        shelf.stop.store(true, Ordering::Relaxed);
        // One that's being copied to the drive finishes the block it's on first.
        let storing = |r: &Row| matches!(r, Row::Going(crate::source::Step::Storing(_)));
        shelf.apps.iter_mut().filter(|(_, r)| r.busy() && !storing(r)).for_each(|(_, r)| *r = Row::Idle);
    }

    pub(super) fn starters_page(&mut self, ui: &mut Ui, area: Area) {
        let Some(shelf) = &self.shelf else { return self.back(View::Apps) };
        let (opened, busy) = (self.opened, shelf.busy());
        // What's on the list already has nothing to do here.
        let left: Vec<&(Starter, Row)> = shelf.apps.iter().filter(|(s, _)| !self.book.apps.iter().any(|a| s.is(a))).collect();
        if left.is_empty() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, "All ready-made apps are on the list already", body(15.0), DIM, area.right - area.left);
        }
        let back = heading(ui, area, "Add app") || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        let (mut why, mut turned) = (None, None);
        scroll(ui, area, "starters", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, left.len(), 60.0, opened, |ui, i, rect| {
                let (starter, row) = left[i];
                let id = starter.id();
                let key = Id::unique(("starter", &id));
                let (r, h) = kit::touch(ui, key, rect, &starter.name, !busy);
                kit::tile(ui, rect, h);
                let mid = rect.center().y;
                kit::icon(ui, pos2(rect.left() + PAD + 16.0, mid), self.icons.get(&icon_key(&id)), &starter.name);
                let mut right = rect.right() - PAD;
                if !busy {
                    kit::checkbox(ui, key, pos2(right - 10.0, mid), shelf.ticked.contains(&id));
                    right -= 32.0;
                }
                let (said, ink) = match row {
                    Row::Waiting => ("Waiting for its turn".into(), DIM),
                    Row::Going(step) => (words(*step).0, TEXT),
                    Row::Failed(t) => (t.what.clone(), DANGER),
                    _ => (String::new(), DIM),
                };
                if let Row::Failed(t) = row {
                    let (details, edge) = kit::link(ui, pos2(right + 4.0, mid), key.with("why"), "Details", 1.0);
                    right = edge - 4.0;
                    if details.clicked() {
                        why = Some(t.clone());
                        return;
                    }
                }
                two_lines(ui, rect, rect.left() + 62.0, right, &starter.name, &said, ink);
                if r.clicked() {
                    turned = Some(id);
                }
            });
        });
        if busy {
            let (done, all) = shelf.round;
            let said = if all > 1 { format!("{done} of {all} done") } else { "Downloading".to_owned() };
            let share = share_of(shelf.apps.iter().map(|(_, r)| r), shelf.round);
            if progress_row(ui, area, &said, Some(share), shelf.stop.load(Ordering::Relaxed)) {
                self.stop_starters();
            } else if back {
                self.back(View::Apps);
            }
            return;
        }
        let picked = left.iter().filter(|(s, _)| shelf.ticked.contains(&s.id())).count();
        let by_hand = "Add by hand";
        if left.is_empty() {
            if kit::spread(ui, area.left, area.right, area.foot, &[(by_hand, Look::Primary, true)])[0] {
                self.add_by_hand();
            } else if back {
                self.shelf = None;
                self.back(View::Apps);
            }
            return;
        }
        let add = if picked == 0 { "Add".to_owned() } else { format!("Add {}", plural(picked, "app")) };
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[(by_hand, Look::Glass, true), (&add, Look::Primary, picked > 0)]);
        if let Some(why) = why {
            self.dialog = Some(Dialog::Trouble(why));
        } else if let (Some(id), Some(shelf)) = (turned, &mut self.shelf) {
            if !shelf.ticked.remove(&id) {
                shelf.ticked.insert(id);
            }
        } else if clicked[1] {
            self.add_starters();
        } else if clicked[0] {
            self.add_by_hand();
        } else if back {
            self.shelf = None;
            self.back(View::Apps);
        }
    }

    fn add_by_hand(&mut self) {
        self.open_app(book::App::default(), true);
        // It may say that another one has to be saved first.
        if self.view != View::Starters {
            self.shelf = None;
        }
    }
}
