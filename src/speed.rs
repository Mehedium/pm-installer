//! What makes a weak PC feel faster: fewer programs that start with Windows, fewer effects, and
//! more room on the disk. Each is a switch. How it was goes into the note about this PC first, so
//! turning a switch back, or taking everything off the PC, brings exactly that back.
//!
//! It keeps to what Windows' own settings and Task Manager can change. Services, Windows Update and
//! Windows Defender are never touched.

use crate::{
    bloat, installer,
    shop::{Placed, Places},
    trouble::Trouble,
    win,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use winreg::{RegValue, enums::*};

/// Something with a switch.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Switch {
    Effects,
    CleanUp,
    Hibernation,
    /// A program that starts with Windows, by its name.
    Startup(String),
}

/// How the switches of a PC are. None for one that it doesn't have.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The effects are off.
    pub effects: Option<bool>,
    /// Windows cleans up by itself.
    pub clean_up: Option<bool>,
    /// The hibernation file is the small kind.
    pub hibernation: Option<bool>,
    pub startup: Vec<Startup>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Startup {
    pub name: String,
    pub on: bool,
    /// Some programs start from more than one place.
    entries: Vec<(Place, String)>,
}

pub fn look(to: &Places) -> State {
    // Someone else's settings can't be reached from here.
    let mine = to.mine();
    State { effects: mine.then(|| is_on(&EFFECTS, to)), clean_up: mine.then(|| is_on(&CLEAN_UP, to)), hibernation: hibernation(to).map(|kind| kind == REDUCED), startup: startup(to) }
}

pub fn set(to: &Places, what: &Switch, on: bool) -> Result<(), Trouble> {
    match what {
        Switch::Effects => {
            switch(&EFFECTS, |p| &mut p.effects, on, to).map_err(|e| Trouble::io("The effects couldn't be changed", &e))?;
            show(to);
            Ok(())
        }
        Switch::CleanUp => switch(&CLEAN_UP, |p| &mut p.clean_up, on, to).map_err(|e| Trouble::io("The monthly clean-up couldn't be changed", &e)),
        Switch::Hibernation => {
            let Some(now) = hibernation(to) else { return Ok(()) };
            let (noted, kind) = (to.placed().hibernation, if on { REDUCED } else { FULL });
            let before = if noted == 0 { now } else { noted };
            to.note_down(|p| p.hibernation = if before == kind { 0 } else { before })?;
            set_hibernation(to, kind)
        }
        Switch::Startup(name) => {
            let Some(one) = startup(to).into_iter().find(|s| s.name == *name) else { return Ok(()) };
            set_startup(&one, on, to)
        }
    }
}

/// Puts everything back that's still the way it was left.
pub fn undo(placed: &Placed, to: &Places) -> Result<(), Trouble> {
    let mine = to.mine();
    for before in placed.startup.iter().filter(|b| mine || b.place.shared()) {
        let now = before.place.read(&before.name, to);
        if before.place.on(&now) != before.place.on(&before.was) {
            before.place.write(&before.name, &before.was, to).map_err(|e| not_switched(&before.name, &e))?;
        }
    }
    if mine {
        for (settings, was) in [(&EFFECTS[..], &placed.effects), (&CLEAN_UP[..], &placed.clean_up)] {
            for (one, before) in settings.iter().filter_map(|s| Some((s, was.iter().find(|w| w.name == s.name)?))) {
                if one.read(to) == Some(one.ours(before.value)) {
                    one.write(before.value, to).map_err(|e| Trouble::io("Windows' settings couldn't be put back", &e).fact("Setting", one.name))?;
                }
            }
        }
        if !placed.effects.is_empty() {
            show(to);
        }
    }
    if placed.hibernation != 0 && hibernation(to).is_some_and(|now| now != placed.hibernation) {
        set_hibernation(to, placed.hibernation)?;
    }
    Ok(())
}

// ───────────────────────────────────────────────────────────── settings that are numbers

/// How a setting was before. None if it had never been set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Was {
    name: String,
    value: Option<u32>,
}

struct Setting {
    name: &'static str,
    at: At,
    /// What it is with the switch on, and with it off if it was never anything else.
    on: u32,
    off: Option<u32>,
    /// The switch shows how this one is.
    counts: bool,
}

