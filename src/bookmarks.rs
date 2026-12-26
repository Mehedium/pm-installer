//! The bookmarks every customer gets, and how the browsers on a PC take them.
//!
//! Chrome, Brave and Firefox have a documented way to start with bookmarks of someone's choice:
//! files beside the program. Chrome and Brave read them on their very first start, Firefox once for
//! each profile. The others, and a Chrome or Brave that was opened already, get them written into
//! the profile (`profiles`). Either way they're ordinary bookmarks, and a browser in which someone
//! saved their own is left alone.

use crate::{
    book::{App, Folders},
    profiles,
    shop::Places,
    trouble::Trouble,
    win,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use winreg::{HKEY, RegKey, enums::*};

/// All of them on the drive, for browsers that only take them by hand.
pub const FILE: &str = "bookmarks.html";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmark {
    pub name: String,
    pub address: String,
    /// Empty for one that's right on the bar. A slash goes one folder deeper.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
}

impl Bookmark {
    /// Without spaces around it, with a full address, and with a name. An empty row is None.
    pub fn tidy(&self) -> Result<Option<Bookmark>, Trouble> {
        let folder = self.folder.split('/').map(line).filter(|f| !f.is_empty()).collect::<Vec<_>>().join("/");
        Ok(complete(&self.name, &self.address)?.map(|(name, address)| Bookmark { name, address, folder }))
    }
}

fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A website's name and its full address, however they were typed. None if both are empty.
pub fn complete(name: &str, typed: &str) -> Result<Option<(String, String)>, Trouble> {
    let (name, typed) = (line(name), typed.trim());
    if typed.is_empty() && name.is_empty() {
        return Ok(None);
    }
    let Some(address) = address(typed) else {
        let which = if name.is_empty() { typed } else { &name };
        return Err(Trouble::new(format!("{which} needs an address"), if typed.is_empty() { "The address is empty." } else { "Only addresses of websites work, such as example.com." }, "Correct the address, or remove the row.").fact("Address", typed));
    };
    let name = if name.is_empty() { host(&address).trim_start_matches("www.").to_owned() } else { name };
    Ok(Some((name, address)))
}

/// A full web address, however it was typed.
fn address(typed: &str) -> Option<String> {
    let odd = |c: char| c.is_whitespace() || c.is_control() || "\"<>\\".contains(c);
    let lower = typed.to_lowercase();
    let full = match typed.split_once("://") {
        Some(_) if lower.starts_with("https://") || lower.starts_with("http://") => typed.to_owned(),
        // "https" is what browsers try first too.
        None if !lower.starts_with("javascript:") && !lower.starts_with("mailto:") && !lower.starts_with("about:") => format!("https://{typed}"),
        _ => return None,
    };
    (!typed.contains(odd) && !host(&full).is_empty()).then_some(full)
}

pub fn host(address: &str) -> &str {
    address.split_once("://").map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
}

// ───────────────────────────────────────────────────────────── bookmark files

/// What a folder of bookmarks holds, in order.
pub enum Entry<'a> {
    Folder(&'a str, Vec<Entry<'a>>),
    Link(&'a Bookmark),
}

pub fn tree(list: &[Bookmark]) -> Vec<Entry<'_>> {
    let mut top = Vec::new();
    for bookmark in list {
        let mut level = &mut top;
        for part in bookmark.folder.split('/').filter(|f| !f.is_empty()) {
            let at = level.iter().position(|e| matches!(e, Entry::Folder(name, _) if *name == part)).unwrap_or_else(|| {
                level.push(Entry::Folder(part, Vec::new()));
                level.len() - 1
            });
            let Entry::Folder(_, inside) = &mut level[at] else { unreachable!() };
            level = inside;
        }
        level.push(Entry::Link(bookmark));
    }
    top
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Writes that file beside `apps.toml`. Without bookmarks there's none.
pub fn save_file(folders: &Folders, list: &[Bookmark]) -> io::Result<()> {
    let file = folders.root.join(FILE);
    if !list.is_empty() {
        return fs::write(&file, html(list));
    }
    fs::remove_file(&file).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

/// The file every browser can import and export, with everything on the bookmarks bar. Chrome reads
/// it line by line, so each tag has a line of its own.
pub fn html(list: &[Bookmark]) -> String {
    fn write(out: &mut String, level: &[Entry], deep: usize) {
        let gap = "    ".repeat(deep);
        *out += &format!("{gap}<DL><p>\n");
        for entry in level {
            match entry {
                Entry::Link(b) => *out += &format!("{gap}    <DT><A HREF=\"{}\">{}</A>\n", escape(&b.address), escape(&b.name)),
                Entry::Folder(name, inside) => {
                    *out += &format!("{gap}    <DT><H3>{}</H3>\n", escape(name));
                    write(out, inside, deep + 1);
                }
            }
        }
        *out += &format!("{gap}</DL><p>\n");
    }
    let mut out = "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n    <DT><H3 PERSONAL_TOOLBAR_FOLDER=\"true\">Bookmarks bar</H3>\n".to_owned();
    write(&mut out, &tree(list), 1);
    out + "</DL><p>\n"
}

/// Every website in a file that a browser exported. The bookmarks bar itself isn't a folder.
pub fn read_file(data: &[u8]) -> Vec<Bookmark> {
    let text = String::from_utf8_lossy(data);
    let mut all: Vec<Bookmark> = Vec::new();
    // One for each open <DL>. None for those that don't become a folder.
    let mut path: Vec<Option<String>> = Vec::new();
    let mut coming: Option<String> = None;
    let mut rest = text.as_ref();
    while let Some(at) = rest.find('<') {
        let tag = &rest[at + 1..];
        let end = end_of_tag(tag);
        let (inside, after) = (&tag[..end], tag.get(end + 1..).unwrap_or_default());
        let name: String = inside.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '/').collect::<String>().to_lowercase();
        rest = after;
        match name.as_str() {
            "dl" => path.push(coming.take()),
            "/dl" => _ = path.pop(),
            "h3" | "a" => {
                let close = if name == "a" { "</a" } else { "</h3" };
                let long = after.to_ascii_lowercase().find(close).unwrap_or(0);
                // A slash would read as another folder.
                let words = unescape(&after[..long]).split_whitespace().collect::<Vec<_>>().join(" ");
                rest = &after[long..];
                if name == "h3" {
                    let bar = ["personal_toolbar_folder", "unfiled_bookmarks_folder"].iter().any(|a| attribute(inside, a).is_some_and(|v| v.eq_ignore_ascii_case("true")));
                    coming = (!bar && !words.is_empty()).then(|| words.replace('/', "-"));
                    continue;
                }
                let folder = path.iter().flatten().cloned().collect::<Vec<_>>().join("/");
                let link = attribute(inside, "href").map(|l| unescape(&l)).filter(|l| l.contains("://"));
                if let Some(Ok(Some(found))) = link.map(|address| Bookmark { name: words, address, folder }.tidy())
                    && !all.contains(&found)
                {
                    all.push(found);
                }
            }
            _ => {}
        }
    }
    all
}

/// Where a tag ends, not counting a > inside quotes.
fn end_of_tag(tag: &str) -> usize {
    let mut quoted = false;
    for (i, c) in tag.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '>' if !quoted => return i,
            _ => {}
        }
    }
    tag.len()
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let at = tag.to_ascii_lowercase().find(&format!(" {name}=\""))? + name.len() + 3;
    tag[at..].split('"').next().map(str::to_owned)
}

