//! Troubleshooting: the parts of a PC, each with its test and its fix, and the report about them.
//!
//! One test or step goes on at a time. None of them needs anyone to stay on the page.

use super::{
    App, Area, Dialog, Msg, View,
    kit::{self, CAUTION, DANGER, DIM, Look, TEXT, body, line, semi},
    links::{progress_row, two_lines},
    pages::{HEAD, PAD, TOP, grid, heading, row, scroll},
};
use crate::{
    check::{
        self, Outcome, Part, Verdict,
        fix::{self, Did},
    },
    drivers::Here,
    shop::Places,
    trouble::Trouble,
    when, win,
};
use egui::{Align2, Color32, Id, Key, Rect, Ui, pos2, vec2};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// A test or a step that's going on.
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
    /// How the part was before anything was done.
    pub was: Verdict,
}

pub(super) struct Checkup {
    pub here: Here,
    pub results: BTreeMap<Part, Outcome>,
    pub job: Option<Job>,
    /// Those that are tested once it's their turn.
    pub queue: VecDeque<Part>,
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
    /// How often the report was to be saved, and which of those is on the drive.
    saves: (u32, Arc<Mutex<u32>>),
}

impl Default for Checkup {
    fn default() -> Checkup {
        Checkup { here: Here(Places::here().pretend), results: BTreeMap::new(), job: None, queue: VecDeque::new(), open: Part::Drivers, mending: false, went: HashMap::new(), chain: None, shown: None, report: String::new(), saves: Default::default() }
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

    /// Tests a part, or puts it in the line.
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
        let before = self.checkup.results.get(&part).map(|o| o.verdict);
        let now = outcome.verdict;
        self.note(part, outcome);
        if let Some(chain) = self.checkup.chain.as_mut().filter(|c| c.part == part) {
            if chain.at.is_none() {
                chain.was = now;
            }
            // Weak Wi-Fi is better than none at all.
            let works = now == Verdict::Good || now == Verdict::Caution && chain.was == Verdict::Bad;
            return self.helped(works);
        }
        // Someone who only wanted this one sees at once what became of it.
        if before != Some(now) && self.view == View::Part && self.checkup.open == part {
            self.opened = super::ctx_time(&self.ctx);
        }
        self.next_test();
    }

