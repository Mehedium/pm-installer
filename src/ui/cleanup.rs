//! The clean up page: preinstalled apps and antivirus programs to remove, and the switches that make
//! a weak PC feel faster.

use super::{
    App, Area, Dialog, Msg, View,
    kit::{self, DIM, Look, TEXT, body, line, semi},
    links::{progress_row, two_lines},
    pages::{HEAD, PAD, TOP, grid, heading, plural, row, scroll},
    sync::together,
};
use crate::{
    bloat::{self, Bloat, Gone},
    files::size_text,
    installer,
    pc::{Disk, Pc},
    shop::Places,
    specs::Glyph,
    speed::{self, State, Switch},
    trouble::Trouble,
    win,
};
use egui::{Align2, Id, Key, Rect, Ui, pos2, vec2};
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Cleanup {
    pub places: Places,
    /// Shows the switches.
    pub speed: bool,
    /// What can be removed, once that's known.
    pub list: Option<Vec<Bloat>>,
    /// Windows didn't say which preinstalled apps there are.
    pub unsure: bool,
    looking: bool,
    pub picked: BTreeSet<String>,
    pub state: Option<State>,
    /// Switches that are still on their way. What Windows says about them counts after the last.
    switching: usize,
    /// What's being removed, and how much is done.
    pub job: Option<(String, Option<f32>)>,
    pub stop: Arc<AtomicBool>,
}

impl Default for Cleanup {
    fn default() -> Cleanup {
        Cleanup { places: Places::here(), speed: false, list: None, unsure: false, looking: false, picked: BTreeSet::new(), state: None, switching: 0, job: None, stop: Arc::default() }
    }
}

/// One switch changes at a time, since each one adds to the same note.
static ONE: Mutex<()> = Mutex::new(());

/// What would help this PC more than any switch, and why.
fn advice(pc: &Pc) -> Option<(&'static str, String)> {
    // Some of the memory often belongs to the graphics, so Windows has a little less.
    let memory = pc.memory_gb.ceil();
    match (pc.disk == Disk::Hdd, memory <= 4.0) {
        (true, true) => Some(("An SSD and more memory would help most", format!("This PC has a hard disk and {memory} GB of memory"))),
        (true, false) => Some(("An SSD would help most", "This PC has a hard disk".into())),
        (false, true) => Some(("More memory would help most", format!("This PC has {memory} GB"))),
        (false, false) => None,
    }
}

impl App {
    pub(super) fn open_cleanup(&mut self) {
        self.cleanup.speed = false;
        self.go(View::Cleanup);
    }

    /// Looks at the PC again. What's known stays on the page until then.
    pub(super) fn look_at_bloat(&mut self) {
        if self.cleanup.job.is_some() || std::mem::replace(&mut self.cleanup.looking, true) {
            return;
        }
        let (places, work) = (self.cleanup.places.clone(), self.folders.work.clone());
        self.spawn(move |send| {
            {
                let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
                send(Msg::Speed(Box::new(speed::look(&places)), None));
            }
            let (list, trouble) = bloat::look(&places, &work);
            send(Msg::Bloat(list, trouble));
        });
    }

    pub(super) fn bloat_seen(&mut self, list: Vec<Bloat>, trouble: Option<Trouble>) {
        let first = self.cleanup.list.is_none();
        self.cleanup.looking = false;
        self.cleanup.unsure = trouble.is_some();
        self.cleanup.picked.retain(|name| list.iter().any(|b| b.name == *name));
        self.cleanup.list = Some(list);
        if first && self.view == View::Cleanup && !self.cleanup.speed {
            self.opened = super::ctx_time(&self.ctx);
        }
        if let Some(why) = trouble {
            self.complain(why);
        }
    }

    /// What was picked, in the order of the page.
    fn picked_bloat(&self) -> Vec<Bloat> {
        self.cleanup.list.iter().flatten().filter(|b| self.cleanup.picked.contains(&b.name)).cloned().collect()
    }

