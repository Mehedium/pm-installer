//! Pins on the taskbar: File Explorer, then the apps that are set to be pinned. Edge and the
//! Microsoft Store lose theirs, unless a person pinned them.
//!
//! Windows keeps its pins in one registry value, and newer versions don't let any program but
//! their own write to it. That value is only ever read here. Changes go through Windows' own list
//! object, which versions before 24H2 still listen to. On Windows 11 the rest goes through the
//! documented way for companies: a layout file that a policy points to, which only stays for the
//! moment it takes to be read. Either way, what counts is what the list says afterwards.

use crate::{
    book::App,
    files, installer,
    shop::Places,
    trouble::Trouble,
    win::{self, com},
};
use std::{
    ffi::c_void,
    fs, io,
    path::{Path, PathBuf},
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::UI::Shell::{ILCreateFromPathW, ILFree},
    core::GUID,
};
use winreg::{RegKey, enums::*};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Origin {
    Windows,
    Person,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
struct Pin {
    /// Its shortcut, such as `Brave.lnk`. Apps from the Store have none.
    file: String,
    app_id: String,
    origin: Origin,
    /// What Windows knows it by.
    raw: Vec<u8>,
}

const EXPLORER: &str = "Microsoft.Windows.Explorer";
const STORE: &str = "Microsoft.WindowsStore_8wekyb3d8bbwe!App";

impl Pin {
    fn name(&self) -> &str {
        match self.app_id.as_str() {
            STORE => "Microsoft Store",
            _ if !self.file.is_empty() => self.file.trim_end_matches(".lnk"),
            id => id,
        }
    }

    fn unwanted(&self) -> bool {
        ["MSEdge", "Microsoft.MicrosoftEdge_8wekyb3d8bbwe!MicrosoftEdge", STORE].contains(&self.app_id.as_str())
    }
}

/// Windows' list: one byte, a length and a shell path for each pin, then 0xFF.
fn read(data: &[u8]) -> Option<Vec<Pin>> {
    let mut pins = Vec::new();
    let mut rest = data;
    while let Some((kind, after)) = rest.split_first() {
        if *kind == 0xff {
            break;
        }
        let (len, after) = after.split_first_chunk::<4>()?;
        let (raw, after) = after.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        pins.push(pin(raw));
        rest = after;
    }
    Some(pins)
}

/// The shell path is made of blocks, and each has a mark that says what it holds.
fn pin(raw: &[u8]) -> Pin {
    // The last one is about the pin itself. Those before it are about its folders.
    let block = |mark: u8| raw.windows(4).rposition(|w| w == [mark, 0, 0xef, 0xbe]);
    let text = |at: usize| {
        let units: Vec<u16> = raw.get(at..).unwrap_or_default().as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
        String::from_utf16_lossy(&units)
    };
    let file = block(0x04).filter(|at| *at >= 4).map(|at| {
        let version = u16::from_le_bytes([raw[at - 2], raw[at - 1]]);
        // How much comes before the name has grown with Windows.
        text(at - 4 + match version {
            9.. => 46,
            8 => 42,
            _ => 38,
        })
    });
    let app_id = block(0x1d).map(|at| text(at + 6)).unwrap_or_default();
    let store: Vec<u8> = STORE.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let app_id = if app_id.is_empty() && raw.windows(store.len()).any(|w| w == store) { STORE.to_owned() } else { app_id };
    let origin = match block(0x1e).map(|at| text(at + 6)).as_deref() {
        Some("UserPinned") => Origin::Person,
        Some("SystemPinned") => Origin::Windows,
        _ => Origin::Unknown,
    };
    Pin { file: file.filter(|f| f.to_lowercase().ends_with(".lnk")).unwrap_or_default(), app_id, origin, raw: raw.to_owned() }
}

// ───────────────────────────────────────────────────────────── the taskbar

const LIST: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Taskband";
const POLICY: &str = "Software\\Policies\\Microsoft\\Windows\\Explorer";

/// A taskbar to work on. A development build only ever gets a pretend one, kept in a text file.
struct Taskbar {
    pretend: Option<PathBuf>,
    /// Where a layout file goes.
    layout: PathBuf,
}

impl Taskbar {
    fn build(&self) -> u32 {
        // A pretend one can be as strict as Windows 11 24H2.
        if self.pretend.is_some() { if self.strict() { 26100 } else { 19045 } } else { win::build() }
    }

    fn strict(&self) -> bool {
        self.pretend.as_ref().is_some_and(|file| file.with_extension("strict").exists())
    }

    fn pins(&self) -> io::Result<Vec<Pin>> {
        if let Some(file) = &self.pretend {
            if !file.exists() {
                let line = |file: &str, id: &str| format!("{file}|{id}|w|\n");
                fs::create_dir_all(file.parent().unwrap())?;
                fs::write(file, line("Microsoft Edge.lnk", "MSEdge") + &line("File Explorer.lnk", EXPLORER) + &line("", STORE) + &line("", "microsoft.windowscommunicationsapps_8wekyb3d8bbwe!microsoft.windowslive.mail"))?;
            }
            return Ok(fs::read_to_string(file)?
                .lines()
                .filter_map(|line| {
                    let parts: Vec<&str> = line.split('|').collect();
                    let [file, id, origin, _] = parts[..] else { return None };
                    Some(Pin { file: file.into(), app_id: id.into(), origin: match origin {
                        "w" => Origin::Windows,
                        "p" => Origin::Person,
                        _ => Origin::Unknown,
                    }, raw: line.as_bytes().to_owned() })
                })
                .collect());
        }
        match RegKey::predef(HKEY_CURRENT_USER).open_subkey(LIST).and_then(|k| k.get_raw_value("Favorites")) {
            Ok(value) => read(&value.bytes).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Windows' list of pins is in a form PM Installer doesn't know")),
            // An account that was never signed in to.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// The program behind a pin.
    fn target(&self, pin: &Pin) -> Option<PathBuf> {
        if self.pretend.is_some() {
            return String::from_utf8_lossy(&pin.raw).rsplit('|').next().filter(|t| !t.is_empty()).map(PathBuf::from);
        }
        let dir = PathBuf::from(std::env::var_os("APPDATA")?).join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
        (!pin.file.is_empty()).then(|| win::shortcut_target(&dir.join(&pin.file)))?
    }

    /// Asks Windows to take a pin away, or to add one at the end. It may say yes and do nothing.
    fn change(&self, off: Option<&Pin>, on: Option<&Link>) -> io::Result<()> {
        if let Some(file) = &self.pretend {
            if self.strict() {
                return Ok(());
            }
            // Something that's over by the next try.
            if fs::remove_file(file.with_extension("busy")).is_ok() {
                return Err(io::Error::from(io::ErrorKind::ResourceBusy));
            }
            let mut lines: Vec<String> = fs::read_to_string(file)?.lines().map(str::to_owned).collect();
            lines.retain(|l| off.is_none_or(|p| l.as_bytes() != p.raw));
            lines.extend(on.map(pretend_line));
            return fs::write(file, lines.join("\n") + "\n");
        }
        const PINS: GUID = GUID::from_u128(0x90aa3a4e_1cba_4233_b8bb_535773d48449);
        const AS_LIST: GUID = GUID::from_u128(0x0dd79ae2_d156_45d4_9eeb_3b549769e940);
        /// Off, on, and who asks. 4 is Explorer itself.
        type Modify = unsafe extern "system" fn(*mut c_void, *const c_void, *const c_void, i32) -> i32;
        let _com = com::Use::start();
        let list = com::Object::new(&PINS, &AS_LIST)?;
        let on = on.map(|link| unsafe { ILCreateFromPathW(win::wide(&link.file).as_ptr()) });
        if on.is_some_and(|p| p.is_null()) {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        let off = off.map_or(ptr::null(), |p| p.raw.as_ptr());
        let result = unsafe { list.at::<Modify>(16)(list.0, off.cast(), on.map_or(ptr::null(), |p| p.cast_const().cast()), 4) };
        if let Some(on) = on {
            unsafe { ILFree(on) };
        }
        com::ok(result)
    }

    /// Whether someone else has already decided what's on the taskbar, or the Start menu.
    fn managed(&self) -> bool {
        self.pretend.is_none() && [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().any(|root| RegKey::predef(root).open_subkey(POLICY).is_ok_and(|k| k.get_raw_value("StartLayoutFile").is_ok() || k.get_raw_value("LockedStartLayout").is_ok()))
    }

    /// Has Windows 11 read a layout as it starts its taskbar again, and takes the policy back. What
    /// a person pinned isn't touched by it.
    fn by_policy(&self, text: &str, links: &[&Link]) -> io::Result<()> {
        if let Some(file) = &self.pretend {
            if file.with_extension("stubborn").exists() {
                return Ok(());
            }
            // Only this much of the format matters here: what's named stays, what isn't goes.
            let old = self.pins()?.into_iter().filter(|p| p.origin == Origin::Person || text.contains(&format!("\"{}\"", p.app_id))).map(|p| String::from_utf8_lossy(&p.raw).into_owned());
            return fs::write(file, old.chain(links.iter().map(|l| pretend_line(l))).collect::<Vec<_>>().join("\n") + "\n");
        }
        fs::create_dir_all(self.layout.parent().unwrap_or(Path::new(".")))?;
        fs::write(&self.layout, text)?;
        let result = RegKey::predef(HKEY_CURRENT_USER).create_subkey(POLICY).and_then(|(key, _)| {
            key.set_raw_value("StartLayoutFile", &winreg::RegValue { bytes: win::wide(&self.layout).iter().flat_map(|u| u.to_le_bytes()).collect(), vtype: REG_EXPAND_SZ })?;
            key.set_value("LockedStartLayout", &1u32)?;
            win::restart_shell()
        });
        if result.is_ok() {
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(15) && !self.pins().is_ok_and(|pins| links.iter().all(|l| pins.iter().any(|p| l.is(p, self)))) {
                thread::sleep(Duration::from_millis(500));
            }
        }
        tidy(&self.layout);
        // Once more without the policy, and long enough for the taskbar to read its list, to see
        // that they stay.
        result.and_then(|()| win::restart_shell())?;
        thread::sleep(Duration::from_secs(4));
        Ok(())
    }
}

fn pretend_line(link: &Link) -> String {
    format!("{}|{}|p|{}", link.file.file_name().unwrap_or_default().display(), link.target.display(), link.target.display())
}

/// Where a layout file goes, beside the folder for copies.
fn layout_file(work: &Path) -> PathBuf {
    work.with_file_name("taskbar.xml")
}

/// Takes back our own policy, if a run was cut short before it could. Anyone else's stays.
pub fn clean_up(work: &Path) {
    if layout_file(work).exists() {
        tidy(&layout_file(work));
    }
}

fn tidy(layout: &Path) {
    if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(POLICY, KEY_READ | KEY_WRITE)
        && key.get_value::<String, _>("StartLayoutFile").is_ok_and(|file| Path::new(&file) == layout)
    {
        let _ = key.delete_value("StartLayoutFile");
        let _ = key.delete_value("LockedStartLayout");
    }
    let _ = fs::remove_file(layout);
}

/// The layout for Windows 11. "Replace" is about Windows' own pins, so those that stay are in it.
fn layout(stay: &[&Pin], links: &[&Link]) -> String {
    let escape = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let mut list = format!("        <taskbar:DesktopApp DesktopApplicationID=\"{EXPLORER}\"/>\n");
    for link in links {
        list += &format!("        <taskbar:DesktopApp DesktopApplicationLinkPath=\"{}\"/>\n", escape(&link.file.display().to_string()));
    }
    for pin in stay.iter().filter(|p| !p.app_id.is_empty()) {
        let (kind, name) = if pin.app_id.contains('!') { ("UWA", "AppUserModelID") } else { ("DesktopApp", "DesktopApplicationID") };
        list += &format!("        <taskbar:{kind} {name}=\"{}\"/>\n", escape(&pin.app_id));
    }
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<LayoutModificationTemplate xmlns="http://schemas.microsoft.com/Start/2014/LayoutModification" xmlns:defaultlayout="http://schemas.microsoft.com/Start/2014/FullDefaultLayout" xmlns:start="http://schemas.microsoft.com/Start/2014/StartLayout" xmlns:taskbar="http://schemas.microsoft.com/Start/2014/TaskbarLayout" Version="1">
  <CustomTaskbarLayoutCollection PinListPlacement="Replace">
    <defaultlayout:TaskbarLayout>
      <taskbar:TaskbarPinList>
{list}      </taskbar:TaskbarPinList>
    </defaultlayout:TaskbarLayout>
  </CustomTaskbarLayoutCollection>
</LayoutModificationTemplate>
"#
    )
}

// ───────────────────────────────────────────────────────────── shortcuts

/// A program's own shortcut, which is what gets pinned.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub file: PathBuf,
    target: PathBuf,
}

impl Link {
    fn is(&self, pin: &Pin, bar: &Taskbar) -> bool {
        let same = |a: &Path, b: &Path| a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy());
        !pin.file.is_empty() && self.file.file_name().is_some_and(|name| same(Path::new(name), Path::new(&pin.file))) || bar.target(pin).is_some_and(|target| same(&target, &self.target))
    }
}

const EXPLORER_LINK: &str = "File Explorer.lnk";

/// Every shortcut to a program in these folders, in their order. One that can't be read costs
/// nothing but itself.
pub fn links(folders: &[(PathBuf, bool)]) -> Vec<Link> {
    fn gather(dir: &Path, deeper: usize, all: &mut Vec<Link>) {
        let mut inside = Vec::new();
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = entry.path();
            if file.is_dir() {
                inside.push(file);
            } else if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
                // File Explorer's own doesn't lead to a file.
                && let Some(target) = win::shortcut_target(&file).or_else(|| file.ends_with(EXPLORER_LINK).then(PathBuf::new))
            {
                all.push(Link { file, target });
            }
        }
        if deeper > 0 {
            inside.iter().for_each(|dir| gather(dir, deeper - 1, all));
        }
    }
    let mut all = Vec::new();
    folders.iter().for_each(|(dir, inside)| gather(dir, if *inside { 4 } else { 0 }, &mut all));
    all
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// The shortcut that opens an app, by its name or, failing that, by the folder it's in.
pub fn find<'a>(all: &'a [Link], names: [&str; 2], folder: &str) -> Option<&'a Link> {
    /// What the shortcuts beside it are for.
    const OTHER: [&str; 16] = ["uninstall", "uninstaller", "remove", "help", "readme", "website", "manual", "license", "support", "reset", "documentation", "repair", "update", "updater", "safe", "news"];
    let folder = folder.trim_end_matches('\\').to_lowercase();
    // Not one that everything is in.
    let folder = (folder.matches('\\').count() >= 2).then(|| folder + "\\");
    let names = names.map(words);
    let score = |link: &Link| {
        let target = link.target.to_string_lossy().to_lowercase();
        // Those of MSI packages lead to a picture in Windows' own folder.
        if !target.ends_with(".exe") && !target.contains("\\installer\\{") {
            return None;
        }
        let stem = words(&link.file.file_stem()?.to_string_lossy());
        if stem.iter().any(|w| OTHER.contains(&w.as_str())) {
            return None;
        }
        let inside = folder.as_ref().is_some_and(|f| target.starts_with(f));
        let like = names.iter().filter(|n| !n.is_empty() && !stem.is_empty()).filter(|n| n.starts_with(&stem) || stem.starts_with(n)).map(|n| n.len().abs_diff(stem.len())).min();
        match like {
            Some(off) => Some((0, !inside, off)),
            None => inside.then_some((1, false, stem.len())),
        }
    };
    // Of equals the first one, so the Start menu comes before the desktop.
    all.iter().filter_map(|l| score(l).map(|s| (s, l))).min_by_key(|(s, _)| *s).map(|(_, l)| l)
}