enum At {
    /// Windows is asked with the first number and told with the second.
    Call(u32, u32),
    /// The same for windows that grow and shrink, which have a call of their own.
    Windows,
    /// A value in the user's part of the registry, under the name of the setting.
    Key(&'static str),
}

const VISUAL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VisualEffects";
const ADVANCED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const STORAGE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\StorageSense\\Parameters\\StoragePolicy";

const fn effect(name: &'static str, at: At) -> Setting {
    Setting { name, at, on: 0, off: Some(1), counts: true }
}

/// Smooth letters and small pictures of files stay, since without them Windows only looks broken.
const EFFECTS: [Setting; 11] = [
    effect("Animations in windows", At::Call(SPI_GETCLIENTAREAANIMATION, SPI_SETCLIENTAREAANIMATION)),
    effect("Animations of windows", At::Windows),
    effect("Animations of menus", At::Call(SPI_GETMENUANIMATION, SPI_SETMENUANIMATION)),
    effect("Animations of lists", At::Call(SPI_GETCOMBOBOXANIMATION, SPI_SETCOMBOBOXANIMATION)),
    effect("Smooth scrolling of lists", At::Call(SPI_GETLISTBOXSMOOTHSCROLLING, SPI_SETLISTBOXSMOOTHSCROLLING)),
    effect("Animations of tooltips", At::Call(SPI_GETTOOLTIPANIMATION, SPI_SETTOOLTIPANIMATION)),
    effect("Fading menus", At::Call(SPI_GETMENUFADE, SPI_SETMENUFADE)),
    effect("Fading menu items", At::Call(SPI_GETSELECTIONFADE, SPI_SETSELECTIONFADE)),
    effect("TaskbarAnimations", At::Key(ADVANCED)),
    effect("EnableTransparency", At::Key(PERSONALIZE)),
    // Tells Windows' own page about effects that they were picked by hand.
    Setting { name: "VisualFXSetting", at: At::Key(VISUAL), on: 3, off: Some(0), counts: false },
];

/// Windows calls it Storage Sense, and its values have numbers for names.
const CLEAN_UP: [Setting; 6] = [
    Setting { name: "01", at: At::Key(STORAGE), on: 1, off: Some(0), counts: true },
    // Every 30 days.
    Setting { name: "2048", at: At::Key(STORAGE), on: 30, off: None, counts: false },
    // Temporary files.
    Setting { name: "04", at: At::Key(STORAGE), on: 1, off: None, counts: false },
    // The recycle bin, for what has been in it for 30 days.
    Setting { name: "08", at: At::Key(STORAGE), on: 1, off: None, counts: false },
    Setting { name: "256", at: At::Key(STORAGE), on: 30, off: None, counts: false },
    // Never the downloads.
    Setting { name: "32", at: At::Key(STORAGE), on: 0, off: None, counts: false },
];

impl Setting {
    fn read(&self, to: &Places) -> Option<u32> {
        match self.at {
            At::Key(path) => to.look(false, path)?.get_value(self.name).ok(),
            _ if to.pretend.is_some() => to.look(false, "Effects").and_then(|k| k.get_value(self.name).ok()).or(Some(1)),
            At::Call(ask, _) => win::effect(ask),
            At::Windows => win::window_animation(),
        }
    }

    fn write(&self, value: Option<u32>, to: &Places) -> io::Result<()> {
        let in_key = |path: &str| {
            let key = to.personal(path)?;
            match value {
                Some(value) => key.set_value(self.name, &value),
                None => key.delete_value(self.name).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
            }
        };
        match (&self.at, value) {
            (At::Key(path), _) => in_key(path),
            _ if to.pretend.is_some() => in_key("Effects"),
            (At::Call(_, tell), Some(value)) => win::set_effect(*tell, value),
            (At::Windows, Some(value)) => win::set_window_animation(value),
            // Windows always has an answer for these, so there was one.
            (_, None) => Ok(()),
        }
    }

