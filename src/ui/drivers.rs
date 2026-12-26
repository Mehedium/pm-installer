//! The drivers page: what doesn't work on this PC, its drivers on their way to the drive and back,
//! and the ones that are on the drive already.

use super::{
    App, Area, Ask, Dialog, Msg, View,
    kit::{self, DANGER, DIM, Look, TEXT, body, line, semi},
    links::{progress_row, two_lines},
    pages::{HEAD, PAD, TOP, grid, heading, plural, row, scroll},
    shop::remove,
    sync::together,
};
use crate::{
    devices::Fault,
    drivers::{self, Came, Found, Here, Missing, Pack, Saved},
    files::size_text,
    shop::Places,
    specs::Glyph,
    trouble::Trouble,
    when, win,
};
use egui::{Align2, Color32, Id, Key, Rect, Ui, pos2, vec2};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(super) struct Drivers {
    pub here: Here,
    pub found: Option<Found>,
    read: Option<Arc<Read>>,
    pub looking: bool,
    /// Something changed while it was looking.
    again: bool,
    /// What's going on, what to say about it, and how much is done if that's known.
    pub job: Option<(Doing, String, Option<f32>)>,
    pub stop: Arc<AtomicBool>,
    /// The drivers that were put back, whether Windows took them or not.
    tried: HashSet<String>,
    /// The devices that Windows Update has nothing for.
    pub without: HashSet<String>,
    /// Shows what's on the drive.
    pub shelf: bool,
    /// When the network was last looked at.
    checked: Option<Instant>,
}

impl Default for Drivers {
    fn default() -> Drivers {
        Drivers { here: Here(Places::here().pretend), found: None, read: None, looking: false, again: false, job: None, stop: Arc::default(), tried: HashSet::new(), without: HashSet::new(), shelf: false, checked: None }
    }
}

/// The drivers on the drive, as they were when this list was made.
#[derive(Debug, Default)]
pub(super) struct Read {
    list: Vec<Saved>,
    packs: Vec<Pack>,
    /// Those that can't be read, by id.
    bad: Vec<(String, Trouble)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Doing {
    Save,
    Add(PathBuf),
    PutBack,
    Online,
}

/// How that went.
pub(super) enum Done {
    /// These are on the drive now.
    Kept(Result<Saved, Trouble>),
    Came(Result<Came, Trouble>),
}

/// What a device needs, in a few words.
fn state(missing: &Missing, asked: bool) -> (&'static str, Color32) {
    match missing.fault {
        Fault::Restart => ("needs a restart", TEXT),
        Fault::Off => ("turned off", DIM),
        Fault::Waiting => ("waits for another device", DIM),
        _ if missing.saved => ("driver on the drive", TEXT),
        Fault::Broken => ("may be broken", DANGER),
        _ if asked => ("no driver to find", DANGER),
        Fault::Driver => ("driver doesn't start", DIM),
        Fault::Basic => ("no driver of its own", DIM),
        Fault::NoDriver => ("no driver", DIM),
    }
}

impl App {
    pub(super) fn open_drivers(&mut self) {
        self.drivers.shelf = false;
        self.go(View::Drivers);
    }

    /// Looks at the devices again. What's known stays on the page until then.
    pub(super) fn look_at_drivers(&mut self) {
        if self.drivers.job.is_some() {
            return;
        }
        if std::mem::replace(&mut self.drivers.looking, true) {
            self.drivers.again = true;
            return;
        }
        let (here, folders, list, tried) = (self.drivers.here.clone(), self.folders.clone(), self.book.drivers.clone(), self.drivers.tried.clone());
        let known = self.drivers.read.clone().filter(|r| r.list == list && r.bad.is_empty());
        self.spawn(move |send| {
            let read = known.unwrap_or_else(|| {
                let (packs, bad) = drivers::packs(&list, &folders);
                Arc::new(Read { list, packs, bad })
            });
            let found = drivers::look(&here, &read.packs, &tried);
            send(Msg::Devices(Box::new(found), read));
        });
    }

    pub(super) fn devices_seen(&mut self, found: Found, read: Arc<Read>) {
        let first = self.drivers.found.is_none();
        self.drivers.looking = false;
        (self.drivers.found, self.drivers.read) = (Some(found), Some(read));
        if first && self.view == View::Drivers {
            self.opened = super::ctx_time(&self.ctx);
        }
        if std::mem::take(&mut self.drivers.again) {
            self.look_at_drivers();
        }
    }