// ───────────────────────────────────────────────────────────── all of it

fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

/// Pins these apps in this order, and says how that went. `mine` are the ids of apps pinned since
/// PM Installer was opened, which can be moved to keep the order.
pub fn arrange(apps: &[App], mine: &mut Vec<String>, to: &Places, work: &Path) -> Result<String, Trouble> {
    let bar = Taskbar { pretend: to.pretend.as_ref().map(|pc| pc.join("taskbar.txt")), layout: layout_file(work) };
    if bar.pretend.is_none() && !win::desktop_is_mine() {
        return Err(Trouble::new(
            "Another account is signed in",
            "PM Installer runs as an administrator that isn't the one using this PC right now, and Windows only lets it change that account's own taskbar.",
            "Sign in with an administrator account, or right-click each app in the Start menu and choose Pin to taskbar.",
        ));
    }
    let unread = |e: io::Error| Trouble::io("The taskbar couldn't be read", &e);
    let before = bar.pins().map_err(unread)?;
    let every = links(&to.link_folders());
    let (mut wanted, mut lost): (Vec<(&App, Link)>, Vec<String>) = Default::default();
    for app in apps {
        let link = if app.portable {
            to.links(&files::name(&app.name, &app.id)).into_iter().rev().find(|l| l.exists()).and_then(|file| Some(Link { target: win::shortcut_target(&file)?, file }))
        } else {
            find(&every, [&app.name, &app.listed_as], &installer::place(&app.name, &app.listed_as).0).cloned()
        };
        match link {
            Some(link) => wanted.push((app, link)),
            None => lost.push(app.name.clone()),
        }
    }
    let there = |pins: &[Pin], link: &Link| pins.iter().find(|p| link.is(p, &bar)).cloned();
    let explorer = |pins: &[Pin]| pins.iter().any(|p| p.app_id == EXPLORER || p.file.eq_ignore_ascii_case(EXPLORER_LINK));

    // Windows only adds at the end, so everything after a gap moves behind it.
    let mut refused = Vec::new();
    let mut go = |what: &str, off: Option<&Pin>, on: Option<&Link>| {
        if let Err(e) = bar.change(off, on) {
            refused.push(format!("{what}: {e}"));
        }
    };
    if !explorer(&before)
        && let Some(link) = every.iter().find(|l| l.file.ends_with(EXPLORER_LINK))
    {
        go("File Explorer", None, Some(link));
    }
    let gap = wanted.iter().position(|(_, link)| there(&before, link).is_none()).unwrap_or(wanted.len());
    let mut fresh = Vec::new();
    for (app, link) in &wanted[gap..] {
        match there(&before, link) {
            // One that was there before PM Installer came stays where it is.
            Some(_) if !mine.contains(&app.id) => continue,
            Some(pin) => go(&app.name, Some(&pin), None),
            None => fresh.push(app.id.clone()),
        }
        go(&app.name, None, Some(link));
    }
    for pin in before.iter().filter(|p| p.unwanted() && p.origin == Origin::Windows) {
        go(pin.name(), Some(pin), None);
    }

    let left = |pins: &[Pin]| pins.iter().filter(|p| p.unwanted() && p.origin == Origin::Windows).map(|p| p.name().to_owned()).collect::<Vec<_>>();
    let missing = |pins: &[Pin]| {
        let first = (!explorer(pins)).then(|| "File Explorer".to_owned());
        first.into_iter().chain(wanted.iter().filter(|(_, link)| there(pins, link).is_none()).map(|(app, _)| app.name.clone())).collect::<Vec<_>>()
    };
    let settled = |pins: &[Pin]| missing(pins).is_empty() && left(pins).is_empty();
    let look = |patience: u64| {
        let since = Instant::now();
        loop {
            let pins = bar.pins()?;
            if settled(&pins) || since.elapsed() > Duration::from_secs(patience) {
                return Ok(pins);
            }
            thread::sleep(Duration::from_millis(200));
        }
    };
    let mut after = look(if bar.pretend.is_some() { 0 } else { 3 }).map_err(unread)?;
    let (mut route, managed) = ("Windows' own list", bar.managed());
    if !settled(&after) && bar.build() >= 22000 && !managed {
        route = "a layout file";
        let stay: Vec<&Pin> = after.iter().filter(|p| p.origin != Origin::Person && !p.unwanted() && p.app_id != EXPLORER).collect();
        let links: Vec<&Link> = wanted.iter().map(|(_, link)| link).filter(|link| !after.iter().any(|p| p.origin == Origin::Person && link.is(p, &bar))).collect();
        if let Err(e) = bar.by_policy(&layout(&stay, &links), &links) {
            refused.push(format!("Layout file: {e}"));
        }
        after = look(if bar.pretend.is_some() { 0 } else { 10 }).map_err(unread)?;
    }

    let (missing, left) = (missing(&after), left(&after));
    mine.extend(fresh.into_iter().filter(|id| !mine.contains(id) && wanted.iter().any(|(app, link)| app.id == *id && there(&after, link).is_some())).collect::<Vec<_>>());
    let mut not: Vec<String> = apps.iter().map(|a| &a.name).filter(|n| missing.contains(n) || lost.contains(n)).cloned().collect();
    if !explorer(&after) {
        not.insert(0, "File Explorer".into());
    }
    if not.is_empty() && left.is_empty() {
        // Whoever pinned these is a person, or can't be told from one.
        let person = |origin: Origin| after.iter().filter(|p| p.unwanted() && p.origin == origin).map(|p| p.name().to_owned()).collect::<Vec<_>>();
        let mut said = format!("{} app{} pinned", apps.len(), if apps.len() == 1 { "" } else { "s" });
        for (names, why) in [(person(Origin::Person), "pinned by hand"), (person(Origin::Unknown), "possibly pinned by hand")] {
            if !names.is_empty() {
                said += &format!(". {} {why}, so not removed", listed(&names));
            }
        }
        return Ok(said);
    }
    let what = if not.is_empty() { format!("{} couldn't be removed", listed(&left)) } else { format!("{} couldn't be pinned", listed(&not)) };
    let why = if missing.is_empty() && !lost.is_empty() {
        "There's no shortcut to it in the Start menu or on the desktop, and Windows needs one."
    } else if managed {
        "The settings of a company or school decide what's on this PC's taskbar."
    } else {
        "This version of Windows didn't take the change from another program."
    };
    let fix = match (not.is_empty(), left.is_empty()) {
        (false, true) => "Right-click the app in the Start menu and choose Pin to taskbar.".to_owned(),
        (true, _) => "Right-click the icon on the taskbar and choose Unpin from taskbar.".to_owned(),
        _ => format!("Right-click the app in the Start menu and choose Pin to taskbar. {} can go with a right-click on the taskbar.", listed(&left)),
    };
    let all = |pins: &[Pin]| if pins.is_empty() { "nothing".to_owned() } else { pins.iter().map(Pin::name).collect::<Vec<_>>().join(", ") };
    Err(Trouble::new(what, why, fix)
        .fact("Windows build", bar.build())
        .fact("Tried with", route)
        .fact("Pinned before", all(&before))
        .fact("Pinned now", all(&after))
        .fact("No shortcut found for", lost.join(", "))
        .fact("Windows says", refused.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pin the way Windows writes it, with a name, an app and who pinned it.
    fn raw(file: &str, id: &str, origin: &str) -> Vec<u8> {
        let wide = |t: &str| t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let block = |mark: u8, version: u16, data: Vec<u8>| {
            let mut out = ((data.len() + 10) as u16).to_le_bytes().to_vec();
            out.extend(version.to_le_bytes());
            out.extend([mark, 0, 0xef, 0xbe]);
            out.extend(data);
            out.extend([0x1c, 0]);
            out
        };
        // A folder on the way there has a name too, but neither of the others.
        let mut item = vec![0x32; 21];
        for (mark, text) in [(4, "TaskBar"), (4, file), (0x1d, id), (0x1e, origin)] {
            if !text.is_empty() {
                let head = if mark == 4 { vec![7; 38] } else { vec![2, 0] };
                item.extend(block(mark, if mark == 4 { 9 } else { 0 }, [head, wide(text)].concat()));
            }
        }
        [((item.len() + 2) as u16).to_le_bytes().to_vec(), item, vec![0, 0]].concat()
    }

    fn list(pins: &[Vec<u8>]) -> Vec<u8> {
        let mut out: Vec<u8> = pins.iter().flat_map(|p| [vec![0], (p.len() as u32).to_le_bytes().to_vec(), p.clone()].concat()).collect();
        out.push(0xff);
        out
    }

    #[test]
    fn reads_windows_list() {
        let data = list(&[raw("Microsoft Edge.lnk", "MSEdge", "SystemPinned"), raw("ছবি.lnk", "C:\\Apps\\pics.exe", "UserPinned"), raw("Old.lnk", "", "")]);
        let pins = read(&data).unwrap();
        let short: Vec<_> = pins.iter().map(|p| (p.file.as_str(), p.app_id.as_str(), p.origin)).collect();
        assert_eq!(short, [("Microsoft Edge.lnk", "MSEdge", Origin::Windows), ("ছবি.lnk", "C:\\Apps\\pics.exe", Origin::Person), ("Old.lnk", "", Origin::Unknown)]);
        assert!(pins[0].unwanted() && !pins[1].unwanted());
        assert_eq!((read(&[0xff]), read(&[])), (Some(vec![]), Some(vec![])));
        // One that's cut short is no list at all, wherever it ends.
        for end in 1..data.len() - 1 {
            if let Some(pins) = read(&data[..end]) {
                assert!(pins.len() < 3 || end == data.len() - 1);
            }
        }
        // The Store's own pin has no shortcut, only its name somewhere inside.
        let odd: Vec<u8> = [vec![9; 33], STORE.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
        let store = &read(&list(&[odd])).unwrap()[0];
        assert!(store.unwanted() && store.name() == "Microsoft Store" && store.origin == Origin::Unknown);
    }

    #[test]
    fn finds_an_apps_own_shortcut() {
        let link = |file: &str, target: &str| Link { file: file.into(), target: target.into() };
        let all = [
            link("S\\VideoLAN\\VLC media player - reset preferences and cache files.lnk", "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe"),
            link("S\\VideoLAN\\VLC media player skinned.lnk", "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe"),
            link("S\\VideoLAN\\VLC media player.lnk", "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe"),
            link("S\\7-Zip\\7-Zip Help.lnk", "C:\\Program Files\\7-Zip\\7-zip.chm"),
            link("S\\7-Zip\\7-Zip File Manager.lnk", "C:\\Program Files\\7-Zip\\7zFM.exe"),
            link("S\\Firefox.lnk", "C:\\Program Files\\Mozilla Firefox\\firefox.exe"),
            link("S\\Firefox Private Browsing.lnk", "C:\\Program Files\\Mozilla Firefox\\private_browsing.exe"),
            link("S\\Prism.lnk", "C:\\Users\\R\\AppData\\Local\\Prism\\prism.exe"),
            link("S\\Reader\\Uninstall Reader.lnk", "C:\\Program Files\\Reader\\unins000.exe"),
            link("S\\Reader\\PDF viewer.lnk", "C:\\Program Files\\Reader\\r.exe"),
            link("S\\PdfCraft.lnk", "C:\\Windows\\Installer\\{1B2C}\\icon"),
            link("D\\VLC media player.lnk", "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe"),
            link("D\\AnyDesk.lnk", "C:\\Program Files (x86)\\AnyDesk\\AnyDesk.exe"),
        ];
        let get = |name: &str, listed: &str, folder: &str| find(&all, [name, listed], folder).map(|l| l.file.display().to_string()).unwrap_or_default();
        assert_eq!(get("VLC media player", "", "C:\\Program Files\\VideoLAN\\VLC"), "S\\VideoLAN\\VLC media player.lnk");
        assert_eq!(get("7-Zip", "7-Zip 26.06 (x64)", "C:\\Program Files\\7-Zip\\"), "S\\7-Zip\\7-Zip File Manager.lnk");
        assert_eq!(get("Firefox", "Mozilla Firefox (x64 en-US)", "C:\\Program Files\\Mozilla Firefox"), "S\\Firefox.lnk");
        assert_eq!(get("Prism Download Manager", "Prism", ""), "S\\Prism.lnk");
        assert_eq!(get("Adobe Thing", "Adobe Thing 9", "C:\\Program Files\\Reader"), "S\\Reader\\PDF viewer.lnk");
        assert_eq!(get("PdfCraft", "", ""), "S\\PdfCraft.lnk");
        assert_eq!(get("AnyDesk", "", ""), "D\\AnyDesk.lnk");
        assert_eq!(get("Something", "", "C:\\Program Files"), "");
    }

    #[test]
    fn writes_a_layout() {
        let mail = Pin { file: String::new(), app_id: "Mail_x!App".into(), origin: Origin::Windows, raw: vec![] };
        let link = Link { file: "C:\\Start\\Me & you.lnk".into(), target: "C:\\a.exe".into() };
        let text = layout(&[&mail], &[&link]);
        println!("{text}");
        let places = ["PinListPlacement=\"Replace\"", "DesktopApplicationID=\"Microsoft.Windows.Explorer\"", "DesktopApplicationLinkPath=\"C:\\Start\\Me &amp; you.lnk\"", "<taskbar:UWA AppUserModelID=\"Mail_x!App\"/>"].map(|part| text.find(part).unwrap());
        // Windows ignores a file with comments in it.
        assert!(places.is_sorted() && !text.contains("<!--"));
    }

    #[cfg(feature = "dev")]
    #[test]
    fn arranges_a_taskbar() {
        let pc = std::env::temp_dir().join(format!("pm installer taskbar-{}", std::process::id()));
        let _ = fs::remove_dir_all(&pc);
        let to = Places::pretend(&pc, &format!("Software\\PM Installer Test taskbar-{}", std::process::id()));
        let app = |name: &str| App { id: name.to_lowercase(), name: name.into(), ..App::default() };
        let install = |name: &str| win::shortcuts(Path::new(&format!("C:\\Apps\\{name}\\{name}.exe")), ("", 0), &[pc.join(format!("Start menu\\{name}.lnk"))]).unwrap();
        let now = || fs::read_to_string(pc.join("taskbar.txt")).unwrap().lines().map(|l| l.split('|').take(2).find(|p| !p.is_empty()).unwrap().replace(".lnk", "")).collect::<Vec<_>>();
        let mail = "microsoft.windowscommunicationsapps_8wekyb3d8bbwe!microsoft.windowslive.mail";
        let mut mine = Vec::new();
        for name in ["Bee", "Sea"] {
            install(name);
        }
        let go = |apps: &[App], mine: &mut Vec<String>| arrange(apps, mine, &to, &pc.join("work"));
        assert_eq!(go(&[app("Bee"), app("Sea")], &mut mine).unwrap(), "2 apps pinned");
        assert_eq!(now(), ["File Explorer", mail, "Bee", "Sea"]);
        assert_eq!(mine, ["bee", "sea"]);

        // One that comes later still gets its own place.
        let t = go(&[app("Ay"), app("Bee"), app("Sea")], &mut mine).unwrap_err();
        assert!(t.what == "Ay couldn't be pinned" && t.why.contains("no shortcut") && t.detail.contains("No shortcut found for: Ay"), "{t:?}");
        install("Ay");
        assert_eq!(go(&[app("Ay"), app("Bee"), app("Sea")], &mut mine).unwrap(), "3 apps pinned");
        assert_eq!(now(), ["File Explorer", mail, "Ay", "Bee", "Sea"]);

        // What a customer pinned stays, and stays where it is.
        fs::write(pc.join("taskbar.txt"), "Microsoft Edge.lnk|MSEdge|p|\nBee.lnk|x|p|\nMine.lnk|y|p|\n|Microsoft.WindowsStore_8wekyb3d8bbwe!App|?|\n").unwrap();
        let t = go(&[app("Ay")], &mut Vec::new()).unwrap_err();
        assert_eq!(t.what, "File Explorer couldn't be pinned");
        fs::write(pc.join("taskbar.txt"), "Microsoft Edge.lnk|MSEdge|p|\nBee.lnk|x|p|\nMine.lnk|y|p|\n|Microsoft.WindowsStore_8wekyb3d8bbwe!App|?|\n").unwrap();
        install("File Explorer");
        let said = go(&[app("Ay"), app("Bee")], &mut Vec::new()).unwrap();
        assert_eq!(said, "2 apps pinned. Microsoft Edge pinned by hand, so not removed. Microsoft Store possibly pinned by hand, so not removed");
        assert_eq!(now(), ["Microsoft Edge", "Bee", "Mine", STORE, "File Explorer", "Ay"]);

        // Windows 11 24H2 says yes and does nothing, until it's given a layout.
        let _ = fs::remove_file(pc.join("taskbar.txt"));
        fs::write(pc.join("taskbar.strict"), "").unwrap();
        fs::write(pc.join("taskbar.stubborn"), "").unwrap();
        let t = go(&[app("Ay"), app("Bee"), app("Sea")], &mut Vec::new()).unwrap_err();
        assert!(t.what == "Ay, Bee and 1 more couldn't be pinned" && t.fix.contains("Microsoft Edge and Microsoft Store can go") && t.detail.contains("Tried with: a layout file"), "{t:?}");
        fs::remove_file(pc.join("taskbar.stubborn")).unwrap();
        assert_eq!(go(&[app("Ay"), app("Bee")], &mut Vec::new()).unwrap(), "2 apps pinned");
        assert_eq!(now(), ["File Explorer", mail, "Ay", "Bee"]);
        fs::remove_dir_all(&pc).unwrap();
    }

    /// Reads this PC's real taskbar, and changes nothing.
    #[test]
    #[ignore]
    fn this_pc() {
        let bar = Taskbar { pretend: None, layout: PathBuf::new() };
        for pin in bar.pins().unwrap() {
            println!("{:?} {:?} {:?} {} {:?}", pin.file, pin.app_id, pin.origin, pin.unwanted(), bar.target(&pin));
        }
        println!("the desktop is mine: {}, build {}, managed {}", win::desktop_is_mine(), win::build(), bar.managed());
        let folder = |name: &str| PathBuf::from(std::env::var_os(name).unwrap()).join("Microsoft\\Windows\\Start Menu\\Programs");
        let all = links(&[(folder("ProgramData"), true), (folder("APPDATA"), true)]);
        println!("{} shortcuts, and File Explorer's: {:?}", all.len(), all.iter().find(|l| l.file.ends_with(EXPLORER_LINK)));
        for name in crate::installer::installed().iter().filter(|n| !n.contains("Microsoft")) {
            if let Some(link) = find(&all, [name, name], &installer::place(name, name).0) {
                println!("{name}: {:?} {:?}", link.file.file_name().unwrap(), link.target);
            }
        }
    }
}