    /// What this program made of a setting that was `before`.
    fn ours(&self, before: Option<u32>) -> u32 {
        if before == Some(self.on) { self.off.unwrap_or(self.on) } else { self.on }
    }
}

fn is_on(settings: &[Setting], to: &Places) -> bool {
    settings.iter().filter(|s| s.counts).all(|s| s.read(to) == Some(s.on))
}

fn switch(settings: &[Setting], noted: fn(&mut Placed) -> &mut Vec<Was>, on: bool, to: &Places) -> io::Result<()> {
    let mut placed = to.placed();
    let was = std::mem::take(noted(&mut placed));
    let mut keep = Vec::new();
    let mut change = Vec::new();
    for one in settings {
        let now = one.read(to);
        // What it was before the first time counts.
        let before = was.iter().find(|w| w.name == one.name).map_or(now, |w| w.value);
        let next = match (on, before == Some(one.on)) {
            (true, _) => Some(one.on),
            (false, false) => before,
            (false, true) => one.off.or(before),
        };
        if next != before {
            keep.push(Was { name: one.name.into(), value: before });
        }
        if next != now {
            change.push((one, next));
        }
    }
    to.note_down(|p| *noted(p) = keep).map_err(|t| io::Error::other(t.what))?;
    change.into_iter().try_for_each(|(one, next)| one.write(next, to))
}

/// Has the desktop and open windows look at the settings again.
fn show(to: &Places) {
    if to.pretend.is_none() {
        for what in ["WindowMetrics", "TraySettings", "ImmersiveColorSet"] {
            win::settings_changed(what);
        }
    }
}

// ───────────────────────────────────────────────────────────── hibernation

/// The kinds of hibernation file. The small one is still enough to start Windows faster.
const REDUCED: u32 = 1;
const FULL: u32 = 2;

/// Which kind this PC has. None without one, and on a PC with a battery, which needs the full one
/// to keep open work when it runs empty.
fn hibernation(to: &Places) -> Option<u32> {
    let kind = if to.pretend.is_some() {
        to.look(true, "Power")?.get_value("HiberFileType").ok()?
    } else {
        win::batteries().is_empty().then(win::hibernation)?
    };
    matches!(kind, REDUCED | FULL).then_some(kind)
}

fn set_hibernation(to: &Places, kind: u32) -> Result<(), Trouble> {
    const WHAT: &str = "The hibernation file couldn't be changed";
    const NO_WINDOW: u32 = 0x0800_0000;
    if to.pretend.is_some() {
        return to.shared("Power").and_then(|k| k.set_value("HiberFileType", &kind)).map_err(|e| Trouble::io(WHAT, &e));
    }
    use std::os::windows::process::CommandExt;
    let tool = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()) + "\\System32\\powercfg.exe";
    let out = Command::new(tool).args(["/hibernate", "/type", if kind == REDUCED { "reduced" } else { "full" }]).creation_flags(NO_WINDOW).output().map_err(|e| Trouble::io(WHAT, &e))?;
    if out.status.success() {
        return Ok(());
    }
    // It was noted before, but nothing came of it.
    let _ = to.note_down(|p| p.hibernation = 0);
    let said = [out.stdout, out.stderr].concat();
    Err(Trouble::new(WHAT, "Windows refused it.", "Leave it as it is. Everything else works without it.").fact("Windows says", String::from_utf8_lossy(&said)))
}

/// How many bytes the small hibernation file saves: it's a fifth of the memory instead of two.
pub fn saved(memory_gb: f32) -> u64 {
    (memory_gb as f64 / 5.0 * (1u64 << 30) as f64) as u64
}

// ───────────────────────────────────────────────────────────── what starts with Windows

/// Where a program is told to start with Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Place {
    /// The registry, for this user, for everyone, and for everyone by a 32-bit program.
    User,
    Everyone,
    Everyone32,
    /// The Startup folders of the Start menu.
    UserFolder,
    EveryoneFolder,
    /// An app from the Store. Its name is its family and the task in it.
    Package,
}

/// How a program was before its switch was used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Before {
    place: Place,
    name: String,
    was: Vec<u8>,
}

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_32: &str = "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";
const PACKAGES: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";

impl Place {
    fn shared(self) -> bool {
        matches!(self, Place::Everyone | Place::Everyone32 | Place::EveryoneFolder)
    }

    /// Where Task Manager writes down what it turned off, and under which name.
    fn switch(self, name: &str) -> (String, &str) {
        match self {
            Place::User | Place::Everyone => (format!("{APPROVED}\\Run"), name),
            Place::Everyone32 => (format!("{APPROVED}\\Run32"), name),
            Place::UserFolder | Place::EveryoneFolder => (format!("{APPROVED}\\StartupFolder"), name),
            Place::Package => (format!("{PACKAGES}\\{name}"), "State"),
        }
    }