pub fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        let end = rest.find(';').filter(|e| *e <= 8);
        let code = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            number => {
                let number = number.strip_prefix('#')?;
                char::from_u32(number.strip_prefix(['x', 'X']).map_or_else(|| number.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?)
            }
        });
        match (code, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

// ───────────────────────────────────────────────────────────── browsers

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Browser {
    Edge,
    Chrome,
    Brave,
    Opera,
    OperaGx,
    Vivaldi,
    Firefox,
}

impl Browser {
    pub const ALL: [Browser; 7] = [Browser::Edge, Browser::Chrome, Browser::Brave, Browser::Opera, Browser::OperaGx, Browser::Vivaldi, Browser::Firefox];

    /// Its name, its program, what Windows' list of browsers calls it, and where in someone's
    /// AppData folder it keeps their things.
    fn facts(self) -> [&'static str; 4] {
        match self {
            Browser::Edge => ["Edge", "msedge.exe", "microsoft edge", "Local\\Microsoft\\Edge\\User Data"],
            Browser::Chrome => ["Chrome", "chrome.exe", "google chrome", "Local\\Google\\Chrome\\User Data"],
            Browser::Brave => ["Brave", "brave.exe", "brave", "Local\\BraveSoftware\\Brave-Browser\\User Data"],
            Browser::Opera => ["Opera", "opera.exe", "operastable", "Roaming\\Opera Software\\Opera Stable"],
            Browser::OperaGx => ["Opera GX", "opera.exe", "opera gxstable", "Roaming\\Opera Software\\Opera GX Stable"],
            Browser::Vivaldi => ["Vivaldi", "vivaldi.exe", "vivaldi", "Local\\Vivaldi\\User Data"],
            Browser::Firefox => ["Firefox", "firefox.exe", "firefox", "Roaming\\Mozilla\\Firefox"],
        }
    }

    pub fn name(self) -> &'static str {
        self.facts()[0]
    }

    fn exe(self) -> &'static str {
        self.facts()[1]
    }

    /// Which browser an app is, if it's one of these.
    pub fn of(app: &App) -> Option<Browser> {
        let all = format!("{} {}", app.name, app.listed_as).to_lowercase();
        let named = |word: &str| all.split(|c: char| !c.is_alphanumeric()).any(|w| w == word);
        let file = app.file.to_lowercase();
        if named("remote") || named("webview2") {
            return None;
        }
        match () {
            _ if named("firefox") || file.starts_with("firefox") => Some(Browser::Firefox),
            _ if named("brave") || file.starts_with("bravebrowser") => Some(Browser::Brave),
            _ if named("vivaldi") || file.starts_with("vivaldi") => Some(Browser::Vivaldi),
            _ if named("opera") || file.starts_with("opera") => Some(if named("gx") || file.contains("gx") { Browser::OperaGx } else { Browser::Opera }),
            _ if named("edge") || file.starts_with("microsoftedge") => Some(Browser::Edge),
            _ if named("chrome") || file.starts_with("chromes") || file.starts_with("googlechrome") => Some(Browser::Chrome),
            _ => None,
        }
    }

    /// The ones on this PC, and any that `apps` should have brought.
    pub fn here(apps: &[App], to: &Places) -> Vec<Browser> {
        let new = |browser: &Browser| apps.iter().any(|app| Browser::of(app) == Some(*browser));
        if let Some(pc) = &to.pretend {
            // Pretend installers put nothing there themselves.
            for browser in Browser::ALL.iter().filter(|b| new(b)) {
                let _ = fs::create_dir_all(pc.join("Program Files").join(browser.name()));
            }
        }
        Browser::ALL.into_iter().filter(|b| new(b) || b.place(to).is_some()).collect()
    }

    /// Where Windows says it is.
    fn place(self, to: &Places) -> Option<PathBuf> {
        if let Some(pc) = &to.pretend {
            let dir = pc.join("Program Files").join(self.name());
            return dir.is_dir().then(|| dir.join(self.exe()));
        }
        let key = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{}", self.exe());
        let paths = REGISTRY.into_iter().filter_map(|(root, view)| RegKey::predef(root).open_subkey_with_flags(&key, KEY_READ | view).ok()?.get_value::<String, _>("").ok()).map(|path| PathBuf::from(path.trim_matches('"')));
        // Both kinds of Opera have a program of the same name.
        let paths = paths.filter(|_| ![Browser::Opera, Browser::OperaGx].contains(&self));
        paths.chain(listed(to).into_iter().filter(|l| l.is(self)).map(|l| l.program)).find(|path| path.exists())
    }

    /// The profiles that were used in someone's AppData folder.
    fn profiles(self, home: &Path) -> Vec<PathBuf> {
        let data = home.join(self.facts()[3]);
        if self == Browser::Firefox { profiles::firefox(&data) } else { profiles::chromium(&data) }
    }

    /// What's wrong if someone has a window of it open.
    fn open(self, to: &Places) -> Option<Trouble> {
        let name = self.name();
        (to.pretend.is_none() && win::copies(self.exe()).1).then(|| Trouble::new(format!("{name} is open"), "It only takes bookmarks while it's closed.", format!("Close {name}, then click Try again.")))
    }

    /// Ends it if it only runs in the background, as Edge does from the start.
    fn close(self, to: &Places) -> Result<(), Trouble> {
        match self.open(to) {
            Some(open) => Err(open),
            None if to.pretend.is_some() => Ok(()),
            None => win::end_all(self.exe()).map_err(|e| Trouble::io(self.not_added(), &e)),
        }
    }

    fn not_added(self) -> String {
        format!("They couldn't be added to {}", self.name())
    }

    /// How the bookmarks get in by hand.
    pub fn by_hand(self) -> String {
        by_hand(
            self.name(),
            match self {
                Browser::Firefox => "press Ctrl+Shift+O, click Import and Backup, then Import Bookmarks from HTML",
                Browser::Edge => "press Ctrl+Shift+O, click the three dots, then Import favorites, choose the one for an HTML file",
                Browser::Chrome | Browser::Brave => "press Ctrl+Shift+O, click the three dots at the top right, then Import bookmarks",
                _ => IMPORT,
            },
        )
    }
}

