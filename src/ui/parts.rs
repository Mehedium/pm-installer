//! Troubleshooting: the parts of a PC, each with its test and its fix, and the report about them.
//!
//! One test or step goes on at a time. What needs a person has its own page, in `hands`, and can go
//! on beside a test that runs by itself.

use super::{
    App, Area, Dialog, Msg, View,
    hands::Hands,
    kit::{self, DANGER, DIM, Look, TEXT, body, line},
    links::{progress_row, two_lines},
    pages::{HEAD, PAD, TOP, grid, heading, row, scroll},
};
use crate::{
    check::{
        self, Outcome, Part, Verdict,
        fix::{self, After, Did},
    },
    drivers::Here,
    shop::Places,
    trouble::Trouble,
    when, win,
};
use egui::{Align2, Id, Key, Rect, Ui, pos2, vec2};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// A test or a step that's going on by itself.
pub(super) struct Job {
    pub part: Part,
    /// Which step of its fix it is. None for a test.
    pub step: Option<usize>,
    pub said: String,
    pub share: Option<f32>,
    pub stop: Arc<AtomicBool>,
}

/// A fix that goes from step to step.
pub(super) struct Chain {
    pub part: Part,
    /// The step it's at. None while it first finds out whether there's anything to fix.
    pub at: Option<usize>,
    /// It goes on to the next one. Otherwise someone only wanted this one.
    pub all: bool,
    /// It waits for someone to say whether it works now.
    pub asking: bool,
}

pub(super) struct Checkup {
    pub here: Here,
    pub results: BTreeMap<Part, Outcome>,
    pub job: Option<Job>,
    /// Those that are tested by themselves once it's their turn.
    pub queue: VecDeque<Part>,
    /// Those someone goes through one after another, with the open one first.
    pub walk: VecDeque<Part>,
    pub open: Part,
    /// Shows its fix, and not its test.
    pub mending: bool,
    /// How each step went that was done.
    pub went: HashMap<(Part, usize), Result<Did, Trouble>>,
    pub chain: Option<Chain>,
    /// The step that shows all of what it said.
    pub shown: Option<usize>,
    /// What the report is called on the drive, once there's one.
    report: String,
    pub hands: Hands,
}

impl Default for Checkup {
    fn default() -> Checkup {
        Checkup { here: Here(Places::here().pretend), results: BTreeMap::new(), job: None, queue: VecDeque::new(), walk: VecDeque::new(), open: Part::Drivers, mending: false, went: HashMap::new(), chain: None, shown: None, report: String::new(), hands: Hands::default() }
    }
}

impl Checkup {
    /// Whether this part is being tested or fixed right now.
    fn at(&self, part: Part) -> Option<&Job> {
        self.job.as_ref().filter(|j| j.part == part)
    }
}

fn percent(share: Option<f32>) -> String {
    share.map_or(String::new(), |s| format!(", {:.0}%", s * 100.0))
}

impl App {
    // ───────────────────────────────────────────────────────── testing

    /// Tests a part that needs nobody, or puts it in the line.
    pub(super) fn test_part(&mut self, part: Part) {
        if self.checkup.job.is_some() {
            if self.checkup.at(part).is_none() && !self.checkup.queue.contains(&part) {
                self.checkup.queue.push_back(part);
            }
            return;
        }
        if !self.wait() {
            self.start_test(part);
        }
    }

    fn start_test(&mut self, part: Part) {
        let stop: Arc<AtomicBool> = Arc::default();
        self.checkup.job = Some(Job { part, step: None, said: "Testing".into(), share: None, stop: stop.clone() });
        let (here, work) = (self.checkup.here.clone(), self.folders.work.clone());
        self.spawn(move |send| {
            win::stay_awake(true);
            let outcome = check::run(part, &here, &work, &stop, &mut teller(send));
            win::stay_awake(false);
            send(Msg::Tested(part, Box::new(outcome)));
        });
    }