    /// Nothing for one that was never switched.
    fn read(self, name: &str, to: &Places) -> Vec<u8> {
        let (path, value) = self.switch(name);
        to.look(self.shared(), &path).and_then(|k| k.get_raw_value(value).ok()).map(|v| v.bytes.to_vec()).unwrap_or_default()
    }

    fn write(self, name: &str, bytes: &[u8], to: &Places) -> io::Result<()> {
        let (path, value) = self.switch(name);
        let key = if self.shared() { to.shared(&path) } else { to.personal(&path) }?;
        if bytes.is_empty() {
            return key.delete_value(value).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
        }
        key.set_raw_value(value, &RegValue { bytes: bytes.to_vec().into(), vtype: if self == Place::Package { REG_DWORD } else { REG_BINARY } })
    }

    fn on(self, bytes: &[u8]) -> bool {
        match self {
            Place::Package => bytes.first() == Some(&2),
            _ => bytes.first().is_none_or(|b| b % 2 == 0),
        }
    }

    /// What Windows itself writes for on and off. Off comes with the time it was turned off.
    fn bytes(self, on: bool) -> Vec<u8> {
        match (self, on) {
            (Place::Package, _) => vec![if on { 2 } else { 1 }, 0, 0, 0],
            (_, true) => vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            (_, false) => {
                // Windows counts in tenths of a microsecond from 1601.
                let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_nanos() as u64 / 100) + 116_444_736_000_000_000;
                [3, 0, 0, 0].into_iter().chain(now.to_le_bytes()).collect()
            }
        }
    }
}

fn not_switched(name: &str, e: &io::Error) -> Trouble {
    Trouble::io(format!("The startup of {name} couldn't be changed"), e)
}

fn set_startup(one: &Startup, on: bool, to: &Places) -> Result<(), Trouble> {
    let noted = to.placed().startup;
    let before = |place: Place, name: &str| noted.iter().find(|b| b.place == place && b.name == name).map_or_else(|| place.read(name, to), |b| b.was.clone());
    let all: Vec<Before> = one.entries.iter().map(|(place, name)| Before { place: *place, name: name.clone(), was: before(*place, name) }).collect();
    // If only some of its places were on before, only those are turned on again.
    let some = all.iter().any(|b| b.place.on(&b.was));
    let next = |b: &Before| if on { !some || b.place.on(&b.was) } else { false };
    to.note_down(|p| {
        p.startup.retain(|n| !all.iter().any(|b| b.place == n.place && b.name == n.name));
        p.startup.extend(all.iter().filter(|b| next(b) != b.place.on(&b.was)).cloned());
    })?;
    for b in &all {
        let bytes = if next(b) == b.place.on(&b.was) { b.was.clone() } else { b.place.bytes(next(b)) };
        b.place.write(&b.name, &bytes, to).map_err(|e| not_switched(&one.name, &e))?;
    }
    Ok(())
}

