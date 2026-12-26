//! App state, background work, and what each screen shows.

mod bookmarks;
mod cleanup;
mod commands;
mod drivers;
mod hands;
pub mod kit;
mod license;
mod links;
mod pages;
mod parts;
mod shop;
#[cfg(feature = "dev")]
pub mod shots;
mod starters;
mod sync;
mod work;

use crate::{
    book::{self, Book, Folders, Runs},
    bookmarks::Bookmark,
    check,
    eta,
    folder::{self, Folder},
    guard, icons, installer, logs,
    pc::Pc,
    power,
    queue::{Item, Job, Queue, Setup, State},
    shell,
    shop::{Card, Logo, Places, Shop},
    sites::Site,
    source::{self, Got, Offer, Step},
    specs::{self, Block},
    starter::{self, ReadyMade, Starter},
    stats,
    steps::{Extras, How, Session},
    taskbar,
    tasks::{self, Problem},
    trouble::Trouble,
    update,
    walls::{Pair, Wall, Wallpaper},
    win, zips,
};
use egui::{ColorImage, Context, Key, Modifiers, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use kit::{Look, Toasts};
use cleanup::Cleanup;
use drivers::Drivers;
use license::{Bar, Taken};
use links::{Fetch, Updates};
use parts::Checkup;
use shop::{Behind, SiteRow};
use starters::Shelf;
use sync::Sync;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Apps,
    Commands,
    Maintenance,
    /// The ready-made apps, to add some of them.
    Starters,
    EditApp,
    /// Which file in a zip to run.
    Inside,
    /// Which file of a release to download.
    Download,
    /// Every app with a download link.
    Updates,
    /// The ready-made commands.
    MoreCommands,
    EditCommand,
    EditShop,
    Bookmarks,
    Specs,
    /// Troubleshooting, with every part of the PC.
    Parts,
    /// One of them.
    Part,
    Cleanup,
    Logs,
    Log,
    /// What's different on the flash drive.
    Sync,
    Run,
}

/// A Windows file dialog the window has to open for us.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Installer,
    Logo,
    /// Which pair, and which of its two places.
    Wallpaper(usize, usize),
    Bookmarks,
    MainFolder,
}

enum Msg {
    /// A PowerShell that waits for a command, if it could be started.
    Ready(Option<shell::Ready>),
    Installed(Vec<String>),
    Icon(String, usize, Option<ColorImage>),
    Guard(guard::Status),
    GuardChanged(Result<(), Trouble>),
    Cleared(Result<(), Trouble>),
    Detected(std::io::Result<(installer::Kind, String, bool)>, Option<String>),
    /// What a zip holds, for the page that has this zip open.
    Looked(PathBuf, Result<zips::Found, Trouble>),
    Programs(PathBuf, Vec<zips::Entry>),
    /// The ready-made apps as they are on GitHub now.
    Starters(Vec<Starter>),
    /// About an app's download. The first part tells which download it was.
    Fetch(Arc<AtomicBool>, String, Fetch),
    /// What's in the folder of an app that was saved like this.
    Folder(Box<book::App>, Box<Folder>),
    Storing(f32),
    Stored(Result<book::App, Trouble>),
    Checked(usize),
    Result(Vec<Problem>),
    Restored(Result<usize, Trouble>, Vec<Problem>),
    Update(Update),
    Logo(Result<(Logo, Option<ColorImage>), Trouble>),
    /// The icon of the website at this address, if it has one.
    SiteIcon(String, Option<(ColorImage, Vec<u8>)>),
    /// A small version of a wallpaper.
    Thumb(PathBuf, Option<ColorImage>),
    /// The wallpapers, once their pictures are on the drive.
    Walls(Result<Vec<Wallpaper>, Trouble>),
    /// Whether the shop's details are on this PC now.
    Placed(Result<bool, Trouble>),
    Specs(Result<Vec<Block>, Trouble>),
    /// How many installs are on record.
    Records(usize),
    Logs(Vec<logs::Entry>),
    Log(PathBuf, std::io::Result<String>),
    LogsDeleted(Result<usize, Trouble>, Vec<logs::Entry>),
    /// The flash drive with PM Installer on it, if there's one now.
    Drive(Option<crate::sync::Found>),
    /// How it compares. The number tells which comparison it was.
    Compared(u32, Result<crate::sync::Look, Trouble>),
    /// What a sync is at, and how much is done.
    Syncing(String, f32),
    Synced(Box<crate::sync::Outcome>),
    /// What doesn't work on this PC.
    Devices(Box<crate::drivers::Found>),
    /// There's a network now.
    Connected,
    /// What's going on with the drivers, and how much is done.
    Driving(String, Option<f32>),
    Driven(Box<Result<crate::drivers::Came, Trouble>>),
    /// What a test or a step of a fix is at, and how much is done.
    Testing(String, Option<f32>),
    Tested(check::Part, Box<check::Outcome>),
    /// Which step of the fix of a part that was, and how it went.
    Stepped(check::Part, usize, Box<Result<check::fix::Did, Trouble>>),
    /// From a test that needs someone. The number tells which visit to its page it's from.
    Hands(u32, hands::News),
    /// What the batteries do right now.
    Batteries(Vec<Block>),
    Wrong(Box<Trouble>),
    /// What can be removed from this PC.
    Bloat(Vec<crate::bloat::Bloat>, Option<Trouble>),
    /// What's being removed, and how much is done.
    Removing(String, Option<f32>),
    Removed(Box<crate::bloat::Gone>),
    /// How the switches for speed are. After one was used, also what went wrong with it.
    Speed(Box<crate::speed::State>, Option<Option<Trouble>>),
    /// The newer version from the flash drive is beside this one.
    Taken(Result<String, Trouble>),
}

/// How far the search for a newer version is.
#[derive(Clone, Debug)]
enum Update {
    Never,
    Checking,
    Newest,
    Loading(String, f32),
    /// Downloaded and checked. It takes over when the app closes.
    Ready(String),
    Failed(Trouble),
}

enum Dialog {
    DeleteApp(String),
    DeleteCommand(String),
    /// The ones that are ticked.
    RemoveApps,
    CloseWhileBusy,
    Restart,
    /// A step of a fix that costs something.
    Step(check::Part, usize),
    StartupOptions,
    /// This much is in the battery, and there's no charger.
    LowBattery(u32, Vec<Job>),
    CancelOne(usize),
    CancelAll,
    CantClear(Trouble),
    /// These files, all from before this date.
    DeleteLogs(Vec<PathBuf>, String),
    /// What was typed so far, whether something else was wrong before, and what it opens.
    Password { typed: String, wrong: bool, then: Behind },
    /// Something went wrong.
    Trouble(Trouble),
}

struct EditApp {
    app: book::App,
    new: bool,
    source: Option<PathBuf>,
    whole_folder: bool,
    /// What can be run in the zip, if it's one.
    programs: Vec<zips::Entry>,
    /// The icon of the file that was just chosen in it.
    ico: Option<Vec<u8>>,
    /// Looking into the zip.
    reading: bool,
    /// What there is to download, when it isn't clear which one it is.
    offers: Vec<Offer>,
    /// `source` was downloaded, and this holds on to it.
    got: Option<Got>,
    preset: String,
    /// It has a license number. Without this the one that was typed isn't saved.
    licensed: bool,
    /// How far the download is, or the copying.
    step: Option<Step>,
    /// It was saved, and is being copied. Nothing on the page can be changed any more.
    saving: bool,
    /// Ends either.
    stop: Arc<AtomicBool>,
    /// What someone changed in the app's folder by hand. It's in `app` already.
    folder: Folder,
    watch: Watch,
}

impl EditApp {
    fn new(app: book::App, new: bool) -> EditApp {
        EditApp { licensed: !app.license.is_empty(), app, new, source: None, whole_folder: false, programs: Vec::new(), ico: None, reading: false, offers: Vec::new(), got: None, preset: String::new(), step: None, saving: false, stop: Arc::default(), folder: Folder::default(), watch: Watch::default() }
    }

    /// What to call the app in a sentence.
    fn called(&self) -> &str {
        let name = self.app.name.trim();
        if name.is_empty() { "the new app" } else { name }
    }