    /// Something was plugged in, or a device got its driver.
    pub fn devices_changed(&mut self) {
        if self.view == View::Drivers {
            self.look_at_drivers();
        }
    }

    /// Whether there's a network can change without anything being plugged in.
    fn watch_network(&mut self) {
        const PAUSE: Duration = Duration::from_secs(3);
        if self.drivers.job.is_some() || self.drivers.found.as_ref().is_none_or(|f| f.connected) || cfg!(test) {
            return;
        }
        self.ctx.request_repaint_after(PAUSE);
        if self.drivers.checked.is_none_or(|at| at.elapsed() >= PAUSE) {
            self.drivers.checked = Some(Instant::now());
            let here = self.drivers.here.clone();
            self.spawn(move |send| {
                if here.network().0 {
                    send(Msg::Connected);
                }
            });
        }
    }

    pub(super) fn drive(&mut self, doing: Doing) {
        if self.wait() {
            return;
        }
        let said = match doing {
            Doing::Save => "Saving the drivers",
            Doing::Add(_) => "Adding the drivers",
            Doing::PutBack => "Putting the drivers back",
            Doing::Online => "Asking Windows Update",
        };
        let stop: Arc<AtomicBool> = Arc::default();
        self.drivers.stop = stop.clone();
        self.drivers.job = Some((doing.clone(), said.to_owned(), None));
        let (here, folders, list, read) = (self.drivers.here.clone(), self.folders.clone(), self.book.drivers.clone(), self.drivers.read.clone());
        self.spawn(move |send| {
            win::stay_awake(true);
            let (mut last, mut at) = (None::<Instant>, said.to_owned());
            let mut tell = |now: &str, share: Option<f32>| {
                let now = if now.is_empty() { said } else { now };
                if now != at || last.is_none_or(|l| l.elapsed() > Duration::from_millis(100)) {
                    last = Some(Instant::now());
                    now.clone_into(&mut at);
                    send(Msg::Driving(at.clone(), share));
                }
                !stop.load(Ordering::Relaxed)
            };
            let done = match doing {
                Doing::Save => Done::Kept(drivers::save(&here, &list, &folders, &mut |s, share| tell(s, Some(share)))),
                Doing::Add(file) => Done::Kept(drivers::add(&file, &list, &folders, &mut |s, share| tell(s, Some(share)))),
                Doing::PutBack => {
                    let packs = read.as_ref().map_or(&[][..], |r| &r.packs);
                    Done::Came(Ok(drivers::put_back(&here, packs, &folders, &mut |s, share| tell(s, Some(share)))))
                }
                Doing::Online => Done::Came(drivers::online(&here, &folders.work, &stop, &mut |s, share| _ = tell(s, share))),
            };
            win::stay_awake(false);
            send(Msg::Driven(Box::new(done)));
        });
    }

    pub(super) fn driving(&mut self, now: String, done: Option<f32>) {
        if let Some((_, said, share)) = &mut self.drivers.job {
            (*said, *share) = (now, done);
        }
    }

    pub(super) fn driven(&mut self, done: Done) {
        let Some((doing, ..)) = self.drivers.job.take() else { return };
        let stopped = self.drivers.stop.load(Ordering::Relaxed);
        match done {
            Done::Kept(Ok(saved)) => {
                let (id, count) = (saved.id.clone(), saved.count);
                match self.book.drivers.iter_mut().find(|s| s.id == id) {
                    Some(old) => *old = saved,
                    None => self.book.drivers.push(saved),
                }
                if self.save() {
                    self.tidy_drivers(id);
                    self.say(format!("{} {}", plural(count, "driver"), if doing == Doing::Save { "saved" } else { "added" }));
                }
            }
            Done::Kept(Err(_)) | Done::Came(Err(_)) if stopped => self.say("Cancelled"),
            Done::Kept(Err(why)) | Done::Came(Err(why)) => self.complain(why),
            Done::Came(Ok(came)) => {
                self.drivers.tried.extend(came.tried);
                self.drivers.without.extend(came.without);
                let how = if doing == Doing::Online { "installed" } else { "put back" };
                match came.added {
                    0 if came.stopped => self.say("Cancelled"),
                    0 if !came.troubles.is_empty() => {}
                    0 if doing == Doing::Online => self.say("Windows Update has no driver for them"),
                    0 => self.say("Windows has better ones already"),
                    n => self.say(format!("{} {how}", plural(n, "driver"))),
                }
                if came.restart {
                    self.dialog = Some(Dialog::Restart);
                }
                let count = came.troubles.len();
                if let Some(why) = together(came.troubles, &format!("{} couldn't be {how}", plural(count, "driver")), "", "Restart the PC and try again. If it keeps happening, get them from the maker of the PC.") {
                    self.complain(why);
                }
            }
        }
        self.look_at_drivers();
    }