/// Every program that starts with Windows and can do without, by name.
fn startup(to: &Places) -> Vec<Startup> {
    let mut all: Vec<Startup> = Vec::new();
    let mut add = |place: Place, entry: String, name: String| {
        let on = place.on(&place.read(&entry, to));
        match all.iter_mut().find(|s| s.name.eq_ignore_ascii_case(&name)) {
            Some(one) => {
                one.on |= on;
                one.entries.push((place, entry));
            }
            None => all.push(Startup { name, on, entries: vec![(place, entry)] }),
        }
    };
    let mine = to.mine();
    for (place, path) in [(Place::User, RUN), (Place::Everyone, RUN), (Place::Everyone32, RUN_32)] {
        let Some(key) = to.look(place.shared(), path).filter(|_| mine || place.shared()) else { continue };
        for value in key.enum_values().flatten().map(|(name, _)| name) {
            let line = win::expand(key.get_value::<String, _>(&value).unwrap_or_default().trim());
            let Some(file) = installer::file_in(&line).map(PathBuf::from) else { continue };
            if let Some(name) = called(&file, &line, &value, to) {
                add(place, value, name);
            }
        }
    }
    for place in [Place::UserFolder, Place::EveryoneFolder] {
        let Some(folder) = to.startup_folder(place.shared()).filter(|_| mine || place.shared()) else { continue };
        for file in fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()) {
            let (Some(entry), Some(stem)) = (file.file_name().and_then(|n| n.to_str()), file.file_stem().and_then(|n| n.to_str())) else { continue };
            if entry.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            // A shortcut has a name that people know already.
            let target = win::shortcut_target(&file).unwrap_or_else(|| file.clone());
            if called(&target, "", stem, to).is_some() {
                add(place, entry.to_owned(), stem.to_owned());
            }
        }
    }
    if let Some(families) = to.look(false, PACKAGES).filter(|_| mine) {
        for family in families.enum_keys().flatten() {
            let Ok(tasks) = families.open_subkey_with_flags(&family, KEY_READ) else { continue };
            for task in tasks.enum_keys().flatten() {
                // 0 is for an app that could start with Windows, but was never told to.
                let state = tasks.open_subkey_with_flags(&task, KEY_READ).and_then(|k| k.get_value::<u32, _>("State")).unwrap_or(0);
                let package = family.split('_').next().unwrap_or(&family);
                if matches!(state, 1 | 2) && !needed(package) {
                    add(Place::Package, format!("{family}\\{task}"), bloat::known(package).map_or_else(|| words(package), str::to_owned));
                }
            }
        }
    }
    all.sort_by_key(|s| s.name.to_lowercase());
    all
}

/// What people call a program that starts with Windows. None if it has to keep doing that, or isn't
/// there any more.
fn called(file: &Path, line: &str, entry: &str, to: &Places) -> Option<String> {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase() + "\\";
    // Windows' own parts and those of drivers are in here.
    if file.to_string_lossy().to_lowercase().starts_with(&system) || (to.pretend.is_none() && file.is_absolute() && !file.exists()) {
        return None;
    }
    let says = |what: &str| win::about(file, what).unwrap_or_default();
    // An updater that starts the program it belongs to.
    let started = line.split_once("--processStart ").map(|(_, rest)| rest.trim_matches('"').split(['"', ' ']).next().unwrap_or_default().trim_end_matches(".exe").to_owned());
    let name = started.unwrap_or_else(|| says("FileDescription"));
    let name = if name.is_empty() { entry.to_owned() } else { name };
    let maker = says("CompanyName");
    let stays = [name.as_str(), &maker, entry].into_iter().any(needed);
    (!stays).then_some(name)
}

/// Whether this is a security program, or one that makes a part of the PC work: its touchpad,
/// sound, graphics or special keys.
fn needed(name: impl AsRef<str>) -> bool {
    const MAKERS: [&str; 15] = ["synaptics", "elan", "elantech", "alps", "realtek", "realteksemiconductorcorp", "intel", "nvidia", "amd", "advanced micro devices", "waves", "conexant", "dolby", "dts", "hotkey"];
    let name = name.as_ref();
    let plain: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let spaced = format!(" {} ", plain.split_whitespace().collect::<Vec<_>>().join(" "));
    bloat::security(name) || spaced.contains(" windows security ") || spaced.contains(" windows defender ") || MAKERS.iter().any(|m| spaced.contains(&format!(" {m} ")))
}

/// `SomeMaker.PhotoEditor` as `Photo Editor`.
fn words(package: &str) -> String {
    let name = package.rsplit('.').next().unwrap_or(package);
    let mut out = String::new();
    let mut last = ' ';
    for c in name.chars() {
        if c.is_uppercase() && last.is_lowercase() {
            out.push(' ');
        }
        out.push(c);
        last = c;
    }
    out
}

/// Fills a pretend PC with programs that start with Windows, one of them turned off, and one that
/// has to stay.
#[cfg(feature = "dev")]
pub fn furnish(to: &Places) -> io::Result<()> {
    let run = to.personal(RUN)?;
    for (name, line) in [("Microsoft OneDrive", "C:\\Demo\\OneDrive.exe /background"), ("Discord", "C:\\Demo\\Update.exe --processStart Discord.exe"), ("Spotify", "C:\\Demo\\Spotify.exe"), ("Steam", "\"C:\\Demo\\steam.exe\" -silent")] {
        run.set_value(name, &line)?;
    }
    to.shared(RUN)?.set_value("Realtek HD Audio", &"C:\\Demo\\sound.exe")?;
    to.shared(RUN_32)?.set_value("Adobe Updater Startup Utility", &"C:\\Demo\\updater.exe")?;
    to.personal(&format!("{PACKAGES}\\Microsoft.YourPhone_8wekyb3d8bbwe\\Start"))?.set_value("State", &2u32)?;
    if let Some(folder) = to.startup_folder(true) {
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("AnyDesk.lnk"), "")?;
    }
    Place::User.write("Steam", &Place::User.bytes(false), to)?;
    to.shared("Power")?.set_value("HiberFileType", &FULL)
}

