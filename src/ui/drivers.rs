//! The part of Troubleshooting about drivers: what doesn't work on this PC for want of one, and
//! getting them online.

use super::{
    App, Area, Dialog, Msg, View,
    kit::{self, DANGER, DIM, Look, TEXT, body, line},
    links::{progress_row, two_lines},
    pages::{PAD, TOP, grid, plural, row, scroll},
    sync::together,
};
use crate::{
    check,
    devices::Fault,
    drivers::{self, Came, Found, Missing},
    specs::Glyph,
    trouble::Trouble,
    win,
};
use egui::{Align2, Color32, Id, Rect, Ui, pos2, vec2};
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Drivers {
    pub found: Option<Found>,
    pub looking: bool,
    /// Something changed while it was looking.
    again: bool,
    /// What's going on, and how much is done if that's known.
    pub job: Option<(String, Option<f32>)>,
    pub stop: Arc<AtomicBool>,
    /// The devices that Windows Update has nothing for.
    pub without: HashSet<String>,
    /// When the network was last looked at.
    checked: Option<Instant>,
}

/// What a device needs, in a few words.
fn state(missing: &Missing, asked: bool) -> (&'static str, Color32) {
    match missing.fault {
        Fault::Restart => ("needs a restart", TEXT),
        Fault::Off => ("turned off", DIM),
        Fault::Waiting => ("waits for another device", DIM),
        Fault::Broken => ("may be broken", DANGER),
        _ if asked => ("no driver to find", DANGER),
        Fault::Driver => ("driver doesn't start", DIM),
        Fault::Basic => ("no driver of its own", DIM),
        Fault::NoDriver => ("no driver", DIM),
    }
}

impl App {
    fn on_drivers(&self) -> bool {
        self.view == View::Part && self.checkup.open == check::Part::Drivers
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
        let here = self.checkup.here.clone();
        self.spawn(move |send| send(Msg::Devices(Box::new(drivers::look(&here)))));
    }

    pub(super) fn devices_seen(&mut self, found: Found) {
        let first = self.drivers.found.is_none();
        self.drivers.looking = false;
        let outcome = check::missing(&found);
        if self.checkup.results.get(&check::Part::Drivers).is_none_or(|o| (o.verdict, &o.more) != (outcome.verdict, &outcome.more)) {
            self.note(check::Part::Drivers, outcome);
        }
        self.drivers.found = Some(found);
        if first && self.on_drivers() {
            self.opened = super::ctx_time(&self.ctx);
        }
        if std::mem::take(&mut self.drivers.again) {
            self.look_at_drivers();
        }
    }

    /// Something was plugged in, or a device got its driver.
    pub fn devices_changed(&mut self) {
        if self.on_drivers() {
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
            let here = self.checkup.here.clone();
            self.spawn(move |send| {
                if here.network().0 {
                    send(Msg::Connected);
                }
            });
        }
    }

    pub(super) fn find_drivers(&mut self) {
        if self.wait() {
            return;
        }
        let stop: Arc<AtomicBool> = Arc::default();
        self.drivers.stop = stop.clone();
        self.drivers.job = Some(("Asking Windows Update".into(), None));
        let (here, work) = (self.checkup.here.clone(), self.folders.work.clone());
        self.spawn(move |send| {
            win::stay_awake(true);
            let mut last = None::<(Instant, String)>;
            let came = drivers::online(&here, |d| d.fault().is_some_and(Fault::needs_driver), &work, &stop, &mut |now, share| {
                if last.as_ref().is_none_or(|(at, said)| said != now || at.elapsed() > Duration::from_millis(100)) {
                    last = Some((Instant::now(), now.to_owned()));
                    send(Msg::Driving(now.to_owned(), share));
                }
            });
            win::stay_awake(false);
            send(Msg::Driven(Box::new(came)));
        });
    }

    pub(super) fn driving(&mut self, now: String, done: Option<f32>) {
        if let Some((said, share)) = &mut self.drivers.job {
            (*said, *share) = (now, done);
        }
    }

    pub(super) fn driven(&mut self, came: Result<Came, Trouble>) {
        if self.drivers.job.take().is_none() {
            return;
        }
        match came {
            Err(_) if self.drivers.stop.load(Ordering::Relaxed) => self.say("Cancelled"),
            Err(why) => self.complain(why),
            Ok(came) => {
                self.drivers.without.extend(came.without);
                match came.added {
                    0 if came.stopped => self.say("Cancelled"),
                    0 if !came.troubles.is_empty() => {}
                    0 => self.say("Windows Update has no driver for them"),
                    n => self.say(format!("{} installed", plural(n, "driver"))),
                }
                if came.restart {
                    self.dialog = Some(Dialog::Restart);
                }
                let count = came.troubles.len();
                if let Some(why) = together(came.troubles, &format!("{} couldn't be installed", plural(count, "driver")), "", "Restart the PC and try again. If it keeps happening, get them from the maker of the PC.") {
                    self.complain(why);
                }
            }
        }
        self.look_at_drivers();
    }

    pub(super) fn drivers_part(&mut self, ui: &mut Ui, area: Area) {
        self.watch_network();
        if self.drivers.found.is_none() && !self.drivers.looking {
            self.look_at_drivers();
        }
        let find = self.missing_drivers(ui, area);
        if let Some((said, share)) = &self.drivers.job {
            if progress_row(ui, area, said, *share, self.drivers.stop.load(Ordering::Relaxed)) {
                self.drivers.stop.store(true, Ordering::Relaxed);
            }
        } else if find {
            self.find_drivers();
        }
    }

    /// What doesn't work here. Returns whether to look for drivers online.
    fn missing_drivers(&mut self, ui: &mut Ui, area: Area) -> bool {
        let Some(found) = &self.drivers.found else {
            kit::wave(ui, area.full.center() - vec2(99.0, 0.0), 198.0, 0);
            return false;
        };
        let (opened, wide) = (self.opened, area.right - area.left);
        let mut why = None;
        if found.missing.is_empty() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, "Every device has a working driver", body(15.0), DIM, wide);
        }
        scroll(ui, area, "drivers", TOP, area.foot - 12.0, |ui| {
            if !found.connected && !found.wifi {
                const HOW: &str = "Connect an Android phone with a USB cable. In the settings of the phone, search for \"tethering\" and turn on USB tethering.";
                let tall = 44.0 + kit::height(ui, HOW, body(13.0), wide - 62.0 - PAD);
                let rect = row(ui, area, tall + 10.0);
                let rect = Rect::from_min_size(rect.min, vec2(wide, tall)).translate(vec2(0.0, kit::arrive(ui, opened, 0)));
                kit::tile(ui, rect, 0.0);
                kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), Glyph::Network);
                line(ui, pos2(rect.left() + 62.0, rect.top() + 20.0), Align2::LEFT_CENTER, "No Wi-Fi and no cable", body(15.0), TEXT, wide - 62.0 - PAD);
                kit::words(ui, pos2(rect.left() + 62.0, rect.top() + 32.0), HOW, body(13.0), DIM, wide - 62.0 - PAD);
            }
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
        let find = self.drivers.job.is_none() && {
            let online = found.missing.iter().any(|m| m.fault.needs_driver() && !self.drivers.without.contains(&m.device.id));
            kit::spread(ui, area.left, area.right, area.foot, &[("Find online", Look::Primary, online)])[0]
        };
        if let Some(why) = why {
            self.dialog = Some(Dialog::Trouble(why));
        }
        find
    }
}