    /// The question before anything is removed.
    pub(super) fn removal_question(&self) -> (String, String) {
        const BACK: &str = "If the owner of this PC paid for it, they need the license to get it back.";
        let picked = self.picked_bloat();
        if let [one] = &picked[..] {
            let body = if one.is_antivirus() { format!("It opens its own uninstaller. {BACK}") } else { "New accounts on this PC won't get it either. It can usually be installed again from the Microsoft Store.".into() };
            return (format!("Remove {}?", one.name), body);
        }
        let own: Vec<&str> = picked.iter().filter(|b| b.is_antivirus()).map(|b| b.name.as_str()).collect();
        let mut body = Vec::new();
        if own.len() < picked.len() {
            body.push("New accounts on this PC won't get them either. Most can be installed again from the Microsoft Store.".to_owned());
        }
        match own[..] {
            [] => {}
            [one] => body.push(format!("{one} opens its own uninstaller. {BACK}")),
            _ => body.push(format!("Each antivirus opens its own uninstaller. {}", BACK.replace("for it", "for one"))),
        }
        (format!("Remove {}?", plural(picked.len(), "app")), body.join("\n\n"))
    }

    pub(super) fn remove_bloat(&mut self) {
        let what = self.picked_bloat();
        if what.is_empty() || self.wait() {
            return;
        }
        let stop: Arc<AtomicBool> = Arc::default();
        self.cleanup.stop = stop.clone();
        self.cleanup.job = Some((format!("Removing {}", what[0].name), None));
        let (places, work) = (self.cleanup.places.clone(), self.folders.work.clone());
        self.spawn(move |send| {
            win::stay_awake(true);
            let gone = bloat::remove(&places, &what, &work, &stop, &mut |now, share| send(Msg::Removing(now.to_owned(), share)));
            win::stay_awake(false);
            send(Msg::Installed(installer::installed()));
            send(Msg::Removed(Box::new(gone)));
        });
    }

    pub(super) fn removing(&mut self, now: String, done: Option<f32>) {
        if let Some((said, share)) = &mut self.cleanup.job {
            (*said, *share) = (now, done);
        }
    }

    pub(super) fn removed(&mut self, gone: Gone) {
        self.cleanup.job = None;
        self.cleanup.picked.retain(|name| !gone.removed.contains(name));
        match &gone.removed[..] {
            [] if gone.stopped => self.say("Cancelled"),
            [] => {}
            [one] => self.say(format!("{one} removed")),
            all => self.say(format!("{} removed", plural(all.len(), "app"))),
        }
        if gone.restart {
            self.dialog = Some(Dialog::Restart);
        }
        let count = gone.troubles.len();
        if let Some(why) = together(gone.troubles, &format!("{} couldn't be removed", plural(count, "app")), "", "Restart the PC and try again.") {
            self.complain(why);
        }
        // Without another antivirus, Windows Defender turns itself on.
        self.look_around_guard();
        self.look_at_bloat();
    }

    /// Turns something on or off. The page shows it at once.
    fn flip(&mut self, what: Switch, on: bool) {
        if self.wait() {
            return;
        }
        let Some(state) = &mut self.cleanup.state else { return };
        match &what {
            Switch::Effects => state.effects = Some(on),
            Switch::CleanUp => state.clean_up = Some(on),
            Switch::Hibernation => state.hibernation = Some(on),
            Switch::Startup(name) => state.startup.iter_mut().filter(|s| s.name == *name).for_each(|s| s.on = on),
        }
        self.cleanup.switching += 1;
        let places = self.cleanup.places.clone();
        self.spawn(move |send| {
            let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
            let trouble = speed::set(&places, &what, on).err();
            send(Msg::Speed(Box::new(speed::look(&places)), Some(trouble)));
        });
    }