/// Switches for pictures.
#[cfg(feature = "dev")]
pub fn sample(effects: Option<bool>, clean_up: Option<bool>, hibernation: Option<bool>) -> State {
    let startup = [("Adobe Updater Startup Utility", true), ("AnyDesk", true), ("Discord", false), ("Microsoft Edge", true), ("Microsoft OneDrive", true), ("Microsoft Teams", false), ("Phone Link", true), ("Spotify", true)];
    State { effects, clean_up, hibernation, startup: startup.map(|(name, on)| Startup { name: name.into(), on, entries: Vec::new() }).into() }
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;
    use crate::queue::tests::{Clean, pretend_pc};

    fn pc(name: &str) -> (Places, Clean) {
        let root = std::env::temp_dir().join(format!("pm installer {name}-{}", std::process::id()));
        let key = format!("Software\\PM Installer Test {name}-{}", std::process::id());
        (pretend_pc(&root, &key), Clean(root, key))
    }

    fn names(to: &Places) -> Vec<(String, bool)> {
        startup(to).into_iter().map(|s| (s.name, s.on)).collect()
    }

    #[test]
    fn startup_apps_are_switched_the_way_windows_does_it() {
        let (to, _clean) = pc("startup");
        let run = to.personal(RUN).unwrap();
        run.set_value("OneDrive", &"\"C:\\No such\\OneDrive.exe\" /background").unwrap();
        run.set_value("Discord", &"C:\\No such\\Update.exe --processStart Discord.exe").unwrap();
        run.set_value("Kaspersky", &"C:\\No such\\avp.exe").unwrap();
        run.set_value("Tray", &"%SystemRoot%\\System32\\tray.exe").unwrap();
        to.shared(RUN).unwrap().set_value("onedrive", &"C:\\No such\\OneDrive.exe").unwrap();
        to.shared(RUN_32).unwrap().set_value("Realtek sound", &"C:\\No such\\sound.exe").unwrap();
        let folder = to.startup_folder(true).unwrap();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Player.lnk"), "").unwrap();
        fs::write(folder.join("desktop.ini"), "").unwrap();
        for (family, state) in [("Microsoft.YourPhone_8wekyb3d8bbwe", 2u32), ("Some.PhotoEditor_abc", 1), ("Some.Other_abc", 0)] {
            to.personal(&format!("{PACKAGES}\\{family}\\Start")).unwrap().set_value("State", &state).unwrap();
        }
        // One of the two was off already.
        let off = [3u8, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9];
        Place::Everyone.write("onedrive", &off, &to).unwrap();
        let first = names(&to);
        let all = |on: [bool; 5]| ["Discord", "OneDrive", "Phone Link", "Photo Editor", "Player"].map(str::to_owned).into_iter().zip(on).collect::<Vec<_>>();
        assert_eq!(first, all([true, true, true, false, true]));

        let flip = |name: &str, on: bool| set(&to, &Switch::Startup(name.into()), on).unwrap();
        for name in ["OneDrive", "Phone Link", "Player"] {
            flip(name, false);
        }
        assert_eq!(names(&to), all([true, false, false, false, false]));
        let now = Place::User.read("OneDrive", &to);
        assert!(now.len() == 12 && now[0] == 3 && now[4..] != [0; 8], "{now:?}");
        assert_eq!(Place::EveryoneFolder.read("Player.lnk", &to)[0], 3);
        assert!(to.used());

        // Back on is exactly how it was, down to the one that was off.
        flip("OneDrive", true);
        assert!(Place::User.read("OneDrive", &to).is_empty());
        assert_eq!(Place::Everyone.read("onedrive", &to), off);
        flip("Phone Link", true);
        flip("Player", true);
        assert_eq!(names(&to), first);
        assert!(!to.used(), "there's nothing left to put back");

        // Taking everything off the PC only undoes what nobody changed since.
        flip("OneDrive", false);
        flip("Photo Editor", true);
        flip("Discord", false);
        Place::User.write("Discord", &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &to).unwrap();
        to.clear().unwrap();
        assert_eq!(names(&to), first);
        assert_eq!(Place::User.read("Discord", &to)[0], 2, "someone turned it on in Task Manager");
        assert!(!to.used());
    }

    #[test]
    fn windows_settings_come_back_as_they_were() {
        let (to, _clean) = pc("speed");
        assert_eq!(look(&to), State { effects: Some(false), clean_up: Some(false), hibernation: None, startup: Vec::new() });
        to.personal(PERSONALIZE).unwrap().set_value("EnableTransparency", &0u32).unwrap();
        to.personal(STORAGE).unwrap().set_value("32", &1u32).unwrap();
        to.shared("Power").unwrap().set_value("HiberFileType", &FULL).unwrap();
        let value = |path: &str, name: &str| to.look(false, path).and_then(|k| k.get_value::<u32, _>(name).ok());

        for what in [Switch::Effects, Switch::CleanUp, Switch::Hibernation] {
            set(&to, &what, true).unwrap();
            // Pressing it twice doesn't forget how it was.
            set(&to, &what, true).unwrap();
        }
        assert_eq!(look(&to), State { effects: Some(true), clean_up: Some(true), hibernation: Some(true), startup: Vec::new() });
        assert_eq!((value(ADVANCED, "TaskbarAnimations"), value(VISUAL, "VisualFXSetting"), value(STORAGE, "32"), value(STORAGE, "2048")), (Some(0), Some(3), Some(0), Some(30)));
        set(&to, &Switch::Effects, false).unwrap();
        assert_eq!((value(ADVANCED, "TaskbarAnimations"), value(VISUAL, "VisualFXSetting"), value(PERSONALIZE, "EnableTransparency")), (None, None, Some(1)), "transparency was off before, and off means on now");
        set(&to, &Switch::CleanUp, false).unwrap();
        assert_eq!((value(STORAGE, "01"), value(STORAGE, "32"), value(STORAGE, "2048")), (None, Some(1), None));

        // All of it goes with the rest that's taken off the PC, except what was changed since.
        set(&to, &Switch::CleanUp, true).unwrap();
        to.personal(STORAGE).unwrap().set_value("2048", &7u32).unwrap();
        to.clear().unwrap();
        assert_eq!((value(PERSONALIZE, "EnableTransparency"), value(STORAGE, "01"), value(STORAGE, "2048")), (Some(0), None, Some(7)));
        assert_eq!((hibernation(&to), to.used()), (Some(FULL), false));

        // Someone else's settings are left alone, and the PC's own ones aren't.
        fs::create_dir_all(to.pretend.as_ref().unwrap().join("another account")).unwrap();
        assert_eq!(look(&to), State { hibernation: Some(false), ..State::default() });
    }

    #[test]
    fn leaves_out_what_a_pc_needs() {
        for name in ["Synaptics TouchPad", "Realtek HD Audio Manager", "NVIDIA Corporation", "Intel(R) Graphics", "HP Hotkey Support", "Avast Antivirus", "Windows Security notification icon", "RealtekSemiconductorCorp.RealtekAudioControl"] {
            assert!(needed(name), "{name}");
        }
        for name in ["Microsoft OneDrive", "Steam", "Spotify", "Wavesurfer", "Intellij", "Adobe Updater"] {
            assert!(!needed(name), "{name}");
        }
        assert_eq!((words("SomeMaker.PhotoEditor"), words("Plain")), ("Photo Editor".into(), "Plain".into()));
        assert_eq!(crate::files::size_text(saved(8.0)), "1.6 GB");
    }

    /// How this PC's switches are. It only reads.
    #[test]
    #[ignore = "asks this PC"]
    fn what_this_pc_starts() {
        let mut real = pc("real").0;
        (real.pretend, real.machine) = (None, true);
        println!("{:#?}", look(&real));
        for one in &EFFECTS {
            println!("{}: {:?}", one.name, one.read(&real));
        }
        println!("hibernation {}, {} batteries", win::hibernation(), win::batteries().len());
    }
}