    pub(super) fn testing_on(&mut self, said: String, share: Option<f32>) {
        if let Some(job) = &mut self.checkup.job {
            (job.said, job.share) = (said, share);
        }
    }

    pub(super) fn tested(&mut self, part: Part, outcome: Outcome) {
        let Some(job) = self.checkup.job.take_if(|j| j.part == part) else { return };
        if job.stop.load(Ordering::Relaxed) {
            self.checkup.queue.clear();
            self.checkup.chain = None;
            return self.say("Cancelled");
        }
        if part == Part::Drivers {
            self.look_at_drivers();
        }
        let fixing = self.checkup.chain.as_ref().is_some_and(|c| c.part == part);
        self.note(part, outcome);
        if fixing {
            let works = self.checkup.results[&part].verdict == Verdict::Works;
            return self.helped(works);
        }
        self.next_test();
    }

    /// Goes on with the line. The load test needs the PC for itself, so it waits for the others.
    fn next_test(&mut self) {
        let alone = self.checkup.walk.is_empty();
        if self.checkup.job.is_none()
            && let Some(part) = self.checkup.queue.pop_front_if(|p| *p != Part::Speed || alone)
        {
            self.start_test(part);
        }
    }

    /// Writes down how a part is, here and on the drive.
    pub(super) fn note(&mut self, part: Part, outcome: Outcome) {
        self.checkup.results.insert(part, outcome);
        let pc = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
        let (date, time) = win::now();
        if self.checkup.report.is_empty() {
            self.checkup.report = format!("{pc} {} {date} {time}.txt", crate::logs::CHECKUP);
        }
        let (text, name, folders) = (check::report(&pc, &when::both(&date, &time), &self.checkup.results), self.checkup.report.clone(), self.folders.clone());
        self.spawn(move |_| {
            // Beside the exe, or on this PC when the drive is gone or write-protected.
            let put = |dir: std::path::PathBuf| std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(&name), &text));
            _ = put(folders.logs()).or_else(|_| put(folders.logs_here()));
        });
    }

    fn copy_report(&mut self) {
        let (date, time) = win::now();
        let pc = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
        self.ctx.copy_text(check::report(&pc, &when::both(&date, &time), &self.checkup.results));
        self.say("Copied");
    }

    /// Everything: what runs by itself in the background, and the rest one after another.
    fn test_all(&mut self) {
        if self.checkup.job.is_none() && self.wait() {
            return;
        }
        self.checkup.queue = check::ALONE.into();
        self.checkup.walk = check::TOGETHER.into();
        self.next_test();
        self.open_part(check::TOGETHER[0], false);
    }

    pub(super) fn next_in_walk(&mut self) {
        self.checkup.walk.pop_front();
        match self.checkup.walk.front() {
            Some(next) => self.open_part(*next, false),
            None => {
                self.go(View::Parts);
                self.next_test();
            }
        }
    }

    pub(super) fn open_part(&mut self, part: Part, mending: bool) {
        self.checkup.hands.stop();
        (self.checkup.open, self.checkup.mending, self.checkup.shown) = (part, mending, None);
        self.go(View::Part);
        if part == Part::Drivers {
            self.look_at_drivers();
        } else if !mending && !part.alone() {
            self.begin_hands(part);
        }
    }

    /// Leaves the page of a part. The camera and the like don't go on without it.
    pub(super) fn close_part(&mut self) {
        self.checkup.hands.stop();
        self.checkup.walk.clear();
        if self.checkup.chain.as_ref().is_some_and(|c| c.asking) {
            self.checkup.chain = None;
        }
        self.next_test();
    }

    // ───────────────────────────────────────────────────────── fixing

    /// Tries what may help, one step after another, until it works.
    pub(super) fn mend(&mut self, part: Part) {
        if self.wait() {
            return;
        }
        if part == Part::Drivers {
            return self.find_drivers();
        }
        self.checkup.went.retain(|(p, _), _| *p != part);
        self.checkup.shown = None;
        let known = self.checkup.results.get(&part);
        // Without a driver nothing else can help.
        let first = if known.is_some_and(|o| o.said == check::NO_DRIVER) { fix::steps(part).iter().position(|s| *s == fix::DRIVER).unwrap_or(0) } else { 0 };
        let known = known.is_some_and(|o| o.verdict == Verdict::Problem || o.said == check::NO_DRIVER);
        self.checkup.chain = Some(Chain { part, at: None, all: true, asking: false });
        if fix::after(part) == After::Test && !known { self.start_test(part) } else { self.step(first) }
    }

    /// Only this one.
    fn one_step(&mut self, part: Part, index: usize) {
        if self.wait() {
            return;
        }
        self.checkup.chain = Some(Chain { part, at: None, all: false, asking: false });
        self.step(index);
    }

    fn step(&mut self, index: usize) {
        let Some(chain) = &mut self.checkup.chain else { return };
        (chain.at, chain.asking) = (Some(index), false);
        let part = chain.part;
        if fix::steps(part)[index].ask.is_empty() { self.start_step(part, index) } else { self.dialog = Some(Dialog::Step(part, index)) }
    }

    pub(super) fn start_step(&mut self, part: Part, index: usize) {
        let step = &fix::steps(part)[index];
        let stop: Arc<AtomicBool> = Arc::default();
        self.checkup.job = Some(Job { part, step: Some(index), said: step.name.into(), share: None, stop: stop.clone() });
        self.checkup.went.remove(&(part, index));
        let (here, work) = (self.checkup.here.clone(), self.folders.work.clone());
        self.spawn(move |send| {
            win::stay_awake(true);
            let result = step.run(part, &here, &work, &stop, &mut teller(send));
            win::stay_awake(false);
            send(Msg::Stepped(part, index, Box::new(result)));
        });
    }

    /// Someone didn't want the step that was asked about.
    pub(super) fn refuse_step(&mut self) {
        self.checkup.chain = None;
    }

    pub(super) fn stepped(&mut self, part: Part, index: usize, result: Result<Did, Trouble>) {
        let Some(job) = self.checkup.job.take() else { return };
        if job.stop.load(Ordering::Relaxed) {
            self.checkup.chain = None;
            return self.say("Cancelled");
        }
        let (useless, restart) = (result.as_ref().map_or(true, |d| d.idle), result.as_ref().is_ok_and(|d| d.restart));
        if fix::after(part) == After::Nothing {
            self.checkup.shown = Some(index);
        }
        self.checkup.went.insert((part, index), result);
        if restart {
            // Nobody can tell before that whether it helped.
            self.checkup.chain = None;
            self.dialog = Some(Dialog::Restart);
            return;
        }
        match fix::after(part) {
            After::Nothing => self.checkup.chain = None,
            _ if useless => self.helped(false),
            After::Test => self.start_test(part),
            After::Ask => _ = self.checkup.chain.as_mut().map(|c| c.asking = true),
        }
    }

    /// Whether it works after the last step. Goes on to the next one if not.
    pub(super) fn helped(&mut self, works: bool) {
        let Some(chain) = self.checkup.chain.take() else { return };
        let (part, steps) = (chain.part, fix::steps(chain.part));
        let next = chain.at.map_or(0, |at| at + 1);
        if works {
            let fixed = chain.at.map(|at| steps[at].name);
            let known = self.checkup.results.get(&part).filter(|o| o.verdict == Verdict::Works).cloned();
            self.note(part, Outcome { fixed, ..known.unwrap_or_else(|| Outcome::works("")) });
            self.say(if fixed.is_some() { "It works now" } else { "It works already" });
        } else if chain.all && next < steps.len() {
            self.checkup.chain = Some(chain);
            return self.step(next);
        } else if chain.all && fix::after(part) != After::Nothing {
            // What the test found is still true.
            let found = self.checkup.results.get(&part).filter(|o| o.verdict == Verdict::Problem).cloned().unwrap_or_else(|| Outcome::problem(""));
            let said = [found.said.trim_end_matches('.'), fix::hopeless(part)].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ");
            self.note(part, Outcome { said, ..found });
        }
        self.next_test();
    }

    // ───────────────────────────────────────────────────────── all of them

    pub(super) fn parts_page(&mut self, ui: &mut Ui, area: Area) {
        self.tabs(ui, area);
        if !self.checkup.walk.is_empty() {
            // Someone left in the middle of it.
            self.checkup.walk.clear();
            self.next_test();
        }
        let opened = self.opened;
        let (mut test, mut fix, mut open) = (None, None, None);
        scroll(ui, area, "parts", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, check::ALL.len(), 60.0, opened, |ui, i, rect| {
                let part = check::ALL[i];
                let id = Id::unique(("part", part));
                let (r, h) = kit::touch(ui, id, rect, part.name(), true);
                kit::tile(ui, rect, h);
                let mid = rect.center().y;
                kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, mid), part.glyph());
                let mut right = rect.right() - PAD;
                if let Some(job) = self.checkup.at(part) {
                    kit::wave(ui, pos2(right - 70.0, mid), 70.0, i);
                    right -= 82.0;
                    two_lines(ui, rect, rect.left() + 62.0, right, part.name(), &format!("{}{}", job.said, percent(job.share)), DIM);
                } else {
                    let (go, edge) = kit::link(ui, pos2(right + 8.0, mid), id.with("fix"), "Fix", 1.0);
                    let (try_it, edge) = kit::link(ui, pos2(edge, mid), id.with("test"), "Test", 1.0);
                    right = edge - 4.0;
                    let (said, ink) = match self.checkup.results.get(&part) {
                        _ if self.checkup.queue.contains(&part) => ("Waits for its turn".to_owned(), DIM),
                        Some(one) => (one.short(), if one.verdict == Verdict::Problem { DANGER } else { DIM }),
                        None => (String::new(), DIM),
                    };
                    two_lines(ui, rect, rect.left() + 62.0, right, part.name(), &said, ink);
                    if go.clicked() {
                        return fix = Some(part);
                    } else if try_it.clicked() {
                        return test = Some(part);
                    }
                }
                if r.clicked() {
                    open = Some(part);
                }
            });
        });
        let some = !self.checkup.results.is_empty();
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[("Copy report", Look::Glass, some), ("Test everything", Look::Primary, self.checkup.queue.is_empty())]);
        if clicked[0] {
            self.copy_report();
        } else if clicked[1] {
            self.test_all();
        } else if let Some(part) = test {
            if part.alone() { self.test_part(part) } else { self.open_part(part, false) }
        } else if let Some(part) = fix {
            self.open_part(part, true);
        } else if let Some(part) = open {
            // While it's being fixed, that's what there is to see.
            let mending = self.checkup.at(part).is_some_and(|j| j.step.is_some());
            self.open_part(part, mending);
        }
    }

    // ───────────────────────────────────────────────────────── one of them

    pub(super) fn part_page(&mut self, ui: &mut Ui, area: Area) {
        let part = self.checkup.open;
        let keys = self.wants_keys();
        let back = heading(ui, area, part.name()) || (self.dialog.is_none() && !keys && ui.input(|i| i.key_pressed(Key::Escape))) || self.held_escape();
        if part == Part::Drivers {
            self.drivers_part(ui, area);
        } else {
            let rect = Rect::from_min_size(pos2(area.right - 184.0, HEAD - 18.0), vec2(184.0, 36.0));
            if kit::choice(ui, rect, "part view", &["Test", "Fix"], self.checkup.mending as usize).is_some() {
                // The rest of a round stays as it was.
                let walk = std::mem::take(&mut self.checkup.walk);
                self.open_part(part, !self.checkup.mending);
                self.checkup.walk = walk;
                return;
            }
            if self.checkup.mending {
                self.fix_side(ui, area, part);
            } else if part.alone() {
                self.test_side(ui, area, part);
            } else {
                self.hands_side(ui, area, part);
            }
        }
        if back && self.view == View::Part {
            self.close_part();
            self.back(View::Parts);
        }
    }

    /// What the test of a part has found that runs by itself.
    fn test_side(&mut self, ui: &mut Ui, area: Area, part: Part) {
        let wide = area.right - area.left;
        let running = self.checkup.at(part).filter(|j| j.step.is_none()).map(|j| (format!("{}{}", j.said, percent(j.share)), j.share, j.stop.clone()));
        let waits = self.checkup.queue.contains(&part);
        let known = self.checkup.results.get(&part).filter(|_| running.is_none() && !waits).cloned();
        let hidden = known.as_ref().is_some_and(|o| o.hidden);
        if self.checkup.hands.rattle.is_some() {
            return self.rattle_side(ui, area);
        }
        if let Some(one) = &known {
            let tile = Rect::from_min_size(pos2(area.left, TOP), vec2(wide, 60.0));
            verdict(ui, tile, one);
            if !one.more.is_empty() {
                let mut text = one.more.join("\n");
                kit::text_box(ui, Rect::from_min_max(pos2(area.left, tile.bottom() + 10.0), pos2(area.right, area.foot - 20.0)), &format!("found {part:?}"), &mut text, false);
            }
        } else if running.is_none() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, if waits { "Waits for its turn" } else { "Not tested" }, body(15.0), DIM, wide);
        }
        if let Some((said, share, stop)) = running {
            let middle = area.full.center();
            match share {
                Some(share) => kit::dots(ui, middle - vec2(99.0, 14.0), 198.0, share),
                None => kit::wave(ui, middle - vec2(99.0, 14.0), 198.0, 0),
            }
            line(ui, middle + vec2(0.0, 14.0), Align2::CENTER_CENTER, &said, body(15.0), DIM, wide);
            if kit::spread(ui, area.left, area.right, area.foot, &[("Cancel", Look::Glass, !stop.load(Ordering::Relaxed))])[0] {
                stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        let extra = match part {
            Part::Wifi if hidden => Some("Open the setting"),
            Part::Battery => Some("Check the plug"),
            _ => None,
        };
        let mut row = extra.map(|e| (e, Look::Glass, !waits)).into_iter().collect::<Vec<_>>();
        row.push(("Test", Look::Primary, !waits));
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &row);
        if clicked[row.len() - 1] {
            self.test_part(part);
        } else if clicked[0] {
            match part {
                Part::Wifi => self.open_location(),
                _ => self.begin_rattle(),
            }
        }
    }

    /// Windows' own setting. Turning it on is up to whoever sits there.
    fn open_location(&mut self) {
        #[cfg(feature = "dev")]
        if self.checkup.here.0.is_some() || cfg!(test) {
            return self.say("The real app would open Windows' setting now");
        }
        if let Err(e) = std::process::Command::new("explorer.exe").arg("ms-settings:privacy-location").spawn() {
            self.complain(Trouble::io("Windows' settings didn't open", &e));
        }
    }

    fn fix_side(&mut self, ui: &mut Ui, area: Area, part: Part) {
        let (steps, opened, wide) = (fix::steps(part), self.opened, area.right - area.left);
        let busy = self.checkup.job.is_some();
        let asking = self.checkup.chain.as_ref().is_some_and(|c| c.part == part && c.asking);
        let lone = steps.len() == 1;
        let (mut only, mut toggle, mut why) = (None, None, None);
        scroll(ui, area, &format!("steps {part:?}"), TOP, area.foot - if asking { 44.0 } else { 12.0 }, |ui| {
            for (i, step) in steps.iter().enumerate() {
                let went = self.checkup.went.get(&(part, i));
                let working = self.checkup.at(part).is_some_and(|j| j.step == Some(i));
                let said = match went {
                    Some(Ok(did)) => did.said.trim(),
                    Some(Err(t)) => t.why.as_str(),
                    None => "",
                };
                let more = matches!(went, Some(Ok(_))) && (said.lines().count() > 1 || kit::galley(ui.painter(), said, body(13.0), DIM).size().x > wide - 62.0 - 90.0);
                let open = more && self.checkup.shown == Some(i);
                let tall = if open { (said.lines().count() as f32 * 18.0 + 28.0).min(240.0) } else { 0.0 };
                let space = row(ui, area, 60.0 + tall + 10.0);
                let rect = Rect::from_min_size(space.min, vec2(wide, 60.0 + tall)).translate(vec2(0.0, kit::arrive(ui, opened, i)));
                let head = Rect::from_min_size(rect.min, vec2(wide, 60.0));
                let id = Id::unique(("step", part, i));
                // The one that's on its way comes into view, once.
                if working && ui.data(|d| d.get_temp(id)) != self.checkup.job.as_ref().map(|j| Arc::as_ptr(&j.stop) as usize) {
                    ui.data_mut(|d| d.insert_temp(id, self.checkup.job.as_ref().map_or(0, |j| Arc::as_ptr(&j.stop) as usize)));
                    ui.scroll_to_rect(space, Some(egui::Align::Center));
                }
                let touched = (more || matches!(went, Some(Err(_)))).then(|| kit::touch(ui, id, head, step.name, true));
                kit::tile(ui, rect, touched.as_ref().map_or(0.0, |t| t.1));
                let (mid, mark) = (head.center().y, pos2(rect.left() + PAD + 16.0, head.center().y));
                match went {
                    Some(Ok(_)) => kit::tick(ui.painter(), mark, TEXT),
                    Some(Err(_)) => kit::cross(ui.painter(), mark, DANGER),
                    None => kit::dash(ui.painter(), mark, DIM),
                }
                let edge = if working {
                    kit::wave(ui, pos2(rect.right() - PAD - 70.0, mid), 70.0, i);
                    rect.right() - PAD - 82.0
                } else if busy || asking || lone {
                    rect.right() - PAD
                } else {
                    let (go, edge) = kit::link(ui, pos2(rect.right() - PAD + 8.0, mid), id.with("run"), "Run", 1.0);
                    if go.clicked() {
                        only = Some(i);
                    }
                    edge - 4.0
                };
                let first = said.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
                two_lines(ui, head, rect.left() + 62.0, edge, step.name, if open { "" } else { first }, if matches!(went, Some(Err(_))) { DANGER } else { DIM });
                if open {
                    let mut text = said.to_owned();
                    kit::text_box(ui, Rect::from_min_max(pos2(rect.left() + PAD, head.bottom() - 2.0), rect.max - vec2(PAD, 14.0)), &format!("step {part:?} {i}"), &mut text, false);
                }
                if let Some((r, _)) = touched
                    && r.clicked()
                    && only.is_none()
                {
                    match went {
                        Some(Err(t)) => why = Some(t.clone()),
                        _ => toggle = Some(i),
                    }
                }
            }
            if let Some(one) = self.checkup.results.get(&part).filter(|o| !busy && !asking && o.verdict != Verdict::Untested) {
                let space = row(ui, area, 70.0);
                verdict(ui, Rect::from_min_size(space.min, vec2(wide, 60.0)), one);
            }
        });
        if let Some(i) = toggle {
            self.checkup.shown = if self.checkup.shown == Some(i) { None } else { Some(i) };
        }
        if let Some(why) = why {
            self.dialog = Some(Dialog::Trouble(why));
        }
        if let Some(job) = self.checkup.at(part) {
            // Its name is in its tile already.
            let name = job.step.map_or("", |i| steps[i].name);
            let one = self.checkup.chain.as_ref().filter(|c| c.all && !lone).zip(job.step).map(|(_, i)| format!("{} of {}", i + 1, steps.len()));
            let said = [Some(job.said.clone()).filter(|s| s != name), one, job.share.map(|s| format!("{:.0}%", s * 100.0))].into_iter().flatten().collect::<Vec<_>>().join(", ");
            if progress_row(ui, area, &said, job.share, job.stop.load(Ordering::Relaxed)) {
                job.stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        if asking {
            line(ui, pos2(area.full.center().x, area.foot - 24.0), Align2::CENTER_CENTER, "Does it work now?", body(15.0), TEXT, wide);
            let clicked = kit::spread(ui, area.left, area.right, area.foot, &[("No", Look::Glass, true), ("Yes", Look::Primary, true)]);
            if clicked[0] || clicked[1] {
                self.helped(clicked[1]);
            }
            return;
        }
        let extra = match part {
            Part::Windows => Some("Startup options"),
            Part::Speed => Some("Clean up"),
            _ => None,
        };
        let mut row = extra.map(|e| (e, Look::Glass, true)).into_iter().collect::<Vec<_>>();
        row.push((if lone { "Run" } else { "Fix" }, Look::Primary, !busy));
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &row);
        if clicked[row.len() - 1] && lone {
            self.one_step(part, 0);
        } else if clicked[row.len() - 1] {
            self.mend(part);
        } else if let Some(i) = only {
            self.one_step(part, i);
        } else if clicked[0] {
            match part {
                Part::Windows if !self.wait() => self.dialog = Some(Dialog::StartupOptions),
                Part::Speed => {
                    self.look_at_bloat();
                    self.over(View::Cleanup);
                }
                _ => {}
            }
        }
    }

    pub(super) fn startup_options(&mut self) {
        let (here, work) = (self.checkup.here.clone(), self.folders.work.clone());
        self.spawn(move |send| {
            if let Err(why) = fix::OPTIONS.run(Part::Windows, &here, &work, &AtomicBool::new(false), &mut |_, _| {}) {
                send(Msg::Wrong(Box::new(why)));
            }
        });
        #[cfg(feature = "dev")]
        self.say("The real app would restart the PC now");
    }
}