    fn tidy_drivers(&self, id: String) {
        let (list, folders) = (self.book.drivers.clone(), self.folders.clone());
        self.spawn(move |_| drivers::tidy(&id, &list, &folders));
    }

    pub(super) fn delete_drivers(&mut self, id: &str) {
        self.book.drivers.retain(|s| s.id != id);
        if self.save() {
            self.tidy_drivers(id.to_owned());
        }
        self.look_at_drivers();
    }

    pub(super) fn drivers_page(&mut self, ui: &mut Ui, area: Area) {
        self.watch_network();
        let back = heading(ui, area, "Drivers") || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        let rect = Rect::from_min_size(pos2(area.right - 184.0, HEAD - 18.0), vec2(184.0, 36.0));
        if kit::choice(ui, rect, "drivers view", &["This PC", "Saved"], self.drivers.shelf as usize).is_some() {
            self.drivers.shelf ^= true;
            self.opened = super::ctx_time(&self.ctx);
        }
        if self.drivers.found.is_none() && !self.drivers.looking {
            self.look_at_drivers();
        }
        let next = if self.drivers.shelf { self.saved_drivers(ui, area) } else { self.missing_drivers(ui, area) };
        if let Some((_, said, share)) = &self.drivers.job {
            if progress_row(ui, area, said, *share, self.drivers.stop.load(Ordering::Relaxed)) {
                self.drivers.stop.store(true, Ordering::Relaxed);
            }
        } else if let Some(doing) = next {
            return self.drive(doing);
        }
        if back {
            self.back(View::Commands);
        }
    }