const IMPORT: &str = "look for Import bookmarks in its menu or settings, choose the one for an HTML file";

fn by_hand(name: &str, how: &str) -> String {
    format!("In {name}, {how}, and pick bookmarks.html on the PM Installer drive.")
}

/// How the bookmarks get into a browser this program knows nothing about.
pub fn by_hand_in(name: &str) -> String {
    by_hand(name, IMPORT)
}

const REGISTRY: [(HKEY, u32); 3] = [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, 0)];

/// A browser on Windows' own list.
struct Listed {
    key: String,
    name: String,
    program: PathBuf,
}

impl Listed {
    fn is(&self, browser: Browser) -> bool {
        // Some have a number of their own behind a dot or a dash.
        self.key.to_lowercase().split(['.', '-']).next() == Some(browser.facts()[2])
    }
}

fn listed(to: &Places) -> Vec<Listed> {
    let mut all: Vec<Listed> = Vec::new();
    for (root, view) in REGISTRY.into_iter().filter(|_| to.pretend.is_none()) {
        let Ok(list) = RegKey::predef(root).open_subkey_with_flags("SOFTWARE\\Clients\\StartMenuInternet", KEY_READ | view) else { continue };
        for key in list.enum_keys().flatten() {
            let text = |path: &str| list.open_subkey_with_flags(path, KEY_READ | view).and_then(|k| k.get_value::<String, _>("")).unwrap_or_default();
            let (name, command) = (text(&key), text(&format!("{key}\\shell\\open\\command")));
            let program = command.strip_prefix('"').map_or(command.as_str(), |rest| rest.split('"').next().unwrap_or_default());
            all.push(Listed { name: if name.is_empty() { key.clone() } else { name }, program: PathBuf::from(program), key });
        }
    }
    all
}