    /// The version of the installer on this page, if it's known.
    fn version(&self) -> &str {
        if self.source.is_some() { self.got.as_ref().map_or("", |g| &g.version) } else { &self.app.version }
    }

    /// The zip this page is about, whether it was just picked or is on the drive.
    fn zip(&self, folders: &Folders) -> Option<PathBuf> {
        match &self.source {
            Some(source) => zips::is_zip(source).then(|| source.clone()),
            None => self.app.zipped().then(|| folders.app(&self.app.id).join(&self.app.file)),
        }
    }
}

/// When the folder of the app on the edit page is looked at.
#[derive(Default)]
struct Watch {
    /// Since when that's going on.
    since: Option<Instant>,
    /// Once more after that, because someone came back in the meantime.
    again: bool,
    /// When it was over.
    done: Option<Instant>,
    /// The visit to the page it was done for.
    visit: Option<f64>,
}

struct EditCommand {
    command: book::Command,
    new: bool,
    preset: String,
}

#[derive(Default)]
struct EditShop {
    shop: Shop,
    /// One that was just picked.
    logo: Option<Logo>,
    sites: Vec<SiteRow>,
    /// The website that was just added, to put the cursor in it.
    fresh: Option<usize>,
    password: String,
    /// Something was put on this PC or changed on it already.
    here: bool,
    busy: bool,
    /// Shows the wallpapers.
    pictures: bool,
}

#[derive(Default)]
struct EditWalls {
    pairs: Vec<Pair>,
    /// Small versions of the pictures. None for one that can't be read.
    thumbs: HashMap<PathBuf, Option<TextureHandle>>,
    /// Those of the ones on the drive are read, or on their way.
    read: bool,
    /// They're on their way to the drive.
    busy: bool,
}

struct EditBookmarks {
    rows: Vec<Bookmark>,
    on: bool,
    /// The row that was just added, to put the cursor in it.
    fresh: Option<usize>,
}

enum Check {
    Never,
    /// Damaged files are being copied back. They're all checked again after that.
    Copying,
    Running(usize),
    Over(Vec<Problem>),
}

pub struct App {
    ctx: Context,
    folders: Folders,
    book: Book,
    view: View,
    /// When this screen opened, for its entrance.
    opened: f64,
    /// `a:` or `c:` in front of the id.
    ticked: BTreeSet<String>,
    toasts: Toasts,
    dialog: Option<Dialog>,
    /// Errors still to be shown, one at a time.
    troubles: VecDeque<Trouble>,
    /// By app id. None for an installer without one, nothing at all until it has been read.
    icons: HashMap<String, Option<TextureHandle>>,
    /// Their size in pixels, which depends on the screen.
    icon_side: usize,
    edit_app: Option<EditApp>,
    updates: Option<Updates>,
    /// The newest list of ready-made apps there is, and the page to pick from it.
    starters: Vec<Starter>,
    /// All ready-made commands.
    made: Vec<ReadyMade>,
    shelf: Option<Shelf>,
    edit_command: Option<EditCommand>,
    /// The ready-made commands that are ticked, by name.
    wanted: BTreeSet<String>,
    ready: Option<shell::Ready>,
    /// It's on its way, or couldn't be started.
    readying: bool,
    edit_shop: Option<EditShop>,
    edit_walls: Option<EditWalls>,
    /// Someone knew the password. It isn't asked for again until the app closes.
    unlocked: bool,
    edit_bookmarks: Option<EditBookmarks>,
    queue: Option<Queue>,
    settled: bool,
    /// This run is a test of one app, most likely on the shop's own PC.
    testing: bool,
    /// The pages below this one, if it was opened on top of others. Its arrow leads to the last.
    below: Vec<View>,
    /// The row of a run that shows its details.
    opened_row: Option<usize>,
    /// The row of a run that was last scrolled to, whether the run was over then, and whether it
    /// showed what its command prints.
    followed: Option<(bool, usize, bool)>,
    installed: Vec<String>,
    guard: Option<guard::Status>,
    guard_busy: bool,
    /// A run waits for Windows Defender with these jobs.
    held: Option<Vec<Job>>,
    /// What was tried for it already: to ask again, and to add the exclusion.
    tried_guard: [bool; 2],
    /// Why the installer folders are scanned after all.
    no_guard: Option<Trouble>,
    /// What was done on this PC since the app was opened.
    session: Arc<Mutex<Session>>,
    check: Check,
    /// It found something, and nobody has looked at it yet.
    unseen: bool,
    pc: Pc,
    /// What's in this PC, once someone has asked.
    specs: Vec<Block>,
    reading_specs: bool,
    /// The detailed view of them. It starts with the simple one.
    all_specs: bool,
    records: usize,
    logs: Vec<logs::Entry>,
    /// The one that's open, and its text once that's read.
    log: Option<(logs::Entry, Option<String>)>,
    /// How old logs have to be to go, as it was typed.
    log_days: String,
    deleting_logs: bool,
    /// Installs that couldn't be recorded because the drive was gone.
    unsaved: String,
    /// Apps with a file that turned out to have changed, by id.
    doubtful: BTreeSet<String>,
    /// How long the ticked ones will take, and which ones those were.
    estimate: Option<(BTreeSet<String>, f32)>,
    sync: Sync,
    drivers: Drivers,
    checkup: Checkup,
    /// When the batteries were last asked, while their card is shown.
    asked_batteries: Option<Instant>,
    cleanup: Cleanup,
    update: Update,
    /// The user is waiting for the answer, so a failure has to be shown.
    update_asked: bool,
    /// An install is going on. Downloads wait for it.
    busy_flag: Arc<AtomicBool>,
    relaunch: bool,
    /// The window goes as soon as the run is over.
    ending: bool,
    closing: bool,
    pub asks: Vec<Ask>,
    pub quit: bool,
    /// The window is a small bar with a license number while this is there.
    bar: Option<Bar>,
    /// Someone has started to move the bar.
    pub drag: bool,
    /// What was copied of each license number.
    taken: HashMap<String, Taken>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

/// Where things go in a window of this size.
#[derive(Clone, Copy)]
struct Area {
    full: Rect,
    left: f32,
    right: f32,
    /// Top of the bottom row of buttons.
    foot: f32,
}

/// The same empty margin on every side of the window.
const MARGIN: f32 = 28.0;

/// The app list's key for the installer that was just picked.
const PICKED: &str = "?picked";

/// And for the shop's logo.
const LOGO: &str = "?logo";

impl App {
    pub fn new(ctx: &Context, folders: Folders) -> App {
        kit::install(ctx);
        let (mut book, trouble) = Book::load(&folders);
        // A folder that's still empty stays so until there's something to save.
        let retired = starter::retire(&mut book);
        if (starter::stock(&mut book) || retired) && folders.root.join("apps.toml").exists() {
            let _ = book.save(&folders);
        }
        crate::sync::mend_all(&folders.root, &book);
        let (tx, rx) = channel();
        let mut app = App {
            ctx: ctx.clone(),
            folders,
            book,
            view: View::Apps,
            opened: 0.0,
            ticked: BTreeSet::new(),
            toasts: Toasts::default(),
            dialog: None,
            troubles: VecDeque::new(),
            icons: HashMap::new(),
            icon_side: 0,
            edit_app: None,
            updates: None,
            starters: starter::own(),
            made: starter::commands(),
            shelf: None,
            edit_command: None,
            wanted: BTreeSet::new(),
            ready: None,
            readying: false,
            edit_shop: None,
            edit_walls: None,
            unlocked: false,
            edit_bookmarks: None,
            queue: None,
            settled: true,
            testing: false,
            below: Vec::new(),
            opened_row: None,
            followed: None,
            installed: Vec::new(),
            guard: None,
            guard_busy: false,
            held: None,
            tried_guard: [false; 2],
            no_guard: None,
            session: Arc::default(),
            check: Check::Never,
            unseen: false,
            pc: Pc::here(),
            specs: Vec::new(),
            reading_specs: false,
            all_specs: false,
            records: 0,
            logs: Vec::new(),
            log: None,
            log_days: "30".into(),
            deleting_logs: false,
            unsaved: String::new(),
            doubtful: BTreeSet::new(),
            estimate: None,
            sync: Sync::default(),
            drivers: Drivers::default(),
            checkup: Checkup::default(),
            asked_batteries: None,
            cleanup: Cleanup::default(),
            update: Update::Never,
            update_asked: false,
            busy_flag: Arc::default(),
            relaunch: false,
            ending: false,
            closing: false,
            asks: Vec::new(),
            quit: false,
            bar: None,
            drag: false,
            taken: HashMap::new(),
            tx,
            rx,
        };
        app.troubles.extend(trouble);
        app
    }