/// How a part is, over the whole width.
fn verdict(ui: &Ui, tile: Rect, one: &Outcome) {
    kit::tile(ui, tile, 0.0);
    let mark = pos2(tile.left() + PAD + 16.0, tile.center().y);
    match one.verdict {
        Verdict::Works => kit::tick(ui.painter(), mark, TEXT),
        Verdict::Problem => kit::cross(ui.painter(), mark, DANGER),
        Verdict::Untested => kit::dash(ui.painter(), mark, DIM),
    }
    let said = [one.fixed.map(|s| format!("Fixed: {}", s.to_lowercase())).unwrap_or_default(), one.said.clone()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ");
    let wide = tile.width() - 62.0 - PAD;
    let said = if said.is_empty() { one.verdict.name() } else { &said };
    kit::lines(ui, pos2(tile.left() + 62.0, tile.center().y), Align2::LEFT_CENTER, said, body(15.0), if one.verdict == Verdict::Problem { DANGER } else { TEXT }, wide, 2);
}

/// Tells how it goes, not more often than a slow PC can show.
fn teller<'a>(send: &'a dyn Fn(Msg)) -> impl FnMut(&str, Option<f32>) + 'a {
    let (mut last, mut at) = (None::<Instant>, String::new());
    move |now: &str, share: Option<f32>| {
        if now != at || last.is_none_or(|l| l.elapsed() > Duration::from_millis(100)) {
            last = Some(Instant::now());
            now.clone_into(&mut at);
            send(Msg::Testing(at.clone(), share));
        }
    }
}