    /// How the switches are. The second part is there after one was used, with what went wrong.
    pub(super) fn speed_seen(&mut self, state: State, switched: Option<Option<Trouble>>) {
        if let Some(trouble) = switched {
            self.cleanup.switching -= 1;
            if let Some(why) = trouble {
                self.complain(why);
            }
        }
        if self.cleanup.switching == 0 {
            self.cleanup.state = Some(state);
        }
    }

    /// Before the app closes, a switch that was just used has to get its note.
    pub(super) fn switching(&self) -> bool {
        self.cleanup.switching > 0
    }

    pub(super) fn cleanup_page(&mut self, ui: &mut Ui, area: Area) {
        let back = heading(ui, area, "Clean up") || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        let rect = Rect::from_min_size(pos2(area.right - 184.0, HEAD - 18.0), vec2(184.0, 36.0));
        if kit::choice(ui, rect, "clean up view", &["Remove", "Speed"], self.cleanup.speed as usize).is_some() {
            self.cleanup.speed ^= true;
            self.opened = super::ctx_time(&self.ctx);
        }
        if self.cleanup.speed { self.speed_view(ui, area) } else { self.bloat_view(ui, area) }
        if let Some((said, share)) = &self.cleanup.job
            && progress_row(ui, area, said, *share, self.cleanup.stop.load(Ordering::Relaxed))
        {
            self.cleanup.stop.store(true, Ordering::Relaxed);
        }
        if back {
            self.back(View::Commands);
        }
    }

    /// What can go, with nothing ticked until someone does.
    fn bloat_view(&mut self, ui: &mut Ui, area: Area) {
        let (opened, wide) = (self.opened, area.right - area.left);
        let Some(list) = &self.cleanup.list else {
            kit::wave(ui, area.full.center() - vec2(99.0, 0.0), 198.0, 0);
            return;
        };
        let busy = self.cleanup.job.is_some();
        let (own, apps): (Vec<&Bloat>, Vec<&Bloat>) = list.iter().partition(|b| b.is_antivirus());
        let picked = &mut self.cleanup.picked;
        if list.is_empty() {
            let said = if self.cleanup.unsure { "The preinstalled apps couldn't be listed" } else { "Nothing to remove" };
            line(ui, area.full.center(), Align2::CENTER_CENTER, said, body(15.0), DIM, wide);
        }
        scroll(ui, area, "bloat", TOP - 12.0, area.foot - 12.0, |ui| {
            for (name, group) in [("Antivirus", own), ("Preinstalled apps", apps)] {
                if group.is_empty() {
                    continue;
                }
                let mid = row(ui, area, 42.0).top() + 22.0;
                line(ui, pos2(area.left, mid), Align2::LEFT_CENTER, name, semi(14.0), DIM, wide - 120.0);
                // An antivirus is always a choice of its own.
                if group.len() > 1 && !group[0].is_antivirus() && !busy {
                    let every = group.iter().all(|b| picked.contains(&b.name));
                    if kit::link(ui, pos2(area.right + 8.0, mid), Id::unique("all bloat"), if every { "Unselect all" } else { "Select all" }, 1.0).0.clicked() {
                        for one in &group {
                            if every { picked.remove(&one.name) } else { picked.insert(one.name.clone()) };
                        }
                    }
                }
                grid(ui, area, group.len(), 48.0, opened, |ui, i, rect| {
                    let (name, mid) = (&group[i].name, rect.center().y);
                    let id = Id::unique(("bloat", name));
                    let (r, h) = kit::touch(ui, id, rect, name, !busy);
                    kit::tile(ui, rect, h);
                    kit::checkbox(ui, id, pos2(rect.right() - PAD - 10.0, mid), picked.contains(name));
                    line(ui, pos2(rect.left() + PAD, mid), Align2::LEFT_CENTER, name, body(15.0), TEXT, rect.width() - 2.0 * PAD - 32.0);
                    if r.clicked() && !picked.remove(name) {
                        picked.insert(name.clone());
                    }
                });
            }
        });
        if busy || list.is_empty() {
            return;
        }
        let text = if picked.is_empty() { "Remove".to_owned() } else { format!("Remove {}", plural(picked.len(), "app")) };
        if kit::spread(ui, area.left, area.right, area.foot, &[(&text, Look::Primary, !picked.is_empty())])[0] && !self.wait() {
            self.dialog = Some(Dialog::RemoveApps);
        }
    }