    /// Looks at this PC. Also removes what a run that was cut short left behind.
    pub fn look_around(&mut self) {
        if !self.book.settings.no_auto_update {
            self.look_for_update(false);
        }
        self.look_for_drive();
        let folders = self.folders.clone();
        self.spawn(move |send| {
            send(Msg::Installed(installer::installed()));
            send(Msg::Records(stats::count(&folders)));
            send(Msg::Logs(logs::list(&folders, false)));
            source::tidy(&folders.work);
            taskbar::clean_up(&folders.work);
            if guard::temporary(&folders) {
                let _ = guard::clear(&folders);
            }
            send(Msg::Guard(guard::status(&folders)));
        });
    }

    fn look_around_guard(&self) {
        let folders = self.folders.clone();
        self.spawn(move |send| send(Msg::Guard(guard::status(&folders))));
    }

    fn spawn(&self, work: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            work(&|m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            })
        });
    }

    fn go(&mut self, view: View) {
        self.view = view;
        self.below.clear();
        self.unseen &= view != View::Maintenance;
        if view == View::Maintenance {
            self.look_for_drive();
        }
        if view != View::Part {
            self.checkup.hands.stop();
        }
        if view == View::Cleanup {
            self.look_at_bloat();
        }
        self.opened = self.ctx.input(|i| i.time);
        self.ctx.memory_mut(|m| m.stop_text_input());
        self.ctx.request_repaint();
    }

    fn say(&mut self, text: impl Into<String>) {
        self.toasts.say(&self.ctx, text);
    }

    fn complain(&mut self, trouble: Trouble) {
        self.troubles.push_back(trouble);
        self.ctx.request_repaint();
    }

    /// Reads icons in the background, since the drive may be slow.
    fn read_icons(&self, wanted: Vec<(String, PathBuf)>) {
        let (side, scratch) = (self.icon_side, self.folders.work.clone());
        if side > 0 && !wanted.is_empty() {
            self.spawn(move |send| {
                for (key, file) in wanted {
                    starter::renew(&file);
                    let icon = icons::read(&file, side, &scratch);
                    send(Msg::Icon(key, side, icon));
                }
            });
        }
    }

    fn icon_file(&self, app: &book::App) -> (String, PathBuf) {
        // Zips can't give theirs, and a ready-made app brings the right one along.
        let own = app.ico(&self.folders);
        if own.exists() {
            return (app.id.clone(), own);
        }
        #[cfg(feature = "dev")]
        if crate::demo::on()
            && let Some(file) = crate::demo::icon_file(&app.id)
        {
            return (app.id.clone(), file);
        }
        (app.id.clone(), if app.zipped() { own } else { self.folders.app(&app.id).join(&app.file) })
    }

    /// Reads all icons at the size this screen needs, at the start and when that size changes. A
    /// small window only shows them smaller, so dragging its edge doesn't read them again.
    fn fit_icons(&mut self) {
        let side = (kit::ICON * self.ctx.native_pixels_per_point().unwrap_or(1.0)).round() as usize;
        if side != self.icon_side {
            self.icon_side = side;
            self.read_icons(self.book.apps.iter().map(|a| self.icon_file(a)).collect());
            self.read_starter_icons();
        }
    }

    /// Looks for a newer version and downloads it. Without `asked`, nobody hears of a failure,
    /// because most PCs this runs on aren't online.
    fn look_for_update(&mut self, asked: bool) {
        self.update_asked |= asked;
        if matches!(self.update, Update::Checking | Update::Loading(..) | Update::Ready(_)) {
            return;
        }
        self.update = Update::Checking;
        let busy = self.busy_flag.clone();
        self.spawn(move |send| {
            if !asked {
                // The app's own start comes first.
                thread::sleep(Duration::from_secs(2));
            }
            #[cfg(feature = "dev")]
            if crate::demo::on() {
                return crate::demo::update(&mut |version, share| send(Msg::Update(if share < 1.0 { Update::Loading(version.into(), share) } else { Update::Ready(version.into()) })));
            }
            let found = match update::check() {
                Ok(Some(release)) => release,
                Ok(None) => return send(Msg::Update(Update::Newest)),
                Err(trouble) => return send(Msg::Update(Update::Failed(trouble))),
            };
            send(Msg::Update(Update::Loading(found.version.clone(), 0.0)));
            while busy.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(1));
            }
            let mut last = std::time::Instant::now();
            let done = std::env::current_exe().map_err(|e| Trouble::io("Couldn't find PM Installer's own file", &e)).and_then(|exe| {
                update::fetch(&found, &exe, &mut |share| {
                    if last.elapsed().as_millis() > 200 {
                        last = std::time::Instant::now();
                        send(Msg::Update(Update::Loading(found.version.clone(), share)));
                    }
                })
            });
            send(Msg::Update(match done {
                Ok(()) => Update::Ready(found.version.clone()),
                Err(trouble) => Update::Failed(trouble),
            }));
        });
    }

    /// Called once the window is gone. Puts a downloaded update in place, and opens it if the
    /// user asked for that.
    pub fn finish(&self) {
        // One that was still on its way has to end too.
        self.rx.try_iter().for_each(drop);
        #[cfg(feature = "dev")]
        if crate::demo::on() {
            return;
        }
        let (Update::Ready(_), Ok(exe)) = (&self.update, std::env::current_exe()) else { return };
        let mut result = update::swap(&exe);
        if self.relaunch && result.is_ok() {
            result = std::process::Command::new(&exe).args(["--after", &std::process::id().to_string()]).spawn().map(drop).map_err(|e| Trouble::io("Updated, but it didn't open again", &e).path("File", &exe));
        }
        if let (true, Err(trouble)) = (self.relaunch, result) {
            rfd::MessageDialog::new().set_title("PM Installer").set_level(rfd::MessageLevel::Error).set_description(trouble.text()).show();
        }
    }

    /// Keeps a PowerShell waiting while a command could be started any moment, and no longer.
    fn keep_ready(&mut self) {
        let pages = matches!(self.view, View::Commands | View::MoreCommands | View::EditCommand);
        if !pages || self.busy() || !self.book.commands.iter().any(|c| c.runs == Runs::PowerShell) {
            self.readying = false;
            if let Some(ready) = self.ready.take() {
                // It takes a moment to end.
                thread::spawn(move || drop(ready));
            }
            return;
        }
        if self.ready.is_some() || self.readying {
            return;
        }
        // The page comes in first, which takes a slow PC long enough.
        let wait = self.opened + 0.4 - self.ctx.input(|i| i.time);
        if wait > 0.0 {
            return self.ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
        self.readying = true;
        let work = self.folders.work.clone();
        self.spawn(move |send| send(Msg::Ready(shell::Ready::new(&work).ok())));
    }

    fn save(&mut self) -> bool {
        self.estimate = None;
        match self.book.save(&self.folders) {
            Ok(()) => true,
            Err(e) => {
                self.complain(Trouble::io("Couldn't save the app list", &e).path("File", &self.folders.root.join("apps.toml")));
                false
            }
        }
    }

    fn busy(&self) -> bool {
        self.queue.as_ref().map(|q| q.run.lock().unwrap()).is_some_and(|run| !run.over || run.again)
    }

    /// Something that closing would cut short.
    fn working(&self) -> bool {
        self.busy() || self.fetching()
    }

    /// The window's close button. Quits at once unless something has to be finished first.
    pub fn close(&mut self) {
        if self.closing {
            return;
        }
        if self.ending {
            // Whoever asks twice doesn't want to wait.
            self.leave();
        } else if self.finishing() {
            self.end();
        } else if self.working() {
            self.dialog = Some(Dialog::CloseWhileBusy);
        } else {
            self.leave();
        }
        self.ctx.request_repaint();
    }

    /// Only what comes after the installs is still going on, which doesn't take long.
    fn finishing(&self) -> bool {
        self.busy() && self.queue.as_ref().is_some_and(|q| q.run.lock().unwrap().items.iter().all(|i| i.state.over()))
    }

    /// Cancels what isn't finished, and leaves once the run is over. The PC gets the bookmarks and
    /// the shop's details until then.
    fn end(&mut self) {
        if !self.busy() {
            return self.leave();
        }
        if !self.finishing() {
            _ = self.queue.as_ref().map(Queue::cancel_all);
        }
        self.dialog = None;
        self.ending = true;
    }

    fn leave(&mut self) {
        self.dialog = None;
        self.ending = false;
        self.wind_down();
        self.record();
        self.ready = None;
        if !guard::temporary(&self.folders) {
            self.quit = true;
            return;
        }
        self.closing = true;
        let folders = self.folders.clone();
        self.spawn(move |send| send(Msg::Cleared(guard::clear(&folders))));
    }

    /// Writes down installs that are still waiting for the drive.
    fn record(&mut self) {
        if !self.unsaved.is_empty() && stats::add(&self.folders, &self.unsaved).is_ok() {
            self.unsaved.clear();
        }
    }

    /// Seconds for everything that's ticked, on this PC.
    fn estimate(&mut self, jobs: &[Job]) -> f32 {
        match &self.estimate {
            Some((ticked, seconds)) if *ticked == self.ticked => *seconds,
            _ => {
                let seconds = eta::before(jobs, self.pc.limit(), self.pc.slowness(), self.drive_speed());
                self.estimate = Some((self.ticked.clone(), seconds));
                seconds
            }
        }
    }

    /// Bytes a second, as measured last time.
    fn drive_speed(&self) -> f32 {
        self.book.settings.drive_speed as f32 * 1e6
    }

    fn read_specs(&mut self) {
        if !std::mem::replace(&mut self.reading_specs, true) {
            let (here, work) = (self.checkup.here.clone(), self.folders.work.clone());
            self.spawn(move |send| send(Msg::Specs(specs::read(&here, &work))));
        }
    }

    fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Installed(list) => self.installed = list,
                Msg::Ready(ready) => {
                    // One that failed isn't tried again before the next visit.
                    self.readying = ready.is_none();
                    self.ready = ready;
                }
                Msg::Icon(key, side, icon) if side == self.icon_side => {
                    let icon = icon.map(|i| self.ctx.load_texture(&key, i, TextureOptions::LINEAR));
                    self.icons.insert(key, icon);
                }
                Msg::Icon(..) => {}
                Msg::Update(update) => {
                    let quiet = !std::mem::take(&mut self.update_asked);
                    self.update = match update {
                        Update::Failed(_) if quiet => Update::Never,
                        Update::Loading(..) => {
                            self.update_asked = !quiet;
                            update
                        }
                        other => other,
                    };
                }
                Msg::Guard(status) => {
                    self.guard = Some(status);
                    self.guard_busy = false;
                    if let Some(jobs) = self.held.take() {
                        self.install_for_sure(jobs);
                    }
                }
                Msg::GuardChanged(result) => {
                    match result {
                        // The run goes ahead, and says so itself.
                        Err(why) if self.held.is_some() => self.no_guard = Some(why),
                        Err(why) => self.complain(why),
                        Ok(()) => {}
                    }
                    self.look_around_guard();
                }
                Msg::Cleared(Ok(())) => self.quit = true,
                Msg::Cleared(Err(why)) => {
                    self.closing = false;
                    self.dialog = Some(Dialog::CantClear(why));
                }
                Msg::Detected(found, name) => {
                    let Some(edit) = &mut self.edit_app else { continue };
                    match found {
                        Ok((kind, args, silent)) => {
                            (edit.app.kind, edit.app.args, edit.app.silent) = (kind, args, silent);
                            if let (true, Some(name)) = (edit.app.name.trim().is_empty(), name) {
                                edit.app.name = name;
                            }
                        }
                        Err(e) => {
                            let file = edit.source.take().unwrap_or_default();
                            edit.got = None;
                            self.complain(Trouble::io("Couldn't read that file", &e).path("File", &file));
                        }
                    }
                }
                Msg::Looked(zip, result) => {
                    // Another file may have been picked in the meantime.
                    let Some(edit) = self.edit_app.as_mut().filter(|e| e.zip(&self.folders).as_ref() == Some(&zip)) else { continue };
                    edit.reading = false;
                    match result {
                        Ok(found) => {
                            let app = &mut edit.app;
                            (app.inside, app.kind, app.args, app.silent, app.portable) = (found.inside, found.kind, found.args, found.silent, found.portable);
                            (edit.programs, edit.ico) = (found.list, found.ico);
                            if app.name.trim().is_empty() {
                                let stem = || zip.file_stem().map(|s| s.to_string_lossy().replace(['_', '-'], " "));
                                app.name = found.name.or(edit.got.as_ref().and_then(|g| g.title.clone())).or_else(stem).unwrap_or_default();
                            }
                            let picture = found.picture.map(|i| self.ctx.load_texture(PICKED, i, TextureOptions::LINEAR));
                            self.icons.insert(PICKED.into(), picture);
                        }
                        Err(why) => {
                            (edit.source, edit.got) = (None, None);
                            self.complain(why);
                        }
                    }
                }
                Msg::Programs(zip, list) => {
                    if let Some(edit) = self.edit_app.as_mut().filter(|e| e.zip(&self.folders).as_ref() == Some(&zip)) {
                        edit.programs = list;
                    }
                }
                Msg::Starters(list) => self.restock(list),
                Msg::Fetch(token, id, what) => self.fetched(token, id, what),
                Msg::Folder(was, folder) => self.folder_seen(&was, *folder),
                Msg::Storing(share) => {
                    if let Some(edit) = &mut self.edit_app {
                        edit.step = Some(Step::Storing(share));
                    }
                }
                Msg::Stored(Ok(app)) => {
                    let new = self.edit_app.take().is_none_or(|e| e.new);
                    let said = format!("{} {}", app.name, if new { "added" } else { "saved" });
                    self.put(app);
                    if self.editing() {
                        self.back(View::Apps);
                    }
                    self.say(said);
                }
                Msg::Stored(Err(why)) => {
                    let cancelled = self.edit_app.as_mut().is_none_or(|edit| {
                        (edit.step, edit.saving) = (None, false);
                        edit.stop.swap(false, Ordering::Relaxed)
                    });
                    if !cancelled {
                        self.complain(why);
                    }
                }
                Msg::Logo(result) => {
                    let Some(edit) = &mut self.edit_shop else { continue };
                    edit.busy = false;
                    match result {
                        Ok((logo, picture)) => {
                            edit.logo = Some(logo);
                            let picture = picture.map(|i| self.ctx.load_texture(LOGO, i, TextureOptions::LINEAR));
                            self.icons.insert(LOGO.into(), picture);
                        }
                        Err(why) => self.complain(why),
                    }
                }
                Msg::SiteIcon(address, found) => self.site_icon(address, found),
                Msg::Thumb(file, picture) => self.thumb_read(file, picture),
                Msg::Walls(result) => self.walls_kept(result),
                Msg::Placed(result) => {
                    let Some(edit) = &mut self.edit_shop else { continue };
                    edit.busy = false;
                    match result {
                        Ok(here) => {
                            edit.here = here;
                            self.say(if here { "It's on this PC now" } else { "Removed from this PC" });
                        }
                        Err(why) => self.complain(why),
                    }
                }
                Msg::Specs(result) => {
                    self.reading_specs = false;
                    match result {
                        Ok(specs) => {
                            if self.specs.is_empty() && self.view == View::Specs {
                                self.opened = ctx_time(&self.ctx);
                            }
                            self.specs = specs;
                        }
                        // Nobody is waiting for it any more.
                        Err(_) if self.view != View::Specs => {}
                        Err(why) => {
                            // Without anything to show there's no page to stay on.
                            if self.specs.is_empty() {
                                self.go(View::Commands);
                            }
                            self.complain(why);
                        }
                    }
                }
                Msg::Records(n) => self.records = n,
                // Reading how each one went takes longer, and that isn't thrown away again.
                Msg::Logs(mut list) => {
                    for new in list.iter_mut().filter(|e| e.count.is_none()) {
                        new.count = self.logs.iter().find(|old| old.file == new.file).and_then(|old| old.count);
                    }
                    self.logs = list;
                }
                Msg::Log(file, result) => {
                    let Some((_, text)) = self.log.as_mut().filter(|(e, _)| e.file == file) else { continue };
                    match result {
                        Ok(read) => *text = Some(read),
                        Err(e) => {
                            self.log = None;
                            if self.view == View::Log {
                                self.go(View::Logs);
                            }
                            self.complain(Trouble::io("Couldn't read that log", &e).path("File", &file));
                        }
                    }
                }
                Msg::LogsDeleted(result, left) => {
                    self.deleting_logs = false;
                    self.logs = left;
                    match result {
                        Ok(1) => self.say("1 log deleted"),
                        Ok(n) => self.say(format!("{n} logs deleted")),
                        Err(why) => self.complain(why),
                    }
                }
                Msg::Drive(found) => self.drive_found(found),
                Msg::Compared(turn, result) => self.compared(turn, result),
                Msg::Syncing(name, share) => self.sync_step(name, share),
                Msg::Synced(out) => self.synced(*out),
                Msg::Taken(result) => self.taken(result),
                Msg::Devices(found) => self.devices_seen(*found),
                Msg::Connected => self.look_at_drivers(),
                Msg::Driving(said, share) => self.driving(said, share),
                Msg::Driven(came) => self.driven(*came),
                Msg::Testing(said, share) => self.testing_on(said, share),
                Msg::Tested(part, outcome) => self.tested(part, *outcome),
                Msg::Stepped(part, index, result) => self.stepped(part, index, *result),
                Msg::Hands(visit, news) => self.hands_heard(visit, news),
                Msg::Batteries(now) => specs::put_batteries(&mut self.specs, now),
                Msg::Wrong(why) => self.complain(*why),
                Msg::Bloat(list, trouble) => self.bloat_seen(list, trouble),
                Msg::Removing(said, share) => self.removing(said, share),
                Msg::Removed(gone) => self.removed(*gone),
                Msg::Speed(state, switched) => self.speed_seen(*state, switched),
                Msg::Checked(n) => self.check = Check::Running(n),
                Msg::Result(problems) => {
                    self.doubtful.extend(problems.iter().filter(|p| p.trouble.what == "Changed").filter_map(|p| p.file.as_ref()).map(|(id, _)| id.clone()));
                    let away = self.view != View::Maintenance;
                    if away && problems.is_empty() {
                        self.say("File check: nothing has changed");
                    }
                    self.unseen = away && !problems.is_empty();
                    self.check = Check::Over(problems);
                }
                Msg::Restored(result, problems) => {
                    self.unseen = self.view != View::Maintenance && !problems.is_empty();
                    self.check = Check::Over(problems);
                    match result {
                        Ok(1) => self.say("1 file copied back"),
                        Ok(n) => self.say(format!("{n} files copied back")),
                        Err(why) => self.complain(why),
                    }
                }
            }
        }
        self.settle();
        self.close_edit();
        self.forget_plan();
        if matches!(self.dialog, Some(Dialog::CloseWhileBusy)) && !self.working() {
            self.dialog = None;
        }
        if self.ending && !self.busy() {
            self.leave();
        }
    }

    /// Takes in the results of a run once it's over.
    fn settle(&mut self) {
        let Some(queue) = &self.queue else { return };
        let run = queue.run.lock().unwrap();
        if self.settled || !run.over {
            return;
        }
        let learned = run.learned.clone();
        let copy_speed = run.measured().then_some(run.copy_speed);
        self.unsaved += &run.unsaved;
        let mut times = Vec::new();
        for item in &run.items {
            if let State::Done { took, sure, .. } = item.state {
                times.push((item.job.clone(), took, item.facts.opened.is_some()));
                if sure {
                    self.ticked.remove(&key(&item.job));
                }
            }
        }
        let altered = |i: &&Item| i.state == State::Failed && i.trouble.as_ref().is_some_and(|t| t.what.ends_with(tasks::ALTERED));
        self.doubtful.extend(run.items.iter().filter(altered).filter_map(|i| if let Job::App(a) = &i.job { Some(a.id.clone()) } else { None }));
        // The first thing that needs attention explains itself right away.
        let alone = run.items.len() == 1;
        let row = run.items.iter().position(|i| i.trouble.is_some() || (alone && !i.output.is_empty()));
        let step = || run.steps.iter().position(|s| s.how == How::Failed).map(|i| run.items.len() + i);
        self.opened_row = self.opened_row.or(row).or_else(step);
        drop(run);
        self.settled = true;
        self.busy_flag.store(false, Ordering::Relaxed);
        self.record();
        self.estimate = None;
        if let Some(copy_speed) = copy_speed {
            self.book.settings.drive_speed = (copy_speed / 1e6).round().max(1.0) as u32;
        }
        if !learned.is_empty() || !times.is_empty() {
            for (job, took, window) in times {
                // How long a command takes hardly depends on the PC.
                let (usual, slowness) = match &job {
                    Job::App(done) => (self.book.apps.iter_mut().find(|a| a.id == done.id).map(|a| &mut a.usual), self.pc.slowness()),
                    Job::Command(done) => (self.book.commands.iter_mut().find(|c| c.id == done.id).map(|c| &mut c.usual), 1.0),
                };
                if let Some(usual) = usual {
                    // Until its window opens a command mostly waits for the internet, so the last
                    // time says the most. Older ones went on until someone had closed the window.
                    *usual = eta::learn(if window { 0 } else { *usual }, took, slowness);
                }
            }
            for (id, name) in learned {
                let Some(app) = self.book.apps.iter_mut().find(|a| a.id == id) else { continue };
                // What was typed there since stays.
                if let Some(edit) = self.edit_app.as_mut().filter(|e| e.app.id == id && e.app.listed_as == app.listed_as) {
                    edit.app.listed_as.clone_from(&name);
                }
                app.listed_as = name;
            }
            // An edit page that was opened during the run doesn't know the new times yet.
            if let Some(edit) = &mut self.edit_app {
                edit.app.usual = self.book.apps.iter().find(|a| a.id == edit.app.id).map_or(0, |a| a.usual);
            }
            if let Some(edit) = &mut self.edit_command {
                edit.command.usual = self.book.commands.iter().find(|c| c.id == edit.command.id).map_or(0, |c| c.usual);
            }
            // With the drive already pulled out this can't be saved, and that's fine.
            let _ = self.book.save(&self.folders);
        }
        let folders = self.folders.clone();
        self.spawn(move |send| {
            send(Msg::Records(stats::count(&folders)));
            send(Msg::Logs(logs::list(&folders, false)));
            send(Msg::Installed(installer::installed()));
        });
    }

    fn put(&mut self, app: book::App) {
        self.read_icons(vec![self.icon_file(&app)]);
        self.doubtful.remove(&app.id);
        match self.book.apps.iter_mut().find(|a| a.id == app.id) {
            Some(old) => *old = app,
            None => self.book.apps.push(app),
        }
        self.save();
    }

    /// Whether a run with apps can start as far as Windows Defender goes. If not, it waits in
    /// `held` for an answer, and then tries here again. Nothing stops it for good.
    fn guarded(&mut self) -> bool {
        if self.book.settings.scan {
            return true;
        }
        match &self.guard {
            None => false,
            // It may have been asked while Windows was still starting.
            Some(g) if g.trouble.is_some() && !self.tried_guard[0] => {
                self.tried_guard[0] = true;
                self.guard = None;
                self.look_around_guard();
                false
            }
            Some(g) if g.defender && !g.excluded && !self.tried_guard[1] => {
                self.tried_guard[1] = true;
                self.set_exclusion(true, false);
                false
            }
            Some(g) => {
                self.no_guard = self.no_guard.take().or(g.trouble.clone());
                true
            }
        }
    }

    /// Starts a run, with the installer folders excluded from Windows Defender if they should be.
    fn install(&mut self, jobs: Vec<Job>) {
        /// Less than this may not last until the last app is in.
        const LOW: u32 = 30;
        if jobs.is_empty() || self.wait_to_install() {
            return;
        }
        if jobs.iter().any(|j| matches!(j, Job::App(_)))
            && let (false, Some(percent @ ..LOW)) = power::line(&self.checkup.here)
        {
            self.dialog = Some(Dialog::LowBattery(percent, jobs));
            return;
        }
        self.install_for_sure(jobs);
    }

    fn install_for_sure(&mut self, jobs: Vec<Job>) {
        if jobs.is_empty() || self.wait_to_install() {
            return;
        }
        let has_apps = jobs.iter().any(|j| matches!(j, Job::App(_)));
        let shell = jobs.iter().any(|j| matches!(j, Job::Command(c) if c.runs == Runs::PowerShell));
        if has_apps && !self.guarded() {
            self.held = Some(jobs);
            return;
        }
        self.tried_guard = [false; 2];
        let ctx = self.ctx.clone();
        // A test of one app, most likely on the shop's own PC, is only about that app.
        let whole = has_apps && !self.testing;
        let (shop, settings) = (&self.book.shop, &self.book.settings);
        let extras = Extras {
            bookmarks: if whole && !settings.no_bookmarks { self.book.bookmarks.clone() } else { Vec::new() },
            card: (whole && !shop.paused && !shop.is_empty()).then(|| Card::new(shop, &self.folders)),
            sites: if whole && !shop.paused { self.book.websites.iter().map(|w| Site::load(w, &self.folders)).collect() } else { Vec::new() },
            clock: whole,
            icons: whole,
            wall: if whole && settings.wallpapers { Wall::any(&self.book.wallpapers, &self.folders) } else { None },
            order: if whole { self.book.apps.iter().map(|a| a.id.clone()).collect() } else { Vec::new() },
            no_guard: self.no_guard.take(),
            session: self.session.clone(),
        };
        let setup = Setup { pc: self.pc.clone(), copy_speed: self.drive_speed(), places: Places::here(), extras, ready: Arc::new(Mutex::new(if shell && !has_apps { self.ready.take() } else { None })) };
        // On this PC every number is still to be typed.
        self.taken.clear();
        self.queue = Some(Queue::start(jobs, self.folders.clone(), setup, move || ctx.request_repaint()));
        self.settled = false;
        self.busy_flag.store(true, Ordering::Relaxed);
        self.opened_row = None;
        self.followed = None;
        self.over(View::Run);
    }

    fn set_exclusion(&mut self, on: bool, keep: bool) {
        self.guard_busy = true;
        let folders = self.folders.clone();
        self.spawn(move |send| send(Msg::GuardChanged(if on { guard::exclude(&folders, keep) } else { guard::include_again(&folders) })));
    }

    /// What's ticked, in the order it will run, which the estimate depends on.
    fn chosen(&self) -> Vec<Job> {
        let apps = self.book.apps.iter().cloned().map(Job::App);
        let mut jobs: Vec<Job> = apps.chain(self.book.commands.iter().cloned().map(Job::Command)).filter(|j| self.ticked.contains(&key(j))).collect();
        jobs.sort_by_key(Job::turn);
        jobs
    }

    fn check_files(&mut self) {
        if self.wait() {
            return;
        }
        self.check = Check::Running(0);
        let (book, folders) = (self.book.clone(), self.folders.clone());
        self.spawn(move |send| {
            let problems = tasks::check(&book, &folders, &mut |n| send(Msg::Checked(n)));
            send(Msg::Result(problems));
        });
    }

    /// Looks into the zip on the edit page, at the file to run or the likeliest one.
    fn look_inside(&mut self, wanted: Option<String>) {
        let Some(edit) = &mut self.edit_app else { return };
        let Some(zip) = edit.zip(&self.folders) else { return };
        edit.reading = true;
        let (side, work) = (self.icon_side, self.folders.work.clone());
        self.spawn(move |send| {
            let found = zips::look(&zip, wanted.as_deref(), side, &work);
            send(Msg::Looked(zip, found));
        });
    }

    /// Opens the app's own folder, to change its files by hand.
    fn open_folder(&mut self) {
        let Some(edit) = &self.edit_app else { return };
        let dir = self.folders.app(&edit.app.id);
        // One that's gone would only open the documents.
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return self.complain(Trouble::io("Couldn't open its folder", &e).path("Folder", &dir));
        }
        #[cfg(not(test))]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("explorer.exe").raw_arg(format!("\"{}\"", dir.display())).spawn();
        }
    }

    /// Looks for changed files in the folder of the app on the edit page: when the page opens, when
    /// someone comes back to the window, and every now and then while a file can't be read.
    fn watch_folder(&mut self, came_back: bool) {
        let (opened, now) = (self.opened, Instant::now());
        let Some(edit) = self.edit_app.as_mut().filter(|e| !e.new && e.source.is_none() && e.step.is_none()) else { return };
        const PAUSE: Duration = Duration::from_secs(2);
        let retry = edit.folder.busy && edit.watch.since.is_none();
        if retry {
            self.ctx.request_repaint_after(PAUSE);
        }
        if came_back || edit.watch.visit != Some(opened) || retry && edit.watch.done.is_none_or(|at| now - at > PAUSE) {
            edit.watch.visit = Some(opened);
            self.look_at_folder();
        }
    }

    fn look_at_folder(&mut self) {
        let Some(edit) = self.edit_app.as_mut().filter(|e| !e.new) else { return };
        let Some(saved) = self.book.apps.iter().find(|a| a.id == edit.app.id).cloned() else { return };
        if edit.watch.since.is_some() {
            edit.watch.again = true;
            return;
        }
        edit.watch.since = Some(Instant::now());
        let (folders, last, doubtful) = (self.folders.clone(), edit.folder.clone(), self.doubtful.contains(&saved.id));
        self.spawn(move |send| {
            let folder = folder::look(&folders, &saved, &last, doubtful);
            send(Msg::Folder(Box::new(saved), Box::new(folder)));
        });
    }

    /// Puts what's in the folder on the edit page. Only Save puts it on the list.
    fn folder_seen(&mut self, was: &book::App, folder: Folder) {
        let Some(edit) = self.edit_app.as_mut().filter(|e| !e.new && e.app.id == was.id) else { return };
        let again = std::mem::take(&mut edit.watch.again);
        (edit.watch.since, edit.watch.done) = (None, Some(Instant::now()));
        // Another installer that was picked replaces the whole folder.
        if edit.source.is_some() || edit.step.is_some() {
            return;
        }
        let Some(saved) = self.book.apps.iter().find(|a| a.id == was.id) else { return };
        if again || saved.files != was.files {
            return self.look_at_folder();
        }
        let before = edit.folder.now.take().unwrap_or_else(|| saved.clone());
        let after = folder.now.clone().unwrap_or_else(|| saved.clone());
        edit.folder = folder;
        if before.files == after.files {
            return;
        }
        edit.app.take_over(&before, &after);
        let main = |app: &book::App| app.files.iter().find(|r| r.path == app.file).cloned();
        if main(&before) != main(&after) {
            (edit.programs, edit.ico) = (Vec::new(), None);
            self.list_programs();
        }
    }

    fn open_logs(&mut self) {
        let folders = self.folders.clone();
        self.spawn(move |send| send(Msg::Logs(logs::list(&folders, true))));
        self.go(View::Logs);
    }

    fn open_log(&mut self, entry: logs::Entry) {
        let file = entry.file.clone();
        self.log = Some((entry, None));
        self.spawn(move |send| {
            let text = std::fs::read(&file).map(|t| String::from_utf8_lossy(&t).replace("\r\n", "\n"));
            send(Msg::Log(file, text));
        });
        self.go(View::Log);
    }

    fn delete_logs(&mut self, which: Vec<PathBuf>) {
        self.deleting_logs = true;
        let folders = self.folders.clone();
        self.spawn(move |send| {
            let result = logs::delete(&folders, &which);
            send(Msg::LogsDeleted(result, logs::list(&folders, true)));
        });
    }

    /// Puts another installer on the edit page, which was picked or downloaded.
    fn take(&mut self, path: PathBuf, got: Option<Got>) {
        let Some(edit) = &mut self.edit_app else { return };
        let title = got.as_ref().and_then(|g| g.title.clone());
        // That goes with the rest of the old folder.
        edit.folder = Folder::default();
        edit.source = Some(path.clone());
        (edit.app.inside, edit.app.portable, edit.reading) = (String::new(), false, false);
        (edit.programs, edit.ico) = (Vec::new(), None);
        // A download has no folder of its own to copy.
        edit.whole_folder &= got.is_none() && !zips::is_zip(&path);
        edit.got = got;
        self.icons.remove(PICKED);
        if zips::is_zip(&path) {
            return self.look_inside(None);
        }
        self.read_icons(vec![(PICKED.into(), path.clone())]);
        self.spawn(move |send| {
            let stem = path.file_stem().map(|s| s.to_string_lossy().replace(['_', '-'], " "));
            let found = installer::detect(&path);
            // Only dummy installers carry this app's own name.
            send(Msg::Detected(found, win::product_name(&path).filter(|n| n != "PM Installer").or(title).or(stem)));
        });
    }

    /// The answer to an [`Ask`].
    pub fn picked(&mut self, ask: Ask, path: PathBuf) {
        match ask {
            Ask::Installer => self.take(path, None),
            Ask::Logo => {
                let Some(edit) = &mut self.edit_shop else { return };
                edit.busy = true;
                let (side, work) = (self.icon_side, self.folders.work.clone());
                self.spawn(move |send| {
                    send(Msg::Logo(Logo::from_picture(&path, &work).map(|logo| {
                        let file = work.join("logo.ico");
                        let picture = std::fs::create_dir_all(&work).and_then(|()| std::fs::write(&file, &logo.ico)).ok().and_then(|()| icons::read(&file, side, &work));
                        let _ = std::fs::remove_file(&file);
                        (logo, picture)
                    })));
                });
            }
            Ask::Wallpaper(pair, place) => self.wall_picked(pair, place, path),
            Ask::Bookmarks => self.import_bookmarks(&path),
            Ask::MainFolder => {
                let Check::Over(problems) = std::mem::replace(&mut self.check, Check::Copying) else { return };
                self.book.settings.main_folder = path.to_string_lossy().into_owned();
                self.save();
                let (book, folders) = (self.book.clone(), self.folders.clone());
                self.spawn(move |send| {
                    let result = tasks::restore(&book, &folders, &path, &problems);
                    let left = tasks::check(&book, &folders, &mut |n| send(Msg::Checked(n)));
                    send(Msg::Restored(result, left));
                });
            }
        }
    }

    /// The icon that fits what's on screen, as numbered in build.rs.
    pub fn icon(&self) -> u16 {
        let Some(queue) = self.queue.as_ref() else { return 1 };
        let run = queue.run.lock().unwrap();
        match run.over {
            false => 1,
            true if run.items.iter().any(|i| matches!(i.state, State::Failed)) => 3,
            true => 2,
        }
    }

    pub fn main_folder(&self) -> &str {
        &self.book.settings.main_folder
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.receive();
        self.keep_ready();
        self.fit_icons();
        if self.dialog.is_some() {
            // The page behind a question stays where it is.
            ui.input_mut(|i| [Key::Home, Key::End, Key::PageUp, Key::PageDown].map(|key| i.consume_key(Modifiers::NONE, key)));
        }
        if self.dialog.is_some() || !self.troubles.is_empty() {
            self.checkup.hands.full = None;
        } else if self.fills_screen() {
            return self.full_page(ui);
        }
        // Questions, errors and the end need the whole window.
        if self.dialog.is_some() || !self.troubles.is_empty() || self.closing || self.ending {
            self.bar = None;
        } else if self.bar.is_some() {
            return self.bar_page(ui);
        }
        let full = ui.ctx().viewport_rect();
        let mut area = Area { full, left: MARGIN, right: full.right() - MARGIN, foot: full.bottom() - MARGIN - kit::PILL_H };
        if self.closing || self.ending {
            let c = full.center();
            let said = if self.closing { "Removing the exclusion" } else { "Finishing the run" };
            kit::line(ui, c - vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, said, kit::title(), kit::TEXT, 440.0);
            kit::wave(ui, c + vec2(-99.0, 24.0), 198.0, 0);
            return;
        }
        area.foot -= self.strip(ui, full);
        match self.view {
            View::Apps => self.apps_page(ui, area),
            View::Commands => self.commands_page(ui, area),
            View::Maintenance => self.maintenance_page(ui, area),
            View::Starters => self.starters_page(ui, area),
            View::EditApp => self.edit_app_page(ui, area),
            View::Inside => self.inside_page(ui, area),
            View::Download => self.download_page(ui, area),
            View::Updates => self.updates_page(ui, area),
            View::MoreCommands => self.more_commands_page(ui, area),
            View::EditCommand => self.edit_command_page(ui, area),
            View::EditShop => self.edit_shop_page(ui, area),
            View::Bookmarks => self.bookmarks_page(ui, area),
            View::Specs => self.specs_page(ui, area),
            View::Parts => self.parts_page(ui, area),
            View::Part => self.part_page(ui, area),
            View::Cleanup => self.cleanup_page(ui, area),
            View::Logs => self.logs_page(ui, area),
            View::Log => self.log_page(ui, area),
            View::Sync => self.sync_page(ui, area),
            View::Run => self.run_page(ui, area),
        }
        let ctx = ui.ctx().clone();
        if self.dialog.is_none() {
            self.dialog = self.troubles.pop_front().map(Dialog::Trouble);
        }
        self.show_dialog(&ctx);
        self.toasts.show(&ctx, pos2(full.center().x, area.foot - 14.0), (full.width() - 80.0).min(460.0));
    }

    fn show_dialog(&mut self, ctx: &Context) {
        let Some(dialog) = &self.dialog else { return };
        let name = |id: &str| self.book.apps.iter().find(|a| a.id == id).map(|a| a.name.clone()).or(self.book.commands.iter().find(|c| c.id == id).map(|c| c.name.clone())).unwrap_or_default();
        let explained = |t: &Trouble| [t.why.as_str(), t.fix.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
        // The answer that does it is always the right one.
        let mut detail = String::new();
        let mut secret = None;
        let (title, body, other, yes, look) = match dialog {
            Dialog::DeleteApp(id) => (format!("Delete {}?", name(id)), "Its files are deleted from the drive too.".into(), "Cancel", "Delete", Look::Danger),
            Dialog::DeleteCommand(id) => (format!("Delete {}?", name(id)), String::new(), "Cancel", "Delete", Look::Danger),
            Dialog::CloseWhileBusy if self.drivers.job.is_some() => ("Close while drivers are being installed?".into(), "The ones that are in already stay. The one it's at may not work until it's installed again.".into(), "Keep going", "Close", Look::Danger),
            Dialog::CloseWhileBusy if self.checkup.job.as_ref().is_some_and(|j| j.step.is_some()) => ("Close in the middle of a fix?".into(), "What it's at may be left halfway.".into(), "Keep going", "Close", Look::Danger),
            Dialog::CloseWhileBusy if self.cleanup.job.is_some() => ("Close while apps are being removed?".into(), "What's gone already stays gone. The one it's at may leave parts behind.".into(), "Keep going", "Close", Look::Danger),
            Dialog::CloseWhileBusy if self.syncing() => ("Close while it's still syncing?".into(), "What was copied already stays. The next sync goes on from there.".into(), "Keep going", "Close", Look::Danger),
            Dialog::CloseWhileBusy if !self.busy() => ("Close while it's still working?".into(), "What isn't finished is thrown away. Installers that were there before stay.".into(), "Keep going", "Close", Look::Danger),
            Dialog::CloseWhileBusy => ("Close while it's still working?".into(), "What isn't finished is cancelled. Apps that are halfway may leave parts behind.".into(), "Keep going", "Close", Look::Danger),
            Dialog::RemoveApps => {
                let (title, body) = self.removal_question();
                (title, body, "Cancel", "Remove", Look::Danger)
            }
            Dialog::Restart => ("Restart this PC now?".into(), String::new(), "Later", "Restart", Look::Primary),
            Dialog::Step(part, index) => {
                let step = &check::fix::steps(*part)[*index];
                (format!("{}?", step.name), step.ask.into(), "Not now", "Go ahead", Look::Danger)
            }
            Dialog::StartupOptions => ("Show the startup options?".into(), check::fix::OPTIONS.ask.into(), "Not now", "Restart", Look::Primary),
            Dialog::LowBattery(percent, _) => (format!("Only {percent}% left in the battery"), "If it runs out halfway, apps may be left broken. Plug in the charger first.".into(), "Cancel", "Install anyway", Look::Danger),
            Dialog::CancelOne(_) => ("Stop Windows Installer halfway?".into(), "It's changing this PC right now. Parts of the app may be left behind, and the PC should be restarted before you try again.".into(), "Keep going", "Stop it", Look::Danger),
            Dialog::CancelAll => ("Cancel everything that isn't finished?".into(), "Apps that are halfway may leave parts behind. Finished ones stay.".into(), "Keep going", "Cancel all", Look::Danger),
            Dialog::DeleteLogs(which, before) => {
                let (title, all) = if which.len() == 1 { ("Delete 1 log?".to_owned(), "It's") } else { (format!("Delete {} logs?", which.len()), "They're") };
                (title, format!("{all} from before {before}. This can't be undone."), "Cancel", "Delete", Look::Danger)
            }
            Dialog::CantClear(t) => {
                detail = t.detail.clone();
                ("The exclusion is still in Windows Defender".into(), explained(t), "Close anyway", "Try again", Look::Primary)
            }
            Dialog::Password { typed, wrong, .. } => {
                secret = Some(typed.clone());
                (if *wrong { "That's not the password" } else { "Password" }.to_owned(), String::new(), "Cancel", "Unlock", Look::Primary)
            }
            Dialog::Trouble(t) => {
                detail = t.detail.clone();
                (t.what.clone(), explained(t), "Copy details", "OK", Look::Primary)
            }
        };
        let full = ctx.viewport_rect();
        let mut accept = false;
        let mut refuse = false;
        let mut away = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let now = ctx_time(ctx);
        // Its title changes while it's open.
        let id = egui::Id::unique(("dialog", if secret.is_some() { "password" } else { &title }));
        let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
        egui::Area::new(egui::Id::unique("dialog")).order(egui::Order::Foreground).fixed_pos(full.min).show(ctx, |ui| {
            const PAD: f32 = 24.0;
            ui.set_clip_rect(full);
            let behind = ui.interact(full, ui.scope_id().with("behind"), egui::Sense::click());
            let t = ((now - since) as f32 / 0.16).clamp(0.0, 1.0);
            if t < 1.0 {
                ctx.request_repaint();
            }
            ui.set_opacity(t);
            ui.painter().rect_filled(full, 0.0, egui::Color32::from_black_alpha(150));
            let width = (if detail.is_empty() { 420f32 } else { 540.0 }).min(full.width() - 48.0);
            let inner = width - 2.0 * PAD;
            let head_h = kit::height(ui, &title, kit::semi(18.0), inner);
            let text_h = if body.is_empty() { 0.0 } else { kit::height(ui, &body, kit::body(14.0), inner) + 10.0 };
            let detail_h = if detail.is_empty() { 0.0 } else { (kit::height(ui, &detail, kit::mono(13.0), inner - 28.0) + 22.0).min(150.0) + 16.0 };
            let secret_h = if secret.is_some() { kit::FIELD_H + 16.0 } else { 0.0 };
            let card = Rect::from_center_size(full.center(), vec2(width, PAD + head_h + text_h + detail_h + secret_h + 22.0 + kit::PILL_H + PAD));
            kit::floating(ui.painter(), card, 26);
            let at = card.min + vec2(PAD, PAD);
            kit::words(ui, at, &title, kit::semi(18.0), kit::TEXT, inner);
            kit::words(ui, at + vec2(0.0, head_h + 10.0), &body, kit::body(14.0), kit::DIM, inner);
            if !detail.is_empty() {
                let top = at.y + head_h + text_h + 16.0;
                kit::text_box(ui, Rect::from_min_size(pos2(at.x, top), vec2(inner, detail_h - 16.0)), "detail", &mut detail.clone(), false);
            }
            if let Some(typed) = &mut secret {
                kit::secret(ui, Rect::from_min_size(at + vec2(0.0, head_h + 16.0), vec2(inner, kit::FIELD_H)), "password", typed).request_focus();
            }
            let row = Rect::from_min_max(pos2(at.x, card.bottom() - PAD - kit::PILL_H), card.max - vec2(PAD, PAD));
            let clicked = kit::share(ui, row, &[(other, Look::Glass, true), (yes, look, true)]);
            (refuse, accept) = (clicked[0], clicked[1]);
            away |= behind.clicked() && !card.contains(behind.interact_pointer_pos().unwrap_or(card.center()));
        });
        if refuse && let Some(Dialog::Trouble(t)) = &self.dialog {
            ctx.copy_text(t.text());
            return self.say("Copied");
        }
        // A click outside is only ever the harmless answer.
        refuse |= away;
        if let (Some(now), Some(Dialog::Password { typed, wrong, .. })) = (secret, &mut self.dialog) {
            accept |= !refuse && ctx.input(|i| i.key_pressed(Key::Enter));
            *typed = now;
            if accept && typed.trim() != self.book.settings.password {
                (*typed, *wrong) = (String::new(), true);
                return ctx.request_repaint();
            }
        }
        if !(accept || refuse) {
            return;
        }
        ctx.data_mut(|d| d.remove::<f64>(id));
        ctx.request_repaint();
        match (self.dialog.take().unwrap(), accept) {
            (Dialog::DeleteApp(id), true) => self.delete_app(&id),
            (Dialog::DeleteCommand(id), true) => {
                self.book.commands.retain(|c| c.id != id);
                self.ticked.remove(&format!("c:{id}"));
                self.edit_command = None;
                self.save();
                self.go(View::Commands);
            }
            (Dialog::Step(part, index), true) => self.start_step(part, index),
            (Dialog::Step(..), false) => self.refuse_step(),
            (Dialog::StartupOptions, true) => self.startup_options(),
            (Dialog::LowBattery(_, jobs), true) => self.install_for_sure(jobs),
            (Dialog::RemoveApps, true) => self.remove_bloat(),
            (Dialog::CloseWhileBusy, true) => self.end(),
            (Dialog::CloseWhileBusy, false) => self.relaunch = false,
            (Dialog::CancelOne(index), true) => _ = self.queue.as_ref().map(|q| q.cancel(index)),
            (Dialog::CancelAll, true) => _ = self.queue.as_ref().map(|q| q.cancel_all()),
            (Dialog::Restart, true) => {
                #[cfg(feature = "dev")]
                return self.say("The real app would restart the PC now");
                #[cfg(not(feature = "dev"))]
                match std::process::Command::new("shutdown.exe").args(["/r", "/t", "5"]).spawn() {
                    Ok(_) => self.leave(),
                    Err(e) => self.complain(Trouble::io("The restart didn't start", &e)),
                }
            }
            (Dialog::DeleteLogs(which, _), true) => self.delete_logs(which),
            (Dialog::Password { then, .. }, true) => {
                self.unlocked = true;
                self.enter(then);
            }
            (Dialog::CantClear(_), true) => self.leave(),
            (Dialog::CantClear(_), false) => self.quit = true,
            _ => {}
        }
    }

    /// Closes the app and opens the new version in its place.
    fn restart_into_update(&mut self) {
        #[cfg(feature = "dev")]
        if crate::demo::on() {
            return self.say("The real app would open the new version now");
        }
        self.relaunch = true;
        self.close();
    }

    fn delete_app(&mut self, id: &str) {
        let dir = self.folders.app(id);
        if dir.exists()
            && let Err(e) = std::fs::remove_dir_all(&dir)
        {
            return self.complain(Trouble::io("Couldn't delete its files", &e).path("Folder", &dir));
        }
        self.book.apps.retain(|a| a.id != id);
        self.ticked.remove(&format!("a:{id}"));
        if let Some(updates) = &mut self.updates {
            updates.rows.retain(|(i, _)| i != id);
        }
        self.edit_app = None;
        self.save();
        self.back(View::Apps);
    }
}

fn ctx_time(ctx: &Context) -> f64 {
    ctx.input(|i| i.time)
}

fn key(job: &Job) -> String {
    match job {
        Job::App(a) => format!("a:{}", a.id),
        Job::Command(c) => format!("c:{}", c.id),
    }
}
