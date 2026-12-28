//! The install queue: copy and check each app, install it, prove it worked, then run commands and
//! whatever else the PC gets.

use crate::{
    book::{App, Command, Folders, Runs},
    eta, files,
    installer::{self, Kind, Verdict},
    pc::Pc,
    portable,
    shell::{self, News as Shown},
    shop::Places,
    startmenu,
    stats::{self, Facts},
    steps::{Extras, How, Step, Which},
    tasks,
    trouble::{Trouble, this_pc},
    when, win, zips,
};
use std::{
    collections::VecDeque,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub enum Job {
    App(App),
    Command(Command),
}

impl Job {
    pub fn name(&self) -> &str {
        match self {
            Job::App(a) => &a.name,
            Job::Command(c) => &c.name,
        }
    }

    /// What to sort a run by. Apps that need someone at their window come after the ones that
    /// don't, so nothing waits for an answer that could have gone ahead. Commands run after all apps.
    pub fn turn(&self) -> u8 {
        match self {
            Job::App(a) if a.quiet() => 0,
            Job::App(_) => 1,
            Job::Command(_) => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Queued,
    /// Share of the file copied and checked, 0 to 1.
    Copying(f32),
    /// Another install on this PC has to finish first.
    Waiting,
    Running(Instant),
    /// `sure` is false when the installer said it worked but Windows doesn't list the app.
    Done { took: Duration, sure: bool, restart: bool },
    /// The item's `trouble` says why.
    Failed,
    /// Cancelled before it started.
    Skipped,
}

impl State {
    pub fn over(&self) -> bool {
        matches!(self, State::Done { .. } | State::Failed | State::Skipped)
    }
}

#[derive(Clone)]
pub struct Item {
    pub job: Job,
    pub state: State,
    pub stop: Arc<AtomicBool>,
    /// What a command printed, or its last lines while it runs.
    pub output: String,
    /// Why it failed, or why its success can't be confirmed.
    pub trouble: Option<Trouble>,
    /// Something out of the ordinary that isn't an error, while it runs.
    pub note: String,
    /// Copied and checked, waiting for its turn to install.
    pub ready: bool,
    pub facts: Facts,
}

impl Item {
    pub fn new(job: Job) -> Item {
        Item { job, state: State::Queued, stop: Arc::default(), output: String::new(), trouble: None, note: String::new(), ready: false, facts: Facts::default() }
    }

    pub fn can_cancel(&self) -> bool {
        !self.state.over() && !self.cancelling()
    }

    pub fn cancelling(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Windows Installer is changing the PC right now, and stopping it halfway is risky.
    pub fn delicate(&self) -> bool {
        matches!(self.state, State::Running(_)) && matches!(&self.job, Job::App(a) if matches!(a.kind, Kind::Msi | Kind::Burn))
    }
}

#[derive(Default)]
pub struct Run {
    pub items: Vec<Item>,
    /// What comes after them, or went wrong before. None of it says anything about an install.
    pub steps: Vec<Step>,
    /// One of those is being tried again.
    pub again: bool,
    /// Nothing left to read from the drive.
    pub drive_free: bool,
    pub restart: bool,
    pub over: bool,
    /// Names Windows gave to apps that had none on record: app id, name.
    pub learned: Vec<(String, String)>,
    /// Where the log ended up, if not on the drive.
    pub log_elsewhere: Option<PathBuf>,
    /// The log itself, for what's added to it later.
    pub log: Option<PathBuf>,
    pub started: Option<Instant>,
    /// How long all of it took, once it's over.
    pub took: Duration,
    /// How long commands had a window of their own open, and since when one has it now. How long
    /// that takes is up to whoever sits in front of it, so it counts as nobody's time.
    pub away: Duration,
    pub away_since: Option<Instant>,
    /// Bytes a second, as measured in this run, or the last one until then.
    pub copy_speed: f32,
    /// Bytes read from the drive so far, and the seconds that took.
    pub copied: (f32, f32),
    /// How long the estimate said it would take, in seconds.
    pub expected: f32,
    /// Lines for the record of installs that couldn't be written yet.
    pub unsaved: String,
}

impl Run {
    pub fn good(&self) -> usize {
        self.items.iter().filter(|i| matches!(i.state, State::Done { sure: true, .. })).count()
    }

    /// How long it has been going on.
    pub fn so_far(&self) -> Duration {
        let away = self.away + self.away_since.map_or(Duration::ZERO, |s| s.elapsed());
        self.started.map_or(Duration::ZERO, |s| s.elapsed()).saturating_sub(away)
    }

    /// Enough was read from the drive to know its speed.
    pub fn measured(&self) -> bool {
        self.copied.0 > 8e6
    }
}

pub struct Queue {
    pub run: Arc<Mutex<Run>>,
    skip: Arc<AtomicBool>,
    /// Everything was cancelled. The PC still gets its bookmarks and the shop's details.
    stop: Arc<AtomicBool>,
    /// None for a pretend one, where nothing can be tried again.
    shared: Option<Shared>,
}

/// What a run needs to know besides its jobs.
#[derive(Clone)]
pub struct Setup {
    pub pc: Pc,
    /// Bytes a second last time, or 0.
    pub copy_speed: f32,
    pub places: Places,
    pub extras: Extras,
    /// A PowerShell that's waiting already, for the first command that can use it.
    pub ready: Arc<Mutex<Option<shell::Ready>>>,
}

impl Queue {
    pub fn start(mut jobs: Vec<Job>, folders: Folders, setup: Setup, wake: impl Fn() + Send + Sync + 'static) -> Queue {
        jobs.sort_by_key(Job::turn);
        let (limit, slowness, copy_speed) = (setup.pc.limit(), setup.pc.slowness(), setup.copy_speed);
        let expected = eta::before(&jobs, limit, slowness, copy_speed);
        let steps = setup.extras.plan(&jobs.iter().filter_map(|j| if let Job::App(a) = j { Some(a) } else { None }).collect::<Vec<_>>());
        let items = jobs.into_iter().map(|job| Item { facts: Facts { expected: eta::usual(&job, slowness), ..Facts::default() }, ..Item::new(job) }).collect();
        let run = Arc::new(Mutex::new(Run { items, steps, started: Some(Instant::now()), copy_speed, expected, ..Run::default() }));
        let (skip, stop) = <(Arc<AtomicBool>, Arc<AtomicBool>)>::default();
        let shared = Shared { run: run.clone(), skip: skip.clone(), stop: stop.clone(), folders, setup, wake: Arc::new(wake) };
        let own = shared.clone();
        thread::spawn(move || own.work(limit));
        Queue { run, skip, stop, shared: Some(shared) }
    }

    #[cfg(feature = "dev")]
    pub fn pretend(run: Run) -> Queue {
        Queue { run: Arc::new(Mutex::new(run)), skip: Arc::default(), stop: Arc::default(), shared: None }
    }

    /// Lets running installs finish and drops everything still waiting.
    pub fn skip_rest(&self) {
        self.skip.store(true, Ordering::Relaxed);
        for item in &mut self.run.lock().unwrap().items {
            if item.state == State::Queued {
                item.state = State::Skipped;
            }
        }
    }

    /// Stops one, whatever it's doing.
    pub fn cancel(&self, index: usize) {
        let item = &mut self.run.lock().unwrap().items[index];
        item.stop.store(true, Ordering::Relaxed);
        if item.state == State::Queued {
            item.state = State::Skipped;
        }
    }

    pub fn cancel_all(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.skip_rest();
        for item in &self.run.lock().unwrap().items {
            item.stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn skipping(&self) -> bool {
        self.skip.load(Ordering::Relaxed)
    }

    /// Does one step of a finished run once more. How its installs went stays as it was.
    pub fn again(&self, step: usize) {
        let Some(shared) = self.shared.clone() else { return };
        {
            let mut run = self.run.lock().unwrap();
            if !run.over || run.again || run.steps.get(step).is_none_or(|s| !s.again) {
                return;
            }
            run.again = true;
        }
        thread::spawn(move || {
            shared.step(step);
            shared.write_down(step);
            shared.run.lock().unwrap().again = false;
            (shared.wake)();
        });
    }
}

#[derive(Clone)]
struct Shared {
    run: Arc<Mutex<Run>>,
    skip: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    folders: Folders,
    setup: Setup,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// An app whose files are checked. The open handles stop anything changing them before they run.
struct Ready {
    index: usize,
    app: App,
    file: PathBuf,
    locks: Vec<File>,
    copied: Option<PathBuf>,
}

/// Where the file to run ended up, and `dir` if that's a copy.
struct Copied {
    file: PathBuf,
    locks: Vec<File>,
    dir: Option<PathBuf>,
}

enum News {
    Ready(Ready),
    CopiesDone,
    Finished { index: usize, alone_class: bool },
}

struct Log(Vec<String>);

impl Shared {
    fn set(&self, index: usize, state: State) {
        self.run.lock().unwrap().items[index].state = state;
        (self.wake)();
    }

    fn fail(&self, index: usize, trouble: Trouble) {
        let item = &mut self.run.lock().unwrap().items[index];
        (item.trouble, item.state) = (Some(trouble), State::Failed);
        (self.wake)();
    }

    fn note(&self, index: usize, note: impl Into<String>) {
        self.run.lock().unwrap().items[index].note = note.into();
        (self.wake)();
    }

    fn learn(&self, index: usize, fact: impl FnOnce(&mut Facts)) {
        fact(&mut self.run.lock().unwrap().items[index].facts);
    }

    /// Marks it as running, unless it was cancelled in the meantime.
    fn begin(&self, index: usize) -> Option<Instant> {
        let item = &mut self.run.lock().unwrap().items[index];
        let started = Instant::now();
        let go = !self.skipping() && !item.cancelling();
        item.state = if go { State::Running(started) } else { State::Skipped };
        (self.wake)();
        go.then_some(started)
    }

    fn cancelled(&self, index: usize) -> bool {
        self.skipping() || self.run.lock().unwrap().items[index].cancelling()
    }

    fn skipping(&self) -> bool {
        self.skip.load(Ordering::Relaxed)
    }

    fn work(self, limit: usize) {
        win::stay_awake(true);
        let (date, time) = win::now();
        let pc = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
        let mut log = Log(vec![format!("{pc}, {}", when::both(&date, &time)), String::new()]);

        let jobs: Vec<(usize, Job)> = self.run.lock().unwrap().items.iter().map(|i| i.job.clone()).enumerate().collect();
        let (mut apps, mut commands) = (Vec::new(), Vec::new());
        for (index, job) in jobs {
            match job {
                Job::App(a) => apps.push((index, a)),
                Job::Command(c) => commands.push((index, c)),
            }
        }
        self.setup.extras.look(&self.setup.places);
        self.install_all(apps, limit.max(1));
        self.run.lock().unwrap().drive_free = true;
        for (index, command) in commands {
            self.run_command(index, command);
        }
        drop(self.setup.ready.lock().unwrap().take());

        let installed = self.installed();
        // Pins need a shortcut too, so this comes before them.
        let start = startmenu::complete(&installed, &self.setup.places);
        self.setup.extras.note(&installed);
        let steps = self.run.lock().unwrap().steps.len();
        (0..steps).for_each(|step| self.step(step));

        files::clear_work(&self.folders.work);
        // Goes if it's empty, because the portable apps in this run failed or were cancelled.
        let _ = fs::remove_dir(&self.setup.places.programs);
        let mut run = self.run.lock().unwrap();
        for item in &run.items {
            log.add(item);
        }
        log.0.extend(start);
        log.0.extend(run.steps.iter().flat_map(Step::log));
        run.log = log.save(&self.folders, &format!("{pc} {date} {time}.txt"));
        run.log_elsewhere = run.log.as_ref().and_then(|file| file.parent()).filter(|dir| *dir != self.folders.logs()).map(Path::to_owned);
        run.took = run.so_far();
        let rows = stats::rows(&run, &self.setup.pc, &format!("{date} {}", time.replace('-', ":")));
        if !rows.is_empty() && stats::add(&self.folders, &rows).is_err() {
            run.unsaved = rows;
        }
        run.over = true;
        drop(run);
        win::stay_awake(false);
        (self.wake)();
    }

    /// The apps this run has put on the PC, as Windows lists them.
    fn installed(&self) -> Vec<App> {
        let run = self.run.lock().unwrap();
        let done = run.items.iter().filter_map(|i| if let (Job::App(a), State::Done { .. }) = (&i.job, &i.state) { Some(a.clone()) } else { None });
        done.map(|app| App { listed_as: run.learned.iter().find(|(id, _)| *id == app.id).map_or(app.listed_as.clone(), |(_, name)| name.clone()), ..app }).collect()
    }

    /// Someone stopped at least one of the apps before it was through.
    fn cut_short(&self) -> bool {
        self.skipping() || self.run.lock().unwrap().items.iter().any(|i| matches!(i.job, Job::App(_)) && i.cancelling())
    }

    fn step(&self, index: usize) {
        let old = self.run.lock().unwrap().steps[index].clone();
        if old.which == Which::Defender {
            return;
        }
        let retried = old.retried || old.how == How::Failed;
        let ended = if old.which == Which::Pins && old.how == How::Waiting && self.stop.load(Ordering::Relaxed) {
            old.cancelled()
        } else {
            {
                let step = &mut self.run.lock().unwrap().steps[index];
                (step.how, step.retried) = (How::Working, retried);
            }
            (self.wake)();
            // One that breaks down still has to end its row.
            let work = std::panic::AssertUnwindSafe(|| self.setup.extras.go(Step::new(old.which), &self.installed(), self.cut_short(), &self.folders, &self.setup.places));
            std::panic::catch_unwind(work).unwrap_or_else(|_| Step::new(old.which).failed(Trouble::new("PM Installer lost track of it", "An error inside PM Installer ended it halfway.", "Try again. If it keeps happening, look at the crash log in the logs folder.")))
        };
        self.run.lock().unwrap().steps[index] = Step { retried, ..ended };
        (self.wake)();
    }

    /// Adds how another try went to the log of its run.
    fn write_down(&self, index: usize) {
        use std::io::Write;
        let run = self.run.lock().unwrap();
        let Some(file) = &run.log else { return };
        let lines = [vec![String::new(), format!("Tried again at {}", when::twelve(&win::now().1))], run.steps[index].log()].concat();
        // With the drive already pulled out it stays on the screen only.
        let _ = fs::OpenOptions::new().append(true).open(file).and_then(|mut f| f.write_all((lines.join("\r\n") + "\r\n").as_bytes()));
    }

    fn install_all(&self, apps: Vec<(usize, App)>, limit: usize) {
        let (tell, hear): (Sender<News>, Receiver<News>) = channel();
        let copier = self.clone();
        let copied = tell.clone();
        thread::spawn(move || {
            for (index, app) in apps {
                if copier.cancelled(index) {
                    copier.set(index, State::Skipped);
                } else if let Some(ready) = copier.prepare(index, app) {
                    let _ = copied.send(News::Ready(ready));
                }
            }
            let _ = copied.send(News::CopiesDone);
        });

        let mut waiting: VecDeque<Ready> = VecDeque::new();
        let (mut running, mut one_at_a_time, mut copying) = (0usize, false, true);
        // Set for every app that ran while another did, since either could own a new entry.
        let mut crowded: Vec<Arc<AtomicBool>> = Vec::new();
        loop {
            let mut i = 0;
            while i < waiting.len() && running < limit {
                let app = &waiting[i].app;
                let solo = !app.shares();
                if solo && one_at_a_time {
                    i += 1;
                    continue;
                }
                let ready = waiting.remove(i).unwrap();
                if self.cancelled(ready.index) {
                    self.set(ready.index, State::Skipped);
                    ready.clean();
                    continue;
                }
                let shared_time = Arc::new(AtomicBool::new(running > 0));
                if running > 0 {
                    crowded.iter().for_each(|c| c.store(true, Ordering::Relaxed));
                } else {
                    crowded.clear();
                }
                crowded.push(shared_time.clone());
                running += 1;
                one_at_a_time |= solo;
                let (shared, tell) = (self.clone(), tell.clone());
                thread::spawn(move || {
                    let index = ready.index;
                    shared.install(ready, &shared_time);
                    let _ = tell.send(News::Finished { index, alone_class: solo });
                });
            }
            if !copying {
                let from_drive = waiting.iter().any(|r| r.copied.is_none());
                let mut run = self.run.lock().unwrap();
                let reading = run.items.iter().any(|i| matches!((&i.job, &i.state), (Job::App(a), State::Running(_) | State::Waiting) if a.from_drive));
                if run.drive_free == (from_drive || reading) {
                    run.drive_free = !(from_drive || reading);
                    drop(run);
                    (self.wake)();
                }
                if running == 0 && waiting.is_empty() {
                    return;
                }
            }
            match hear.recv() {
                Ok(News::Ready(r)) => waiting.push_back(r),
                Ok(News::CopiesDone) => copying = false,
                Ok(News::Finished { index, alone_class }) => {
                    running -= 1;
                    if alone_class {
                        one_at_a_time = false;
                    }
                    // A thread that died without a result still has to end its row.
                    let mut run = self.run.lock().unwrap();
                    if !run.items[index].state.over() {
                        run.items[index].state = State::Failed;
                        run.items[index].trouble = Some(Trouble::new("PM Installer lost track of it", "An error inside PM Installer ended the part that was watching this install. The install itself may have worked.", "Look for the app in the Start menu. If it isn't there, try again."));
                    }
                }
                Err(_) => return,
            }
        }
    }

    /// Copies an app to this PC, or opens it on the drive, checking every file on the way.
    fn prepare(&self, index: usize, app: App) -> Option<Ready> {
        self.set(index, State::Copying(0.0));
        let _ = fs::create_dir_all(&self.folders.work);
        if app.files.is_empty() {
            self.fail(index, Trouble { what: "No installer on record".into(), ..tasks::no_files() });
            return None;
        }
        let begun = Instant::now();
        let target = if app.portable {
            // Beside its final place, so that moving it there takes no time.
            self.setup.places.programs.join(format!("{}.new", files::name(&app.name, &app.id)))
        } else {
            self.folders.work.join(&app.id)
        };
        let _ = files::clear(&target);
        let result = if app.zipped() { self.unpack(index, &app, &target) } else { self.copy(index, &app, &target) };
        let copy = match result {
            Ok(copy) => copy,
            Err(trouble) => {
                let _ = files::clear(&target);
                if self.cancelled(index) {
                    self.set(index, State::Skipped);
                } else {
                    self.fail(index, trouble);
                }
                return None;
            }
        };
        let straight = copy.dir.is_none();
        {
            let mut run = self.run.lock().unwrap();
            run.copied.0 += app.size() as f32;
            run.copied.1 += begun.elapsed().as_secs_f32();
            // Small files say little about the drive.
            if run.copy_speed == 0.0 || run.measured() {
                run.copy_speed = run.copied.0 / run.copied.1.max(0.05);
            }
            run.items[index].ready = true;
            (run.items[index].facts.copied, run.items[index].facts.straight) = (begun.elapsed(), straight);
        }
        self.set(index, State::Queued);
        Some(Ready { index, file: copy.file, app, locks: copy.locks, copied: copy.dir })
    }

    /// Gets the number of bytes in each read, shows how far it is, and returns false to stop.
    fn progress(&self, index: usize, total: u64) -> impl FnMut(u64) -> bool {
        let (mut done, mut shown) = (0u64, Instant::now());
        move |n| {
            done += n;
            if shown.elapsed() > Duration::from_millis(150) {
                shown = Instant::now();
                self.set(index, State::Copying((done as f32 / total.max(1) as f32).min(1.0)));
            }
            !self.cancelled(index)
        }
    }

    fn missing(&self, from: &Path, record: &files::Record) -> Result<(), Trouble> {
        let gone = || tasks::unreadable(from, &std::io::ErrorKind::NotFound.into());
        if from.exists() { Ok(()) } else { Err(Trouble { what: format!("{} is missing from the drive", record.path), ..gone() }) }
    }

    fn copy(&self, index: usize, app: &App, target: &Path) -> Result<Copied, Trouble> {
        let source = self.folders.app(&app.id);
        // Room for the copy, the install itself, and some to spare.
        let free = win::free_space(&self.folders.work);
        let tight = free < app.size() * 3 + (2 << 30);
        let from_drive = app.from_drive || tight;
        if tight && !app.from_drive {
            self.note(index, format!("Straight from the drive, since this PC has only {} free", files::size_text(free)));
        }
        let mut step = self.progress(index, app.size());
        let mut locks = Vec::new();
        for record in &app.files {
            let from = source.join(&record.path);
            self.missing(&from, record)?;
            let result = if from_drive {
                files::lock(&from).and_then(|f| {
                    let hash = files::hash(&f, None, &mut step)?;
                    Ok((hash, f))
                })
            } else {
                let to = target.join(&record.path);
                files::copy(&from, &to, &mut step).and_then(|hash| Ok((hash, files::lock(&to)?)))
            };
            match result {
                Ok(((hash, _), lock)) if hash == record.sha256 => locks.push(lock),
                Ok(((hash, size), _)) => return Err(altered(&from, record, &hash, size)),
                Err(e) => return Err(Trouble { what: format!("Couldn't read {}", record.path), ..tasks::unreadable(&from, &e) }.path("Copying to", target)),
            }
        }
        let base = if from_drive { &source } else { target };
        Ok(Copied { file: base.join(&app.file), locks, dir: (!from_drive).then(|| target.to_owned()) })
    }

    /// The same for an app in a zip. What comes out only counts if the whole zip is the one that
    /// was added.
    fn unpack(&self, index: usize, app: &App, target: &Path) -> Result<Copied, Trouble> {
        let record = app.files.iter().find(|f| f.path == app.file).unwrap_or(&app.files[0]);
        let from = self.folders.app(&app.id).join(&record.path);
        self.missing(&from, record)?;
        fs::create_dir_all(target).map_err(|e| Trouble::io("Couldn't unpack it to this PC", &e).path("Folder", target))?;
        let room = |needs: u64| {
            let free = win::free_space(target);
            // An installer puts it all on the disk a second time.
            let needs = if app.portable { needs } else { needs * 2 } + (200 << 20);
            if free >= needs {
                return Ok(());
            }
            Err(Trouble::new("Not enough room on this PC", format!("Unpacking and installing it takes about {}, and this PC has {} free.", files::size_text(needs), files::size_text(free)), "Free up some space and try again.").path("Folder", target))
        };
        let mut step = self.progress(index, record.size);
        let out = zips::unpack(&from, target, app.portable, &room, &mut step).map_err(|e| Trouble { what: format!("Couldn't read {}", record.path), ..tasks::unreadable(&from, &e) }.path("Unpacking to", target))?;
        if out.hash != record.sha256 {
            return Err(altered(&from, record, &out.hash, out.size));
        }
        let (locks, root) = out.files.map_err(|t| t.path("Zip", &from))?;
        let file = target.join(app.inside.get(root.len()..).unwrap_or(&app.inside));
        if !file.exists() {
            return Err(Trouble::new("The file to run isn't in the zip", "The zip was replaced by one with other names inside, or the antivirus took the file.", "Edit the app and pick the zip again.").path("Looked for", &file));
        }
        Ok(Copied { file, locks, dir: Some(target.to_owned()) })
    }

    /// Moves a portable app into place.
    fn place(&self, mut ready: Ready, started: Instant) {
        let index = ready.index;
        // Held until now, so nothing could change them.
        ready.locks.clear();
        let result = portable::put(&ready.app, ready.copied.as_deref().unwrap_or(Path::new("")), &ready.file, &self.setup.places);
        let took = started.elapsed();
        self.learn(index, |f| f.ran = took);
        ready.clean();
        match result {
            Ok((folder, version)) => {
                self.learn(index, |f| (f.folder, f.version) = (folder, version));
                self.set(index, State::Done { took, sure: true, restart: false });
            }
            Err(trouble) => self.fail(index, trouble),
        }
    }

    fn install(&self, ready: Ready, crowded: &AtomicBool) {
        let index = ready.index;
        let stop = self.run.lock().unwrap().items[index].stop.clone();
        let Some(started) = self.begin(index) else { return ready.clean() };
        if ready.app.portable {
            return self.place(ready, started);
        }
        if !ready.app.silent {
            self.note(index, "Follow the steps in its own window");
        }
        let before = installer::installed();
        let result = self.attempt(&ready, &stop, &before, started);
        self.learn(index, |f| (f.ran, f.beside) = (started.elapsed(), crowded.load(Ordering::Relaxed)));
        let app = ready.app.clone();
        ready.clean();

        // Someone may get further in its own window. Not if they stopped it themselves.
        let windowed = app.silent && app.kind != Kind::Msix;
        let restart = match result {
            Ok(restart) => restart,
            Err(trouble) => {
                self.learn(index, |f| f.try_window = windowed && !stop.load(Ordering::Relaxed));
                return self.fail(index, trouble.fact("Ran for", clock(started.elapsed())));
            }
        };
        if restart {
            self.run.lock().unwrap().restart = true;
        }
        // Some installers add their entry a moment after they exit.
        let mut sure = true;
        let mut listed_as = app.listed_as.clone();
        self.note(index, "");
        if app.kind != Kind::Msix {
            let patience = Instant::now();
            loop {
                let after = installer::installed();
                let alone = !crowded.load(Ordering::Relaxed);
                let fresh = installer::new_entry(&before, &after, &app.name, alone);
                if let (Some(name), true) = (&fresh, alone)
                    && app.listed_as.is_empty()
                {
                    self.run.lock().unwrap().learned.push((app.id.clone(), name.clone()));
                }
                if installer::is_installed(&after, &app.name, &app.listed_as) || (app.listed_as.is_empty() && fresh.is_some()) {
                    listed_as = fresh.unwrap_or(listed_as);
                    break;
                }
                if patience.elapsed() > Duration::from_secs(if app.listed_as.is_empty() { 3 } else { 10 }) {
                    let fresh: Vec<&str> = after.iter().filter(|a| !before.contains(a)).map(String::as_str).collect();
                    self.learn(index, |f| f.try_window = windowed && fresh.is_empty());
                    let facts = |t: Trouble| {
                        let look_for = if app.listed_as.is_empty() { &app.name } else { &app.listed_as };
                        this_pc(t.fact("Exit code", "0, which means success").fact("Looked for", look_for).fact("New in Windows' app list", if fresh.is_empty() { "nothing".into() } else { fresh.join(", ") }).fact("Ran for", clock(started.elapsed())))
                    };
                    if app.listed_as.is_empty() {
                        sure = false;
                        self.run.lock().unwrap().items[index].trouble = Some(facts(Trouble::new(
                            "Not confirmed",
                            "The installer said it worked, but no app by this name showed up in Windows' list. Some small apps never add themselves. Others are still installing in the background.",
                            "Look for the app in the Start menu. If it's there, all is well.",
                        )));
                        break;
                    }
                    return self.fail(index, facts(Trouble::new(
                        "Windows doesn't list it as installed",
                        "The installer said it worked, but the app never showed up in Windows' list, where it did before. An antivirus may have removed it, or the installer now uses another name.",
                        "Look for the app in the Start menu. If it's there, edit the app and correct its name in Windows' app list.",
                    )));
                }
                thread::sleep(Duration::from_millis(500));
            }
        }
        let took = started.elapsed();
        if sure && app.kind != Kind::Msix {
            let place = installer::place(&app.name, &listed_as);
            self.learn(index, |f| (f.ran, f.folder, f.version) = (took, place.0, place.1));
        }
        self.set(index, State::Done { took, sure, restart });
    }

    /// Runs the installer until it's truly over. `Ok(true)` asks for a restart.
    fn attempt(&self, ready: &Ready, stop: &AtomicBool, before: &[String], started: Instant) -> Result<bool, Trouble> {
        let dir = ready.file.parent().unwrap_or(Path::new("."));
        let kind = ready.app.kind;
        let about = |t: Trouble| t.path("Installer", &ready.file).fact("Type", ready.app.type_text());
        #[cfg(feature = "dev")]
        if crate::demo::on() && !crate::demo::pretend(&ready.file) {
            return Err(about(Trouble::new("The demo only runs its own installers", "This one is real and would change this PC.", "Add it in the real PM Installer to install it.")));
        }
        if kind == Kind::Msix {
            let out = shell::run(&format!("Add-AppxPackage -Path {}", shell::quote(ready.file.display())), &self.folders.work, stop).map_err(|e| about(Trouble::io("PowerShell didn't start", &e)))?;
            return if out.stopped {
                Err(about(stopped_halfway()))
            } else if out.code == 0 {
                Ok(false)
            } else {
                Err(this_pc(about(refused_package(&out.text))))
            };
        }
        let log = self.folders.work.join(format!("{}.log", ready.app.id));
        let args = installer::switches(kind, &ready.file, ready.app.silent, &ready.app.args);
        let line = installer::command_line(kind, &ready.file, args) + &installer::log_switch(kind, args, &log);
        let about = |t: Trouble| about(t).fact("Command", &line);
        let stopped = || stop.load(Ordering::Relaxed);
        loop {
            let program = win::Program::start(&line, dir, None).map_err(|e| this_pc(about(Trouble::io("The installer didn't start", &e))))?;
            let code = loop {
                if let Some(code) = program.wait(200) {
                    break code;
                }
                if stopped() {
                    program.stop();
                    return Err(about(stopped_halfway()));
                }
            };
            // Many installers hand over to a second program and exit at once. Others start the
            // app they just installed, which never ends, so an app that has appeared is enough.
            let handed_over = Instant::now();
            while program.busy() && handed_over.elapsed() < Duration::from_secs(120) {
                if stopped() {
                    program.stop();
                    return Err(about(stopped_halfway()));
                }
                let here = |list: &[String]| installer::is_installed(list, &ready.app.name, &ready.app.listed_as);
                if handed_over.elapsed() > Duration::from_secs(5) && !here(before) && here(&installer::installed()) {
                    break;
                }
                thread::sleep(Duration::from_millis(300));
            }
            self.learn(ready.index, |f| f.code = Some(code));
            match installer::verdict(kind, code) {
                Verdict::Good { restart } => {
                    let _ = fs::remove_file(&log);
                    return Ok(restart);
                }
                Verdict::Bad(trouble) => {
                    let end = installer::log_end(&log);
                    let _ = fs::remove_file(&log);
                    let trouble = this_pc(about(trouble));
                    return Err(if end.is_empty() { trouble } else { trouble.fact("End of its log", format!("\n{end}")) });
                }
                Verdict::Busy if started.elapsed() > Duration::from_secs(20 * 60) => {
                    return Err(this_pc(about(Trouble::new(
                        "Another install never finished",
                        "Windows installs one package at a time, and a different install has held it up for 20 minutes. It may be Windows Update or a window waiting for an answer.",
                        "Look for an open installer window. If there is none, restart the PC and try again.",
                    )))
                    .fact("Exit code", 1618));
                }
                Verdict::Busy => {
                    self.set(ready.index, State::Waiting);
                    let pause = Instant::now();
                    while pause.elapsed() < Duration::from_secs(10) {
                        if stopped() || self.skipping() {
                            return Err(about(stopped_halfway()));
                        }
                        thread::sleep(Duration::from_millis(200));
                    }
                    self.set(ready.index, State::Running(started));
                }
            }
        }
    }

    fn run_command(&self, index: usize, command: Command) {
        if !command.intact() {
            return if self.cancelled(index) { self.set(index, State::Skipped) } else { self.fail(index, Trouble { what: "It has changed since it was saved".into(), ..tasks::changed_command() }) };
        }
        let stop = self.run.lock().unwrap().items[index].stop.clone();
        let Some(started) = self.begin(index) else { return };
        let cmd = command.runs == Runs::Cmd;
        let ready = if cmd { None } else { self.setup.ready.lock().unwrap().take() };
        let ahead = ready.is_some();
        let mut tell = |news| {
            let run = &mut self.run.lock().unwrap();
            match news {
                Shown::Printed(text) => run.items[index].output = text,
                Shown::Opened(after) => {
                    run.items[index].facts.opened = Some(after);
                    run.away_since = Some(Instant::now());
                }
            }
            (self.wake)();
        };
        let result = shell::command(&command.script, cmd, ready, &self.folders.work, &stop, &mut tell);
        // Only what came before its window counts, wherever a time is shown or kept.
        let took = {
            let run = &mut self.run.lock().unwrap();
            let away = run.away_since.take().map_or(Duration::ZERO, |s| s.elapsed());
            run.away += away;
            run.items[index].facts.opened.unwrap_or_else(|| started.elapsed())
        };
        match result {
            Err(e) => self.fail(index, Trouble::io(if cmd { "cmd didn't start" } else { "PowerShell didn't start" }, &e).path("Working folder", &self.folders.work)),
            Ok(out) => {
                self.run.lock().unwrap().items[index].output = out.text.clone();
                self.learn(index, |f| (f.ran, f.code, f.start, f.ahead) = (took, Some(out.code), out.start, ahead));
                let time = |t: Trouble| if out.opened.is_some() { t } else { t.fact("Ran for", clock(took)) };
                if out.stopped {
                    self.fail(index, time(Trouble::new("Cancelled", "You cancelled it while it was running.", "Run it again if it still has to be done. Whatever it changed before that stays changed.")));
                } else if out.code == 0 || out.code == RESTART {
                    let restart = out.code == RESTART;
                    self.run.lock().unwrap().restart |= restart;
                    self.set(index, State::Done { took, sure: true, restart });
                } else {
                    self.fail(index, time(command_failed(out.code, &out.text, cmd)));
                }
            }
        }
    }
}

/// Windows' own code for "done, and the PC has to restart".
const RESTART: u32 = 3010;

fn altered(from: &Path, record: &files::Record, hash: &str, size: u64) -> Trouble {
    Trouble { what: format!("{} {}", record.path, tasks::ALTERED), ..tasks::changed(from, record, hash, size) }
}

fn stopped_halfway() -> Trouble {
    Trouble::new("Cancelled", "You cancelled it while it was installing.", "Try again to finish it. Parts of the app may be left on this PC until then.")
}

fn command_failed(code: u32, output: &str, cmd: bool) -> Trouble {
    let shell = if cmd { "cmd" } else { "PowerShell" };
    // PowerShell puts the reason first, and most tools for cmd start with their own name.
    let mut said = output.lines().map(str::trim).filter(|l| !l.is_empty());
    let message = if cmd { said.next_back() } else { said.next() }.unwrap_or_default();
    let has = |part: &str| output.to_lowercase().contains(part);
    let (why, fix) = if message.is_empty() {
        ("It gave no message, only an exit code.".to_owned(), format!("Edit the command and run its lines one by one in {shell} to see which one fails."))
    } else if has("is not recognized") {
        (format!("{shell} doesn't know one of the words in it: {message}"), "Check the spelling. The tool may not be installed on this PC.".into())
    } else if has("cannot find path") || has("could not find") || has("does not exist") {
        (format!("Something it needs isn't there: {message}"), "Check the path or name in the command. It may differ on this PC.".into())
    } else if has("access") && has("denied") || has("unauthorized") {
        (format!("Windows denied access: {message}"), "The file or setting may be protected, or in use by another program.".into())
    } else {
        (message.to_owned(), "Find the line that failed in the output, then edit the command.".into())
    };
    Trouble::new("The command failed", why, fix).fact("Exit code", code as i32)
}

/// Windows' reasons for turning down an MSIX package.
fn refused_package(text: &str) -> Trouble {
    let has = |code: &str| text.to_lowercase().contains(&code.to_lowercase());
    let (why, fix) = if has("0x80073CF3") {
        ("It needs another package that isn't on this PC, such as a runtime.", "Install the packages it depends on first. The download page usually lists them.")
    } else if has("0x80073D06") || has("0x80073CFB") {
        ("The same or a newer version is already installed.", "Remove the installed version first, or keep it.")
    } else if has("0x800B0109") || has("0x800B0100") {
        ("Windows doesn't trust the package's signature.", "Download it again from its maker, or install the maker's certificate first.")
    } else if has("0x80073CFD") {
        ("It needs a newer version of Windows than this PC has.", "Update Windows, or use an older version of the app.")
    } else {
        ("Windows turned the package down.", "Read Windows' message in the details. The code in it can be looked up.")
    };
    Trouble::new("Windows refused the package", why, fix).fact("Message", text)
}

impl Ready {
    fn clean(self) {
        drop(self.locks);
        if let Some(dir) = self.copied {
            let _ = files::clear(&dir);
        }
    }
}

impl Log {
    fn add(&mut self, item: &Item) {
        let result = match &item.state {
            State::Done { took, sure, restart } => {
                let word = if *sure { "ok" } else { "NOT CONFIRMED" };
                let time = if item.facts.opened.is_some() { String::new() } else { format!(", {}", clock(*took)) };
                format!("{word}{time}{}", if *restart { ", needs a restart" } else { "" })
            }
            State::Failed => "FAILED".into(),
            _ => "cancelled before it started".into(),
        };
        self.0.push(format!("{}: {result}", item.job.name()));
        // Tells what a slow one was waiting for.
        if let Some(opened) = item.facts.opened {
            let start = match (item.facts.ahead, item.facts.start) {
                (true, _) => ". PowerShell was ready".to_owned(),
                (false, Some(start)) => format!(". PowerShell needed {} of that to start", seconds(start)),
                _ => String::new(),
            };
            self.0.push(format!("    Its window opened after {}{start}", seconds(opened)));
        }
        self.0.extend(item.trouble.iter().flat_map(|t| t.text().lines().map(|l| format!("    {l}")).collect::<Vec<_>>()));
        self.0.extend(item.output.lines().map(|l| format!("    {l}")));
    }

    /// Saves beside the exe, or on this PC when the drive is gone or write-protected. Returns where.
    fn save(self, folders: &Folders, name: &str) -> Option<PathBuf> {
        let text = self.0.join("\r\n") + "\r\n";
        let put = |dir: PathBuf| fs::create_dir_all(&dir).and_then(|()| fs::write(dir.join(name), &text)).map(|()| dir.join(name));
        put(folders.logs()).or_else(|_| put(folders.logs_here())).ok()
    }
}

/// `6.2 s`, or like [`clock`] from a minute on.
pub fn seconds(t: Duration) -> String {
    if t.as_secs() < 60 { format!("{:.1} s", t.as_secs_f32()) } else { clock(t) }
}

/// `0:07`, `12:40` or `1:02:03`.
pub fn clock(t: Duration) -> String {
    let s = t.as_secs();
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

#[cfg(all(test, feature = "dev"))]
pub mod tests {
    use super::*;
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    /// For tests that look at what's new in Windows' list of apps. All of them see the same list,
    /// so side by side they'd find each other's apps in it.
    pub static LIST: Mutex<()> = Mutex::new(());

    /// What isn't over yet, for a run that takes too long.
    fn unfinished(run: &Run) -> String {
        let items = run.items.iter().filter(|i| !matches!(i.state, State::Done { .. } | State::Failed | State::Skipped)).map(|i| format!("{}: {:?} {}", i.job.name(), i.state, i.note));
        items.chain(run.steps.iter().map(|s| format!("{:?}: {:?}", s.which, s.how))).collect::<Vec<_>>().join("\n")
    }

    /// Batch files stand in for installers: they sleep, register themselves, and exit with a code.
    #[test]
    fn a_whole_run() {
        let _alone = LIST.lock().unwrap_or_else(|e| e.into_inner());
        let key = format!("Software\\PM Installer Test-{}", std::process::id());
        unsafe { std::env::set_var("PM_INSTALLER_UNINSTALL_KEY", &key) };
        let root = std::env::temp_dir().join(format!("pm installer queue-{}", std::process::id()));
        let _clean = Clean(root.clone(), key.clone());
        let folders = Folders { root: root.clone(), work: root.join("pc\\work") };
        let sleep = |s: u32| format!("ping -n {} 127.0.0.1 >nul\r\n", s + 1);
        let register = |name: &str| format!("reg add \"HKCU\\{key}\\{name}\" /v DisplayName /d \"{name}\" /f >nul\r\nreg add \"HKCU\\{key}\\{name}\" /v InstallLocation /d \"C:\\Apps\\{name}\" /f >nul\r\n");
        let app = |name: &str, kind: Kind, body: String, listed_as: &str| {
            let id = crate::book::new_id(name, [].into_iter());
            let text = format!("@echo off\r\n{body}");
            fs::create_dir_all(folders.app(&id)).unwrap();
            fs::write(folders.app(&id).join("setup.bat"), &text).unwrap();
            let record = files::Record { path: "setup.bat".into(), size: text.len() as u64, sha256: files::hash_text(&text) };
            App { id, name: name.into(), file: "setup.bat".into(), kind, silent: true, listed_as: listed_as.into(), files: vec![record], ..App::default() }
        };
        let command = |name: &str, script: &str| Command { id: name.into(), name: name.into(), script: script.into(), sha256: files::hash_text(script), ..Command::default() };

        let tampered = app("Tampered", Kind::Nsis, "exit 0".into(), "");
        fs::write(folders.app("tampered").join("setup.bat"), "@echo off\r\nexit 1").unwrap();
        let missing = app("Missing", Kind::Nsis, "exit 0".into(), "");
        fs::remove_file(folders.app("missing").join("setup.bat")).unwrap();
        let mut from_drive = app("Driven", Kind::Nsis, register("Driven") + "exit 0", "Driven");
        from_drive.from_drive = true;
        // The same in a zip, and portable apps: one that's fine, one that was swapped for another zip.
        let zip = |name: &str, portable: bool, all: &[(&str, &[u8])]| {
            let id = crate::book::new_id(name, [].into_iter());
            let file = folders.app(&id).join("app.zip");
            crate::zips::tests::make(&file, all);
            let (sha256, size) = files::hash(File::open(&file).unwrap(), None, &mut |_| true).unwrap();
            let record = files::Record { path: "app.zip".into(), size, sha256 };
            App { id, name: name.into(), file: "app.zip".into(), inside: all[0].0.replace('/', "\\"), portable, kind: Kind::Nsis, silent: true, pin: true, files: vec![record], ..App::default() }
        };
        let body = format!("@echo off\r\nif not exist \"%~dp0data\\more.txt\" exit 2\r\n{}exit 0", register("Zipped"));
        // Switched to its own window, with the silent switches still on record.
        let mut windowed = app("Windowed", Kind::Unknown, format!("if not \"%~1\"==\"\" exit 1\r\n{}exit 0", register("Windowed")), "Windowed");
        (windowed.silent, windowed.args) = (false, "/s".into());
        let zipped = zip("Zipped", false, &[("Zipped 1/setup.bat", body.as_bytes()), ("Zipped 1/data/more.txt", b"more")]);
        let program = fs::read("C:\\Windows\\System32\\whoami.exe").unwrap();
        let carried = zip("Carried", true, &[("Carried 1/app.exe", &program), ("Carried 1/data/more.txt", b"more")]);
        let swapped = zip("Swapped", true, &[("app.exe", &program)]);
        crate::zips::tests::make(&folders.app("swapped").join("app.zip"), &[("app.exe", b"something else")]);
        let busy = root.join("busy.txt");
        let mut changed = command("Changed", "exit 0");
        changed.script = "exit 1".into();

        let jobs = vec![
            Job::App(app("Alpha One", Kind::Nsis, sleep(4) + &register("Alpha One 2.1") + "exit 0", "")),
            Job::App(app("Beta", Kind::Inno, sleep(4) + &register("Beta") + "exit 0", "Beta 1.0 (x64)")),
            Job::App(app("Broken", Kind::Unknown, "exit 1603".into(), "")),
            Job::App(tampered),
            Job::App(missing),
            Job::App(app("Liar", Kind::Unknown, "exit 0".into(), "Liar Pro")),
            Job::App(app("Restarter", Kind::Unknown, register("Restarter") + "exit 3010", "")),
            Job::App(app("Busy", Kind::Unknown, format!("if exist \"{0}\" goto ok\r\necho x>\"{0}\"\r\nexit 1618\r\n:ok\r\n{1}exit 0", busy.display(), register("Busy")), "Busy")),
            Job::App(app("Handover", Kind::Unknown, format!("start \"\" /b cmd /c \"ping -n 4 127.0.0.1 >nul & {}\"\r\nexit 0", register("Handover").trim().replace(" >nul", "")), "Handover")),
            Job::App(app("Stuck", Kind::Nsis, sleep(300), "")),
            Job::App(from_drive),
            Job::App(app("Quiet", Kind::Nsis, "exit 0".into(), "")),
            Job::App(zipped),
            Job::App(carried),
            Job::App(swapped),
            Job::App(windowed),
            Job::Command(command("Good", "Write-Output 'all fine'")),
            Job::Command(command("Bad", "cmd /c exit 5")),
            Job::Command(changed),
            Job::Command(command("Never", "exit 0")),
        ];
        let started = Instant::now();
        let queue = Queue::start(jobs, folders.clone(), setup(&folders, pretend_pc(&root, &key)), || {});
        let (mut most, mut most_solo) = (0, 0);
        let run = loop {
            thread::sleep(Duration::from_millis(50));
            let run = queue.run.lock().unwrap();
            let live: Vec<&Item> = run.items.iter().filter(|i| matches!(i.state, State::Running(_))).collect();
            most = most.max(live.len());
            most_solo = most_solo.max(live.iter().filter(|i| matches!(&i.job, Job::App(a) if a.kind == Kind::Unknown)).count());
            if started.elapsed() > Duration::from_secs(6) && run.items[9].can_cancel() {
                drop(run);
                queue.cancel(9);
                // One that hasn't started yet just leaves the queue.
                queue.cancel(19);
                continue;
            }
            if run.over {
                break run;
            }
            assert!(started.elapsed() < Duration::from_secs(100), "never finished:\n{}", unfinished(&run));
        };
        let results: Vec<String> = run
            .items
            .iter()
            .map(|i| match &i.state {
                State::Done { sure, restart, .. } => format!("{}: {}{}", i.job.name(), if *sure { "ok" } else { "not confirmed" }, if *restart { ", restart" } else { "" }),
                State::Failed => format!("{}: {}", i.job.name(), i.trouble.as_ref().unwrap().what),
                other => format!("{}: {other:?}", i.job.name()),
            })
            .collect();
        println!("{results:#?}\ntook {:?}, at most {most} at once", started.elapsed());
        let expect = [
            "Alpha One: ok",
            "Beta: ok",
            "Broken: The installer failed",
            "Tampered: setup.bat has changed since it was added",
            "Missing: setup.bat is missing from the drive",
            "Liar: Windows doesn't list it as installed",
            "Restarter: ok, restart",
            "Busy: ok",
            "Handover: ok",
            "Stuck: Cancelled",
            "Driven: ok",
            "Quiet: not confirmed",
            "Zipped: ok",
            "Carried: ok",
            "Swapped: app.zip has changed since it was added",
            "Windowed: ok",
            "Good: ok",
            "Bad: The command failed",
            "Changed: It has changed since it was saved",
            "Never: Skipped",
        ];
        assert_eq!(results, expect);
        assert_eq!(run.items[16].output, "all fine");
        let places = pretend_pc(&root, &key);
        assert!(places.programs.join("Carried\\app.exe").exists() && places.programs.join("Carried\\data\\more.txt").exists() && places.links("Carried").iter().all(|l| l.exists()));
        assert_eq!(fs::read_dir(&places.programs).unwrap().count(), 1, "nothing of the one that was swapped");
        for item in run.items.iter().filter(|i| i.state == State::Failed || matches!(i.state, State::Done { sure: false, .. })) {
            let t = item.trouble.as_ref().unwrap();
            assert!(!t.why.is_empty() && !t.fix.is_empty(), "{} doesn't explain itself: {t:?}", item.job.name());
        }
        assert!(run.items[2].trouble.as_ref().unwrap().detail.contains("Exit code: 1603"));
        assert!(run.copy_speed > 0.0 && run.took > Duration::from_secs(4) && crate::eta::left(&run, 4, 1.0) == 0.0);
        assert!(run.restart && run.drive_free && run.good() == 10);
        assert!((3..=4).contains(&most), "{most} at once");
        assert_eq!(most_solo, 1, "installers that may use Windows Installer must run alone");
        assert!(run.log_elsewhere.is_none() && !folders.work.exists(), "copies are deleted");
        let steps: Vec<_> = run.steps.iter().map(|s| (s.which, s.how, s.said.as_str())).collect();
        assert_eq!(steps, [(Which::Bookmarks, How::Skipped, "There's no browser on this PC"), (Which::Shop, How::Done, "Left on this PC"), (Which::Pins, How::Failed, "Zipped couldn't be pinned")]);
        assert!(pretend_pc(&root, &key).used(), "the shop's card is left behind");
        let taskbar = fs::read_to_string(root.join("this pc\\taskbar.txt")).unwrap();
        assert!(taskbar.contains("Carried.lnk") && !taskbar.contains("MSEdge"), "{taskbar}");
        let record = fs::read_to_string(stats::file(&folders)).unwrap();
        println!("{record}");
        assert_eq!(stats::count(&folders), 19, "all but the one that never started");
        for part in ["Alpha One,NSIS,no,no,0.0,", ",yes,installed,0,,C:\\Apps\\Alpha One 2.1,", "Broken,Unknown type,", "failed,1603,The installer failed,", "Driven,NSIS,no,yes,", "Stuck,NSIS,", "Zipped,NSIS in a zip,no,no,", "Carried,Portable app,no,no,", "cancelled,,Cancelled,", "Bad,Command,,,,,3.0,"] {
            assert!(record.contains(part), "no {part}");
        }
        drop(run);
        let log = fs::read_dir(folders.logs()).unwrap().next().unwrap().unwrap().path();
        let read = || fs::read_to_string(&log).unwrap();
        println!("{}", read());
        let count = crate::logs::count(&read());
        assert_eq!((count.ok, count.failed, count.unsure), (10, 8, 1), "the steps don't count");
        assert!(read().contains("\r\nStart menu: No program found for: Alpha One, Beta, ") && !read().contains("found for: Carried"));

        // Only that step runs again, and the installs stay as they were.
        crate::win::shortcuts(Path::new("C:\\Apps\\Zipped\\zipped.exe"), ("", 0), &[root.join("this pc\\Start menu\\Zipped.lnk")]).unwrap();
        // One that's done or can't end differently doesn't.
        queue.again(0);
        assert!(!queue.run.lock().unwrap().again);
        queue.again(2);
        let started = Instant::now();
        while queue.run.lock().unwrap().again {
            assert!(started.elapsed() < Duration::from_secs(20), "never finished");
            thread::sleep(Duration::from_millis(50));
        }
        let run = queue.run.lock().unwrap();
        assert_eq!((run.steps[2].how, run.steps[2].said.as_str(), run.good(), run.over), (How::Done, "2 apps pinned", 10, true));
        assert!(read().contains("Tried again at ") && read().ends_with("Taskbar pins: done. 2 apps pinned\r\n") && crate::logs::count(&read()) == count);
    }

    pub fn setup(folders: &Folders, places: Places) -> Setup {
        let extras = Extras {
            bookmarks: vec![crate::bookmarks::Bookmark { name: "A".into(), address: "https://a.example/".into(), folder: String::new() }],
            card: Some(crate::shop::Card::new(&crate::shop::Shop { name: "A shop".into(), ..Default::default() }, folders)),
            order: vec!["carried".into(), "zipped".into()],
            ..Extras::default()
        };
        Setup { pc: crate::pc::tests::pc("AMD Ryzen 5", 12, 3600, 16.0, crate::pc::Disk::Ssd), copy_speed: 0.0, places, extras, ready: Arc::default() }
    }

    pub fn pretend_pc(root: &Path, key: &str) -> Places {
        Places::pretend(&root.join("this pc"), &format!("{key} shop"))
    }

    #[test]
    fn apps_with_a_window_come_last() {
        let app = |name: &str, silent: bool, portable: bool| Job::App(App { name: name.into(), silent, portable, ..App::default() });
        let command = Job::Command(Command { id: "c".into(), name: "Command".into(), script: String::new(), sha256: String::new(), ..Command::default() });
        let mut jobs = vec![app("Window 1", false, false), app("Silent 1", true, false), command, app("Window 2", false, false), app("Portable", false, true), app("Silent 2", true, false)];
        jobs.sort_by_key(Job::turn);
        assert_eq!(jobs.iter().map(Job::name).collect::<Vec<_>>(), ["Silent 1", "Portable", "Silent 2", "Window 1", "Window 2", "Command"]);
    }

    #[test]
    fn commands_run_by_what_they_are_for() {
        let key = format!("Software\\PM Installer Test commands-{}", std::process::id());
        let root = std::env::temp_dir().join(format!("pm installer commands-{}", std::process::id()));
        let _clean = Clean(root.clone(), key.clone());
        let folders = Folders { root: root.clone(), work: root.join("pc\\work") };
        let command = |name: &str, runs: Runs, script: &str| {
            let mut c = Command { id: name.into(), name: name.into(), runs, script: script.into(), ..Command::default() };
            c.sha256 = files::hash_text(script);
            Job::Command(c)
        };
        let jobs = vec![
            command("cmd", Runs::Cmd, "echo %0| find \"command.cmd\" >nul && echo from cmd"),
            command("restart", Runs::Cmd, "exit /b 3010"),
            command("broken", Runs::Cmd, "echo first\r\necho the disk is gone\r\nexit /b 7"),
            command("powershell", Runs::PowerShell, "Write-Output \"from $($PSVersionTable.PSVersion.Major)\""),
            command("another", Runs::PowerShell, "Write-Output again"),
        ];
        let setup = setup(&folders, pretend_pc(&root, &key));
        *setup.ready.lock().unwrap() = Some(shell::Ready::new(&folders.work).unwrap());
        let ready = setup.ready.clone();
        let queue = Queue::start(jobs, folders.clone(), setup, || {});
        let started = Instant::now();
        while !queue.run.lock().unwrap().over {
            assert!(started.elapsed() < Duration::from_secs(60), "never finished");
            thread::sleep(Duration::from_millis(20));
        }
        let run = queue.run.lock().unwrap();
        let said: Vec<_> = run.items.iter().map(|i| i.output.trim()).collect();
        assert_eq!(said, ["from cmd", "", "first\nthe disk is gone", "from 5", "again"]);
        assert!(run.restart && matches!(run.items[1].state, State::Done { restart: true, .. }));
        assert!(run.items[2].state == State::Failed && run.items[2].trouble.as_ref().unwrap().why.contains("the disk is gone"), "{:?}", run.items[2].trouble);
        // The one that was ready goes to the first that can use it, and only to that one.
        assert_eq!(run.items.iter().map(|i| i.facts.ahead).collect::<Vec<_>>(), [false, false, false, true, false]);
        assert!(ready.lock().unwrap().is_none() && run.away == Duration::ZERO && run.items.iter().all(|i| i.facts.opened.is_none()));
    }

    #[test]
    fn no_card_when_nothing_was_installed() {
        let key = format!("Software\\PM Installer Test nothing-{}", std::process::id());
        let root = std::env::temp_dir().join(format!("pm installer nothing-{}", std::process::id()));
        let _clean = Clean(root.clone(), key.clone());
        let folders = Folders { root: root.clone(), work: root.join("pc\\work") };
        let script = "exit 0".to_owned();
        let missing = App { id: "missing".into(), name: "Missing".into(), file: "setup.exe".into(), kind: Kind::Nsis, silent: true, files: vec![files::Record { path: "setup.exe".into(), size: 1, sha256: String::new() }], ..App::default() };
        let command = Command { id: "good".into(), name: "Good".into(), sha256: files::hash_text(&script), script, ..Command::default() };
        let queue = Queue::start(vec![Job::App(missing), Job::Command(command)], folders.clone(), setup(&folders, pretend_pc(&root, &key)), || {});
        let started = Instant::now();
        while !queue.run.lock().unwrap().over {
            assert!(started.elapsed() < Duration::from_secs(60), "never finished");
            thread::sleep(Duration::from_millis(50));
        }
        let run = queue.run.lock().unwrap();
        assert!(run.items[0].state == State::Failed && matches!(run.items[1].state, State::Done { .. }));
        assert!(run.steps.len() == 2 && run.steps.iter().all(|s| s.how == How::Skipped) && !pretend_pc(&root, &key).used());
        drop(run);

        // Commands alone never leave anything, cancelled or not.
        let script = "Start-Sleep 60".to_owned();
        let slow = Command { id: "slow".into(), name: "Slow".into(), sha256: files::hash_text(&script), script, ..Command::default() };
        let queue = Queue::start(vec![Job::Command(slow)], folders.clone(), setup(&folders, pretend_pc(&root, &key)), || {});
        queue.cancel_all();
        while !queue.run.lock().unwrap().over {
            assert!(started.elapsed() < Duration::from_secs(60), "never finished");
            thread::sleep(Duration::from_millis(50));
        }
        assert!(queue.run.lock().unwrap().steps.is_empty() && !pretend_pc(&root, &key).used());
    }

    /// However it's cancelled, the PC gets the bookmarks and the shop's details, but no pins.
    #[test]
    fn a_cancelled_run_still_leaves_the_shops_details() {
        let key = format!("Software\\PM Installer Test cancelled-{}", std::process::id());
        let root = std::env::temp_dir().join(format!("pm installer cancelled-{}", std::process::id()));
        let _clean = Clean(root.clone(), key.clone());
        let folders = Folders { root: root.clone(), work: root.join("pc\\work") };
        let text = "@echo off\r\nping -n 60 127.0.0.1 >nul";
        fs::create_dir_all(folders.app("slow")).unwrap();
        fs::write(folders.app("slow").join("setup.bat"), text).unwrap();
        let record = files::Record { path: "setup.bat".into(), size: text.len() as u64, sha256: files::hash_text(text) };
        let slow = App { id: "slow".into(), name: "Slow".into(), file: "setup.bat".into(), kind: Kind::Nsis, silent: true, pin: true, files: vec![record], ..App::default() };
        let places = pretend_pc(&root, &key);
        fs::create_dir_all(root.join("this pc\\Program Files\\Brave")).unwrap();
        // Everything while it installs, everything before that, and the app alone.
        for how in 0..3 {
            let queue = Queue::start(vec![Job::App(slow.clone())], folders.clone(), setup(&folders, places.clone()), || {});
            let started = Instant::now();
            let mut cancelled = false;
            while !queue.run.lock().unwrap().over {
                let running = matches!(queue.run.lock().unwrap().items[0].state, State::Running(_));
                if !cancelled && (running || how == 1) {
                    cancelled = true;
                    if how == 2 { queue.cancel(0) } else { queue.cancel_all() }
                }
                assert!(started.elapsed() < Duration::from_secs(40), "never finished");
                thread::sleep(Duration::from_millis(50));
            }
            let run = queue.run.lock().unwrap();
            assert!(run.good() == 0 && matches!(run.items[0].state, State::Failed | State::Skipped), "{how}");
            assert!(!run.items[0].facts.try_window, "someone wanted it to stop");
            let steps: Vec<_> = run.steps.iter().map(|s| (s.which, s.how, s.said.as_str(), s.shown())).collect();
            let pins = if how == 2 { "No app to pin was installed" } else { "Cancelled before it started" };
            assert_eq!(steps, [(Which::Bookmarks, How::Done, "1 added to Brave", false), (Which::Shop, How::Done, "Left on this PC", false), (Which::Pins, How::Skipped, pins, true)], "{how}");
            assert!(places.used() && !root.join("this pc\\taskbar.txt").exists());
            let log = fs::read_to_string(run.log.as_ref().unwrap()).unwrap();
            assert!(log.contains("\r\nBookmarks: done. 1 added to Brave\r\nShop details: done. Left on this PC\r\n"), "{log}");
            let head = log.lines().next().unwrap();
            assert!(head.ends_with(" AM") || head.ends_with(" PM"), "{head}");
            drop(run);
            places.clear().unwrap();
        }
    }

    /// Its own window is offered when that may get further.
    #[test]
    fn knows_when_its_own_window_may_help() {
        let _alone = LIST.lock().unwrap_or_else(|e| e.into_inner());
        let key = format!("Software\\PM Installer Test window-{}", std::process::id());
        let root = std::env::temp_dir().join(format!("pm installer window-{}", std::process::id()));
        let _clean = Clean(root.clone(), key.clone());
        let folders = Folders { root: root.clone(), work: root.join("pc\\work") };
        let app = |id: &str, text: &str, silent: bool| {
            fs::create_dir_all(folders.app(id)).unwrap();
            fs::write(folders.app(id).join("setup.bat"), text).unwrap();
            let record = files::Record { path: "setup.bat".into(), size: text.len() as u64, sha256: files::hash_text(text) };
            Job::App(App { id: id.into(), name: format!("{id} that nobody has"), file: "setup.bat".into(), kind: Kind::Nsis, silent, files: vec![record], ..App::default() })
        };
        let changed = match app("altered", "@exit 0", true) {
            Job::App(app) => Job::App(App { files: vec![files::Record { sha256: "other".into(), ..app.files[0].clone() }], ..app }),
            job => job,
        };
        let jobs = vec![app("failing", "@exit 5", true), app("asking", "@exit 5", false), app("quiet", "@exit 0", true), changed];
        let queue = Queue::start(jobs, folders.clone(), setup(&folders, pretend_pc(&root, &key)), || {});
        let started = Instant::now();
        while !queue.run.lock().unwrap().over {
            assert!(started.elapsed() < Duration::from_secs(60), "never finished");
            thread::sleep(Duration::from_millis(50));
        }
        let run = queue.run.lock().unwrap();
        // They don't always end in the order they were started in.
        let how = |id: &str| run.items.iter().find(|i| i.job.name().starts_with(id)).map(|i| (i.facts.try_window, matches!(i.state, State::Done { sure: false, .. }))).unwrap();
        assert_eq!(["failing", "asking", "quiet", "altered"].map(how), [(true, false), (false, false), (true, true), (false, false)], "{:?}", run.items.iter().filter_map(|i| i.trouble.as_ref()).map(Trouble::text).collect::<Vec<_>>());
    }

    /// Leaves nothing behind, even when the test fails.
    pub struct Clean(pub PathBuf, pub String);

    impl Drop for Clean {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
            for key in [self.1.clone(), format!("{} shop", self.1)] {
                let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(key);
            }
        }
    }
}