    fn speed_view(&mut self, ui: &mut Ui, area: Area) {
        let (opened, wide) = (self.opened, area.right - area.left);
        let Some(state) = &self.cleanup.state else {
            kit::wave(ui, area.full.center() - vec2(99.0, 0.0), 198.0, 0);
            return;
        };
        let mut flipped = None;
        let foot = if self.cleanup.job.is_some() { area.foot - 12.0 } else { area.foot + kit::PILL_H };
        let mut tile = |ui: &mut Ui, rect: Rect, name: &str, about: &str, on: bool, what: Switch| {
            let (r, h) = kit::touch(ui, Id::unique(("speed", name)), rect, name, true);
            kit::tile(ui, rect, h);
            let right = pos2(rect.right() - PAD, rect.center().y);
            two_lines(ui, rect, rect.left() + PAD, right.x - 52.0, name, about, DIM);
            if kit::switch(ui, right, name, on).clicked() || r.clicked() {
                flipped = Some((what, !on));
            }
        };
        scroll(ui, area, "speed", TOP - 12.0, foot, |ui| {
            if let Some((what, why)) = advice(&self.pc) {
                row(ui, area, 12.0);
                grid(ui, area, 1, 60.0, opened, |ui, _, rect| {
                    let rect = Rect::from_min_size(rect.min, vec2(wide, 60.0));
                    kit::tile(ui, rect, 0.0);
                    kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), if self.pc.disk == Disk::Hdd { Glyph::HardDisk } else { Glyph::Memory });
                    two_lines(ui, rect, rect.left() + 62.0, rect.right() - PAD, what, &why, DIM);
                });
            }
            let head = |ui: &mut Ui, text: &str| {
                let top = row(ui, area, 42.0).top();
                line(ui, pos2(area.left, top + 22.0), Align2::LEFT_CENTER, text, semi(14.0), DIM, wide);
            };
            let saves = format!("Saves {}, ends Hibernate", size_text(speed::saved(self.pc.memory_gb.ceil())));
            let windows: Vec<(&str, &str, bool, Switch)> = [
                ("Fewer effects", "No animations or transparency", state.effects, Switch::Effects),
                ("Monthly clean-up", "Temporary files and the recycle bin", state.clean_up, Switch::CleanUp),
                ("Smaller hibernation file", &saves, state.hibernation, Switch::Hibernation),
            ]
            .into_iter()
            .filter_map(|(name, about, on, what)| Some((name, about, on?, what)))
            .collect();
            if !windows.is_empty() {
                head(ui, "Windows");
                grid(ui, area, windows.len(), 60.0, opened, |ui, i, rect| {
                    let (name, about, on, what) = &windows[i];
                    tile(ui, rect, name, about, *on, what.clone());
                });
            }
            if !state.startup.is_empty() {
                head(ui, "Starts with Windows");
                grid(ui, area, state.startup.len(), 48.0, opened, |ui, i, rect| {
                    let one = &state.startup[i];
                    tile(ui, rect, &one.name, "", one.on, Switch::Startup(one.name.clone()));
                });
            }
            if state.effects.is_none() {
                let mid = row(ui, area, 42.0).center().y;
                line(ui, pos2(area.left, mid), Align2::LEFT_CENTER, "Another account is signed in. Its own settings can't be changed from here.", body(13.0), DIM, wide);
            }
        });
        if let Some((what, on)) = flipped {
            self.flip(what, on);
        }
    }
}