/// The names of the browsers here that only take bookmarks by hand.
pub fn others(to: &Places) -> Vec<String> {
    let mut all: Vec<String> = listed(to).into_iter().filter(|l| !Browser::ALL.iter().any(|b| l.is(*b))).map(|l| l.name).collect();
    all.sort();
    all.dedup();
    all
}

/// Someone's own AppData folder, for the account this runs as.
fn own_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("AppData"))
}

/// Everyone's AppData folder.
fn homes(to: &Places) -> Vec<PathBuf> {
    let users = to.pretend.as_ref().map_or_else(|| PathBuf::from(std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\Users"), |pc| pc.join("Users"));
    // These aren't anyone's.
    let person = |dir: &fs::DirEntry| !["Default", "Default User", "All Users", "Public"].iter().any(|name| dir.file_name().eq_ignore_ascii_case(name));
    let mut all: Vec<PathBuf> = fs::read_dir(users).into_iter().flatten().flatten().filter(person).map(|dir| dir.path().join("AppData")).filter(|home| home.is_dir()).collect();
    // A company's profiles can be somewhere else.
    all.extend(own_home().filter(|own| to.pretend.is_none() && !all.iter().any(|home| home.as_os_str().eq_ignore_ascii_case(own))));
    all
}

/// Gives a browser the bookmarks. False if someone saved their own in it, which leaves it as it is.
pub fn put(browser: Browser, list: &[Bookmark], to: &Places, work: &Path) -> Result<bool, Trouble> {
    let homes = homes(to);
    let (mut free, mut done, mut taken) = (Vec::new(), false, false);
    // The browser may have added a slash at the end.
    let same = |a: &str, b: &str| a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'));
    for home in &homes {
        for profile in browser.profiles(home) {
            let saved = if browser == Browser::Firefox { profiles::firefox_saved(&profile, work) } else { profiles::chromium_saved(&profile) };
            match saved {
                Ok(saved) if saved.is_empty() => free.push((home, profile)),
                // From an earlier run, or the try before this one.
                Ok(saved) if saved.iter().all(|address| list.iter().any(|b| same(&b.address, address))) => done = true,
                Ok(_) => taken = true,
                Err(e) => {
                    let unread = || Trouble::new(browser.not_added(), "Its bookmarks can't be read, so there's no telling whether someone saved their own. Nothing was changed.", browser.by_hand()).fact("Error", &e).path("Profile", &profile);
                    return Err(browser.open(to).unwrap_or_else(unread));
                }
            }
        }
    }
    let new = free.is_empty() && !done && !taken;
    let failed = |e: io::Error, place: &Path| Trouble::io(browser.not_added(), &e).path("Profile", place);
    if browser == Browser::Firefox {
        // The one file is for everyone who uses this Firefox.
        if taken {
            return Ok(false);
        }
        if let Some(open) = browser.open(to).filter(|_| !free.is_empty()) {
            return Err(open);
        }
        for (home, profile) in &free {
            profiles::firefox_forget(home, profile).map_err(|e| failed(e, profile))?;
        }
        if new || !free.is_empty() {
            beside(browser, list, to)?;
        }
        return Ok(true);
    }
    if new && [Browser::Chrome, Browser::Brave].contains(&browser) {
        beside(browser, list, to)?;
        return Ok(true);
    }
    if new {
        // Edge is there for everyone. The others may be this account's alone.
        let theirs = |home: &&PathBuf| browser == Browser::Edge || to.pretend.is_some() || own_home().is_some_and(|own| own.as_os_str().eq_ignore_ascii_case(home.as_path()));
        free.extend(homes.iter().filter(theirs).map(|home| (home, home.join(browser.facts()[3]).join("Default"))));
    }
    if !free.is_empty() {
        browser.close(to)?;
    }
    for (_, profile) in &free {
        profiles::chromium_add(browser, profile, list).map_err(|e| failed(e, profile))?;
    }
    Ok(done || !free.is_empty())
}

/// Puts files beside a browser's program, for its next start or its very first one.
fn beside(browser: Browser, list: &[Bookmark], to: &Places) -> Result<(), Trouble> {
    let what = || browser.not_added();
    let Some(exe) = browser.place(to) else {
        return Err(Trouble::new(what(), format!("Windows doesn't say where {} is, so it may not be installed properly.", browser.name()), browser.by_hand()));
    };
    let dir = exe.parent().unwrap_or(Path::new("."));
    let failed = |path: &Path, e: &io::Error| Trouble::io(what(), e).path("File", path);
    let write = |path: &Path, text: &str| profiles::replace(path, text.as_bytes()).map_err(|e| failed(path, &e));
    if browser == Browser::Firefox {
        let file = dir.join("distribution\\distribution.ini");
        if let Ok(old) = fs::read_to_string(&file)
            && !old.lines().any(|l| l.trim() == MARK)
        {
            return Err(Trouble::new("This Firefox comes with someone else's settings", "Its maker or a company set it up with a file of their own, and there's only room for one.", browser.by_hand()).path("File", &file));
        }
        return write(&file, &ini(list));
    }
    let page = dir.join("PM Installer bookmarks.html");
    write(&page, &html(list))?;
    let file = dir.join("initial_preferences");
    // Under its old name it still counts, but only while there's no new one.
    let old = [file.clone(), dir.join("master_preferences")].into_iter().find(|f| f.exists());
    let old = old.map(|f| fs::read_to_string(&f).map_err(|e| failed(&f, &e))).transpose()?;
    match preferences(browser, old.as_deref(), &page) {
        Some(text) => write(&file, &text),
        None => Err(Trouble::new(what(), format!("{} came with settings that can't be read, so they were left as they are.", browser.name()), browser.by_hand()).path("File", &file)),
    }
}

/// The settings Chrome and Brave start with, on top of any that came with the browser. None if those
/// make no sense.
fn preferences(browser: Browser, old: Option<&str>, page: &Path) -> Option<String> {
    let mut all: Value = match old.map(|t| t.trim_start_matches('\u{feff}').trim()).filter(|t| !t.is_empty()) {
        Some(text) => serde_json::from_str(text).ok()?,
        None => json!({}),
    };
    let part = all.as_object_mut()?.entry("distribution").or_insert_with(|| json!({}));
    part.as_object_mut()?.insert("import_bookmarks_from_file".to_owned(), json!(page.display().to_string()));
    profiles::bar_on(browser, &mut all)?;
    serde_json::to_string_pretty(&all).ok()
}

/// Tells our own file from a manufacturer's.
const MARK: &str = "id=pm-installer";

/// The file Firefox takes its first bookmarks from.
fn ini(list: &[Bookmark]) -> String {
    fn write(sections: &mut Vec<String>, name: &str, level: &[Entry]) {
        let at = sections.len();
        sections.push(format!("[{name}]\n"));
        for (i, entry) in level.iter().enumerate() {
            let n = i + 1;
            let lines = match entry {
                Entry::Link(b) => format!("item.{n}.type=bookmark\nitem.{n}.title={}\nitem.{n}.link={}\n", b.name, b.address),
                Entry::Folder(title, inside) => {
                    // The place in the file is a number nobody else has.
                    let id = sections.len();
                    write(sections, &format!("BookmarksFolder-{id}"), inside);
                    format!("item.{n}.type=folder\nitem.{n}.title={title}\nitem.{n}.folderId={id}\n")
                }
            };
            sections[at] += &lines;
        }
    }
    let mut sections = vec![format!("[Global]\n{MARK}\n"), "[Preferences]\nbrowser.toolbars.bookmarks.visibility=\"always\"\n".to_owned()];
    write(&mut sections, "BookmarksToolbar", &tree(list));
    sections.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str, address: &str, folder: &str) -> Bookmark {
        Bookmark { name: name.into(), address: address.into(), folder: folder.into() }
    }

    fn sample() -> Vec<Bookmark> {
        vec![
            of("Google", "https://www.google.com/", ""),
            of("ব্যাংক & \"more\" <b>", "https://bank.example/?a=1&b=2", "Money/Banks"),
            of("Tax", "https://tax.example/", "Money"),
            of("Mail", "http://mail.example", ""),
        ]
    }

    #[test]
    fn completes_what_was_typed() {
        let tidy = |name: &str, address: &str, folder: &str| of(name, address, folder).tidy();
        assert_eq!(tidy(" My  bank ", " bank.example/login ", " Money // Banks/ ").unwrap(), Some(of("My bank", "https://bank.example/login", "Money/Banks")));
        assert_eq!(tidy("", "HTTP://www.e.com?x=1", "").unwrap(), Some(of("e.com", "HTTP://www.e.com?x=1", "")));
        assert_eq!(tidy(" ", "", "Money").unwrap(), None);
        for bad in ["", "two words", "javascript:alert(1)", "ftp://e.com", "https://", "file:///C:/x", "e.com/\"x"] {
            let t = tidy("Bad", bad, "").unwrap_err();
            assert!(t.what == "Bad needs an address" && !t.why.is_empty() && !t.fix.is_empty(), "{bad}");
        }
    }

    #[test]
    fn a_file_comes_back_the_same() {
        let text = html(&sample());
        println!("{text}");
        // Folders stay together, at the place of their first bookmark.
        let all = sample();
        assert_eq!(read_file(text.as_bytes()), [all[0].clone(), all[1].clone(), all[2].clone(), all[3].clone()]);
        assert!(text.lines().all(|l| l.matches("<DT>").count() <= 1) && text.contains("PERSONAL_TOOLBAR_FOLDER=\"true\""));
        assert_eq!(text.matches("<DL>").count(), text.matches("</DL>").count());
    }

    #[test]
    fn reads_what_browsers_export() {
        let chrome = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1" LAST_MODIFIED="2" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3>
    <DL><p>
        <DT><A HREF="https://a.example/?q=1&amp;r=2" ADD_DATE="1" ICON="data:image/png;base64,AA>A=">A &amp; B&#39;s</A>
        <DT><H3 ADD_DATE="1">Work/Home</H3>
        <DL><p>
            <DT><A HREF="https://b.example/">B</A>
            <DT><A HREF="javascript:void(0)">Script</A>
        </DL><p>
        <DT><A HREF="https://a.example/?q=1&amp;r=2">A &amp; B's</A>
    </DL><p>
    <DT><A HREF="https://c.example/"></A>
    <DT><H3>Other</H3>
    <DL><p><DT><A HREF="chrome://settings/">Settings</A>
    <DT><A HREF="https://d.example/">D</A></DL><p>
</DL><p>"#;
        assert_eq!(
            read_file(chrome.as_bytes()),
            [of("A & B's", "https://a.example/?q=1&r=2", ""), of("B", "https://b.example/", "Work-Home"), of("c.example", "https://c.example/", ""), of("D", "https://d.example/", "Other")]
        );
        // Firefox puts its menu at the top and the toolbar in a folder of its own.
        let firefox = "<H1>Bookmarks Menu</H1>\n<DL><p>\n<DT><A HREF=\"https://m.example/\">M</A>\n<HR><DT><H3 PERSONAL_TOOLBAR_FOLDER=\"true\">Bookmarks Toolbar</H3>\n<DD>About it\n<DL><p>\n<DT><A HREF=\"place:sort=8\">Most visited</A>\n<DT><A HREF=\"https://t.example/\">T</A>\n</DL><p>\n</DL>";
        assert_eq!(read_file(firefox.as_bytes()), [of("M", "https://m.example/", ""), of("T", "https://t.example/", "")]);
        for odd in ["", "nothing here", "<", "<a href=\"https://e.com", "<h3", "</dl></dl><a", "&#xffffffff;", "<A HREF=\"https://e.com/\">&</A"] {
            let _ = read_file(odd.as_bytes());
        }
    }

    #[test]
    fn keeps_what_came_with_the_browser() {
        let page = Path::new("C:\\Program Files\\ছবি\\b.html");
        let read = |old: Option<&str>| preferences(Browser::Chrome, old, page).map(|t| serde_json::from_str::<Value>(&t).unwrap());
        let fresh = read(None).unwrap();
        assert_eq!(fresh, json!({"distribution": {"import_bookmarks_from_file": "C:\\Program Files\\ছবি\\b.html"}, "bookmark_bar": {"show_on_all_tabs": true, "visibility_state": 0}}));
        let merged = read(Some("\u{feff}{\"distribution\": {\"msi\": true}, \"variations_seed\": \"x\"}")).unwrap();
        assert_eq!((&merged["distribution"]["msi"], &merged["variations_seed"], &merged["bookmark_bar"]["show_on_all_tabs"]), (&json!(true), &json!("x"), &json!(true)));
        assert_eq!((read(Some("[1]")), read(Some("{\"distribution\": 1}")), read(Some("{broken"))), (None, None, None));
    }

    #[test]
    fn writes_firefox_its_folders() {
        let text = ini(&sample());
        println!("{text}");
        let expected = "[Global]\nid=pm-installer\n\n[Preferences]\nbrowser.toolbars.bookmarks.visibility=\"always\"\n\n[BookmarksToolbar]\nitem.1.type=bookmark\nitem.1.title=Google\nitem.1.link=https://www.google.com/\nitem.2.type=folder\nitem.2.title=Money\nitem.2.folderId=3\nitem.3.type=bookmark\nitem.3.title=Mail\nitem.3.link=http://mail.example\n\n[BookmarksFolder-3]\nitem.1.type=folder\nitem.1.title=Banks\nitem.1.folderId=4\nitem.2.type=bookmark\nitem.2.title=Tax\nitem.2.link=https://tax.example/\n\n[BookmarksFolder-4]\nitem.1.type=bookmark\nitem.1.title=ব্যাংক & \"more\" <b>\nitem.1.link=https://bank.example/?a=1&b=2\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn knows_a_browser_by_its_name() {
        let app = |name: &str, listed: &str, file: &str| Browser::of(&App { name: name.into(), listed_as: listed.into(), file: file.into(), ..App::default() });
        assert_eq!(app("Google Chrome", "", "x.exe"), Some(Browser::Chrome));
        assert_eq!(app("Browser", "", "ChromeStandaloneSetup64.exe"), Some(Browser::Chrome));
        assert_eq!(app("Firefox", "Mozilla Firefox (x64 en-US)", "x.exe"), Some(Browser::Firefox));
        assert_eq!(app("Web", "Brave", "x.exe"), Some(Browser::Brave));
        assert_eq!((app("Microsoft Edge", "", "x.msi"), app("Vivaldi", "", "x.exe")), (Some(Browser::Edge), Some(Browser::Vivaldi)));
        assert_eq!((app("Opera", "Opera Stable 115.0", "x.exe"), app("Gaming", "", "Opera_GX_115_Setup_x64.exe")), (Some(Browser::Opera), Some(Browser::OperaGx)));
        assert_eq!(app("Microsoft Edge WebView2 Runtime", "", "x.exe"), None);
        let listed = |key: &str| Browser::ALL.into_iter().find(|b| Listed { key: key.into(), name: String::new(), program: PathBuf::new() }.is(*b));
        assert_eq!(["Microsoft Edge", "Google Chrome", "Brave", "OperaStable", "Opera GXStable", "Vivaldi.ABC", "Firefox-308046B0AF4A39CB"].map(listed), Browser::ALL.map(Some));
        assert_eq!(["Google Chrome Beta", "IEXPLORE.EXE", "Waterfox-1", ""].map(listed), [None; 4]);
        assert_eq!((app("Chrome Remote Desktop Host", "", "chromeremotedesktophost.msi"), app("Chromecast setup", "", "x.exe"), app("7-Zip", "", "7z.exe")), (None, None, None));
    }

    #[cfg(feature = "dev")]
    #[test]
    fn puts_them_in_every_browser_without_any() {
        let pc = std::env::temp_dir().join(format!("pm installer bookmarks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&pc);
        let (to, work) = (Places::pretend(&pc, "Software\\PM Installer Test none"), pc.join("work"));
        let home = pc.join("Users\\Rahim\\AppData");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(pc.join("Users\\Default\\AppData")).unwrap();
        // Edge is on every PC, the rest comes with the apps.
        assert!(Browser::here(&[], &to).is_empty());
        fs::create_dir_all(pc.join("Program Files\\Edge")).unwrap();
        let app = |name: &str| App { name: name.into(), ..App::default() };
        assert_eq!(Browser::here(&[app("Chrome"), app("7-Zip")], &to), [Browser::Edge, Browser::Chrome]);
        assert_eq!(Browser::here(&["Brave", "Opera", "Opera GX", "Vivaldi", "Firefox"].map(app), &to), Browser::ALL);

        // Nobody has opened any of them. Another run finds its own bookmarks and adds nothing.
        for browser in [Browser::ALL, Browser::ALL].concat() {
            assert!(put(browser, &sample(), &to, &work).unwrap(), "{browser:?}");
        }
        let read = |file: &str| fs::read_to_string(pc.join("Program Files").join(file)).unwrap();
        for browser in ["Chrome", "Brave"] {
            let settings: Value = serde_json::from_str(&read(&format!("{browser}\\initial_preferences"))).unwrap();
            let page = settings["distribution"]["import_bookmarks_from_file"].as_str().unwrap();
            assert_eq!(read_file(&fs::read(page).unwrap()), sample());
        }
        assert!(read("Firefox\\distribution\\distribution.ini").contains("item.1.title=Google"));
        for browser in [Browser::Edge, Browser::Opera, Browser::OperaGx, Browser::Vivaldi] {
            assert_eq!(profiles::chromium_saved(&home.join(browser.facts()[3]).join("Default")).unwrap().len(), sample().len(), "{browser:?}");
        }
        assert_eq!(fs::read_dir(pc.join("Users\\Default\\AppData")).unwrap().count(), 0, "that's nobody's");

        // A manufacturer's own file stays, and so do settings nobody can read.
        fs::write(pc.join("Program Files\\Firefox\\distribution\\distribution.ini"), "[Global]\nid=maker\n").unwrap();
        fs::write(pc.join("Program Files\\Brave\\initial_preferences"), "{").unwrap();
        for browser in [Browser::Firefox, Browser::Brave] {
            let t = put(browser, &sample(), &to, &work).unwrap_err();
            assert!(!t.why.is_empty() && t.fix.contains("bookmarks.html"), "{t:?}");
        }
        assert_eq!(read("Firefox\\distribution\\distribution.ini"), "[Global]\nid=maker\n");
        fs::remove_file(pc.join("Program Files\\Firefox\\distribution\\distribution.ini")).unwrap();

        // Opened, with nothing saved yet.
        let chrome = home.join(Browser::Chrome.facts()[3]).join("Default");
        fs::create_dir_all(&chrome).unwrap();
        fs::write(chrome.join("Preferences"), "{}").unwrap();
        let firefox = home.join(Browser::Firefox.facts()[3]);
        profiles::tests::make_firefox(&firefox.join("Profiles\\a.default"), &["https://support.mozilla.org/"]);
        fs::write(firefox.join("profiles.ini"), "[Profile0]\nIsRelative=1\nPath=Profiles/a.default\n").unwrap();
        for browser in [Browser::Chrome, Browser::Firefox] {
            assert!(put(browser, &sample(), &to, &work).unwrap(), "{browser:?}");
        }
        assert_eq!(profiles::chromium_saved(&chrome).unwrap().len(), sample().len());
        assert!(read("Firefox\\distribution\\distribution.ini").contains("item.1.title=Google"));

        // Someone saved one of their own.
        profiles::chromium_add(Browser::Chrome, &chrome, &[of("Mine", "https://mine.example/", "")]).unwrap();
        fs::remove_dir_all(firefox.join("Profiles")).unwrap();
        profiles::tests::make_firefox(&firefox.join("Profiles\\a.default"), &["https://mine.example/"]);
        let before = fs::read(chrome.join("Bookmarks")).unwrap();
        for browser in [Browser::Chrome, Browser::Firefox] {
            assert!(!put(browser, &sample(), &to, &work).unwrap(), "{browser:?}");
        }
        assert_eq!(fs::read(chrome.join("Bookmarks")).unwrap(), before);
        fs::write(chrome.join("Bookmarks"), "{").unwrap();
        let t = put(Browser::Chrome, &sample(), &to, &work).unwrap_err();
        assert!(t.what == "They couldn't be added to Chrome" && t.why.contains("Nothing was changed"), "{t:?}");
        fs::remove_dir_all(&pc).unwrap();
    }
}