    fn next_test(&mut self) {
        if self.checkup.job.is_none()
            && let Some(part) = self.checkup.queue.pop_front()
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
        self.checkup.saves.0 += 1;
        let (this, saved) = (self.checkup.saves.0, self.checkup.saves.1.clone());
        self.spawn(move |_| {
            // What a test found and what fixed it come right after each other. The older one may
            // get here last, and must not take the place of the newer one.
            let mut saved = saved.lock().unwrap_or_else(|e| e.into_inner());
            if *saved > this {
                return;
            }
            *saved = this;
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

    /// Whether the report is on the drive as it is now.
    #[cfg(all(test, feature = "dev"))]
    pub fn saved(&self) -> bool {
        Arc::strong_count(&self.checkup.saves.1) == 1
    }

    /// All of them, one after another.
    fn test_all(&mut self) {
        if self.checkup.job.is_none() && self.wait() {
            return;
        }
        let now = self.checkup.job.as_ref().map(|j| j.part);
        self.checkup.queue = check::ORDER.into_iter().filter(|p| Some(*p) != now).collect();
        self.next_test();
    }

    pub(super) fn open_part(&mut self, part: Part, mending: bool) {
        (self.checkup.open, self.checkup.mending, self.checkup.shown) = (part, mending, None);
        self.go(View::Part);
        if part == Part::Drivers {
            self.look_at_drivers();
        }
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
        let was = known.map_or(Verdict::Untested, |o| o.verdict);
        let known = known.is_some_and(|o| o.verdict.wrong() || o.said == check::NO_DRIVER);
        self.checkup.chain = Some(Chain { part, at: None, all: true, was });
        if fix::tells(part) && !known { self.start_test(part) } else { self.step(first) }
    }

    /// Only this one.
    fn one_step(&mut self, part: Part, index: usize) {
        if self.wait() {
            return;
        }
        let was = self.checkup.results.get(&part).map_or(Verdict::Untested, |o| o.verdict);
        self.checkup.chain = Some(Chain { part, at: None, all: false, was });
        self.step(index);
    }

    fn step(&mut self, index: usize) {
        let Some(chain) = &mut self.checkup.chain else { return };
        chain.at = Some(index);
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
        let last = index + 1 == fix::steps(part).len();
        if !fix::tells(part) {
            self.checkup.shown = Some(index);
        }
        self.checkup.went.insert((part, index), result);
        if restart {
            // Nobody can tell before that whether it helped.
            self.checkup.chain = None;
            self.dialog = Some(Dialog::Restart);
            return;
        }
        if useless && fix::tells(part) {
            self.helped(false);
        } else if fix::tells(part) {
            self.start_test(part);
        } else if self.checkup.chain.as_ref().is_some_and(|c| c.all && !last) {
            self.step(index + 1);
        } else {
            self.checkup.chain = None;
        }
    }

    /// Whether it works after the last step. Goes on to the next one if not.
    pub(super) fn helped(&mut self, works: bool) {
        let Some(chain) = self.checkup.chain.take() else { return };
        let (part, steps) = (chain.part, fix::steps(chain.part));
        let next = chain.at.map_or(0, |at| at + 1);
        if works {
            let fixed = chain.at.map(|at| steps[at].name);
            let known = self.checkup.results.get(&part).cloned().unwrap_or_default();
            self.note(part, Outcome { fixed, ..known });
            self.say(if fixed.is_some() { "It works now" } else { "It works already" });
        } else if chain.all && next < steps.len() {
            self.checkup.chain = Some(chain);
            return self.step(next);
        } else if chain.all
            && let Some(found) = self.checkup.results.get(&part).filter(|o| o.verdict == Verdict::Bad).cloned()
        {
            // What the test found is still true.
            self.note(part, Outcome { todo: fix::hopeless(part).into(), ..found });
        }
        self.next_test();
    }

    // ───────────────────────────────────────────────────────── all of them

    pub(super) fn parts_page(&mut self, ui: &mut Ui, area: Area) {
        self.tabs(ui, area);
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
                        Some(one) => (one.short(), ink(one.verdict).unwrap_or(DIM)),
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
            self.test_part(part);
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
        let back = heading(ui, area, part.name()) || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        if part == Part::Drivers {
            self.drivers_part(ui, area);
        } else {
            let rect = Rect::from_min_size(pos2(area.right - 184.0, HEAD - 18.0), vec2(184.0, 36.0));
            if kit::choice(ui, rect, "part view", &["Test", "Fix"], self.checkup.mending as usize).is_some() {
                return self.open_part(part, !self.checkup.mending);
            }
            if self.checkup.mending {
                self.fix_side(ui, area, part);
            } else {
                self.test_side(ui, area, part);
            }
        }
        if back && self.view == View::Part {
            self.back(View::Parts);
        }
    }

    /// What the test of a part has found.
    fn test_side(&mut self, ui: &mut Ui, area: Area, part: Part) {
        let wide = area.right - area.left;
        let running = self.checkup.at(part).filter(|j| j.step.is_none()).map(|j| (format!("{}{}", j.said, percent(j.share)), j.share, j.stop.clone()));
        let waits = self.checkup.queue.contains(&part);
        let known = self.checkup.results.get(&part).filter(|_| running.is_none() && !waits).cloned();
        let hidden = known.as_ref().is_some_and(|o| o.hidden);
        if let Some(one) = &known {
            let tile = Rect::from_min_size(pos2(area.left, TOP), vec2(wide, verdict_height(ui, one, wide)));
            verdict(ui, tile, one);
            if !one.more.is_empty() {
                let mut text = one.more.join("\n");
                let top = tile.bottom() + 10.0;
                let bottom = (top + kit::text_box_height(ui, &text, wide)).min(area.foot - 20.0);
                kit::text_box(ui, Rect::from_min_max(pos2(area.left, top), pos2(area.right, bottom)), &format!("found {part:?}"), &mut text, false);
            }
        } else if running.is_none() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, if waits { "Waits for its turn" } else { "Not tested" }, body(15.0), DIM, wide);
        }
        if let Some((said, share, stop)) = running {
            if progress_row(ui, area, &said, share, stop.load(Ordering::Relaxed)) {
                stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        let mut row = if hidden { vec![("Open the setting", Look::Glass, !waits)] } else { Vec::new() };
        row.push(("Test", Look::Primary, !waits));
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &row);
        if clicked[row.len() - 1] {
            self.test_part(part);
        } else if clicked[0] {
            self.open_location();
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
        let lone = steps.len() == 1;
        let (mut only, mut toggle, mut why) = (None, None, None);
        scroll(ui, area, &format!("steps {part:?}"), TOP, area.foot - 12.0, |ui| {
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
                } else if busy || lone {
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
            if let Some(one) = self.checkup.results.get(&part).filter(|o| !busy && o.verdict != Verdict::Untested) {
                let tall = verdict_height(ui, one, wide);
                let space = row(ui, area, tall + 10.0);
                verdict(ui, Rect::from_min_size(space.min, vec2(wide, tall)), one);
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

/// The colour of what needs someone. None for what's fine or unknown.
fn ink(verdict: Verdict) -> Option<Color32> {
    match verdict {
        Verdict::Bad => Some(DANGER),
        Verdict::Caution => Some(CAUTION),
        Verdict::Good | Verdict::Untested => None,
    }
}

/// How tall the tile of a verdict is.
fn verdict_height(ui: &Ui, one: &Outcome, wide: f32) -> f32 {
    let wide = wide - 62.0 - PAD;
    let advice = one.advice();
    let more = if advice.is_empty() { 0.0 } else { kit::height(ui, &advice, body(14.0), wide) + 6.0 };
    (kit::height(ui, &one.headline(), semi(15.0), wide) + more + 32.0).max(60.0)
}

/// How a part is, over the whole width: how good, what was found, what that means and what to do.
fn verdict(ui: &Ui, tile: Rect, one: &Outcome) {
    kit::tile(ui, tile, 0.0);
    let (left, wide, colour) = (tile.left() + 62.0, tile.width() - 62.0 - PAD, ink(one.verdict).unwrap_or(TEXT));
    let (title, advice) = (one.headline(), one.advice());
    let first = kit::height(ui, &title, semi(15.0), wide);
    let y = if advice.is_empty() { tile.center().y - first / 2.0 } else { tile.top() + 16.0 };
    let mark = pos2(tile.left() + PAD + 16.0, y + 9.0);
    match one.verdict {
        Verdict::Good => kit::tick(ui.painter(), mark, colour),
        Verdict::Caution => kit::alert(ui.painter(), mark, colour),
        Verdict::Bad => kit::cross(ui.painter(), mark, colour),
        Verdict::Untested => kit::dash(ui.painter(), mark, DIM),
    }
    kit::words(ui, pos2(left, y), &title, semi(15.0), colour, wide);
    kit::words(ui, pos2(left, y + first + 6.0), &advice, body(14.0), TEXT, wide);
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