    /// What doesn't work here. Returns what to do about it.
    fn missing_drivers(&mut self, ui: &mut Ui, area: Area) -> Option<Doing> {
        let Some(found) = &self.drivers.found else {
            kit::wave(ui, area.full.center() - vec2(99.0, 0.0), 198.0, 0);
            return None;
        };
        let (opened, wide) = (self.opened, area.right - area.left);
        let saved = self.book.drivers.iter().find(|s| !s.model.is_empty() && s.model == found.model);
        let mut why = None;
        if found.missing.is_empty() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, "Every device has a working driver", body(15.0), DIM, wide);
        }
        scroll(ui, area, "drivers", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, 1, 60.0, opened, |ui, _, rect| {
                kit::tile(ui, rect, 0.0);
                kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), Glyph::Pc);
                let said = saved.map_or("Not saved yet".to_owned(), |s| format!("{} saved on {}", plural(s.count, "driver"), when::day_first(&s.date)));
                two_lines(ui, rect, rect.left() + 62.0, rect.right() - PAD, if found.name.is_empty() { "This PC" } else { &found.name }, &said, DIM);
            });
            if !found.connected && !found.wifi {
                const HOW: &str = "Connect an Android phone with a USB cable. In the settings of the phone, search for \"tethering\" and turn on USB tethering.";
                let tall = 44.0 + kit::height(ui, HOW, body(13.0), wide - 62.0 - PAD);
                let rect = row(ui, area, tall + 10.0);
                let rect = Rect::from_min_size(rect.min, vec2(wide, tall)).translate(vec2(0.0, kit::arrive(ui, opened, 1)));
                kit::tile(ui, rect, 0.0);
                kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), Glyph::Network);
                line(ui, pos2(rect.left() + 62.0, rect.top() + 20.0), Align2::LEFT_CENTER, "No Wi-Fi and no cable", body(15.0), TEXT, wide - 62.0 - PAD);
                kit::words(ui, pos2(rect.left() + 62.0, rect.top() + 32.0), HOW, body(13.0), DIM, wide - 62.0 - PAD);
            }
            if found.missing.is_empty() {
                return;
            }
            let head = row(ui, area, 42.0);
            line(ui, pos2(area.left, head.top() + 22.0), Align2::LEFT_CENTER, "Not working", semi(14.0), DIM, wide);
            grid(ui, area, found.missing.len(), 60.0, opened, |ui, i, rect| {
                let one = &found.missing[i];
                let (name, maker, asked) = (one.device.name(), one.device.maker(), self.drivers.without.contains(&one.device.id));
                let id = Id::unique(("device", &one.device.id));
                let (r, h) = kit::touch(ui, id, rect, &name, true);
                kit::tile(ui, rect, h);
                kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), one.device.glyph());
                let (go, edge) = kit::link(ui, pos2(rect.right() - PAD + 8.0, rect.center().y), id.with("why"), "Details", 1.0);
                let (said, ink) = state(one, asked);
                let said = if maker.is_empty() || name.contains(maker) { said[..1].to_uppercase() + &said[1..] } else { format!("{maker}, {said}") };
                two_lines(ui, rect, rect.left() + 62.0, edge - 4.0, &name, &said, ink);
                if r.clicked() || go.clicked() {
                    why = Some(one.trouble(asked));
                }
            });
        });
        let next = if self.drivers.job.is_none() {
            let online = found.missing.iter().any(|m| m.fault.needs_driver() && !self.drivers.without.contains(&m.device.id));
            let clicked = kit::spread(ui, area.left, area.right, area.foot, &[("Save drivers", Look::Glass, true), ("Find online", Look::Glass, online), ("Put back", Look::Primary, found.back > 0)]);
            [Doing::Save, Doing::Online, Doing::PutBack].into_iter().zip(clicked).find(|(_, c)| *c).map(|(doing, _)| doing)
        } else {
            None
        };
        if let Some(why) = why {
            self.dialog = Some(Dialog::Trouble(why));
        }
        next
    }

    /// What's on the drive.
    fn saved_drivers(&mut self, ui: &mut Ui, area: Area) -> Option<Doing> {
        let (opened, list) = (self.opened, &self.book.drivers);
        let (mut gone, mut why) = (None, None);
        if list.is_empty() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, "Nothing saved yet", body(15.0), DIM, area.right - area.left);
        }
        scroll(ui, area, "saved drivers", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, list.len(), 60.0, opened, |ui, i, rect| {
                let (saved, mid) = (&list[i], rect.center().y);
                let bad = self.drivers.read.as_ref().and_then(|r| r.bad.iter().find(|(id, _)| *id == saved.id)).map(|(_, t)| t);
                kit::tile(ui, rect, 0.0);
                kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, mid), if saved.model.is_empty() { Glyph::Folder } else { Glyph::Pc });
                let mut right = rect.right() - PAD - 28.0;
                if remove(ui, pos2(rect.right() - PAD - 8.0, mid), ("driver", i)) {
                    gone = Some(saved.id.clone());
                }
                if let Some(bad) = bad {
                    let (go, edge) = kit::link(ui, pos2(right, mid), Id::unique(("bad driver", &saved.id)), "Details", 1.0);
                    right = edge - 4.0;
                    if go.clicked() {
                        why = Some(bad.clone());
                    }
                }
                let (said, ink) = match bad {
                    Some(_) => ("Can't be read".to_owned(), DANGER),
                    None => (format!("{}, {}, {}", plural(saved.count, "driver"), size_text(saved.size()), when::day_first(&saved.date)), DIM),
                };
                two_lines(ui, rect, rect.left() + 62.0, right, &saved.name, &said, ink);
            });
        });
        if self.drivers.job.is_some() {
            return None;
        }
        if let Some(why) = why {
            self.dialog = Some(Dialog::Trouble(why));
        } else if let Some(id) = gone {
            self.dialog = Some(Dialog::DeleteDrivers(id));
        } else if kit::spread(ui, area.left, area.right, area.foot, &[("Add drivers", Look::Primary, true)])[0] && !self.wait() {
            self.asks.push(Ask::Drivers);
        }
        None
    }
}
