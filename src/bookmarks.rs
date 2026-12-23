//! The bookmarks every customer gets, and how a freshly installed browser takes them.
//!
//! Chrome, Brave and Firefox each have a documented way to start with bookmarks of someone's
//! choice: files beside the program that are read on its very first start. What comes out of that
//! are ordinary bookmarks. A browser that has been used before never reads them again, and its
//! profile is no place for another program to write in, so it's left alone.

use crate::{book::App, shop::Places, trouble::Trouble};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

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
        let line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let (name, typed) = (line(&self.name), self.address.trim());
        if typed.is_empty() && name.is_empty() {
            return Ok(None);
        }
        let Some(address) = address(typed) else {
            let which = if name.is_empty() { typed } else { &name };
            return Err(Trouble::new(format!("{which} needs an address"), if typed.is_empty() { "The address is empty." } else { "Only addresses of websites work, such as example.com." }, "Correct the address, or remove the bookmark.").fact("Address", typed));
        };
        let name = if name.is_empty() { host(&address).trim_start_matches("www.").to_owned() } else { name };
        let folder = self.folder.split('/').map(line).filter(|f| !f.is_empty()).collect::<Vec<_>>().join("/");
        Ok(Some(Bookmark { name, address, folder }))
    }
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

fn host(address: &str) -> &str {
    address.split_once("://").map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
}

// ───────────────────────────────────────────────────────────── bookmark files

/// What a folder of bookmarks holds, in order.
enum Entry<'a> {
    Folder(&'a str, Vec<Entry<'a>>),
    Link(&'a Bookmark),
}

fn tree(list: &[Bookmark]) -> Vec<Entry<'_>> {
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

fn unescape(text: &str) -> String {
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
    Chrome,
    Brave,
    Firefox,
}

impl Browser {
    pub const ALL: [Browser; 3] = [Browser::Chrome, Browser::Brave, Browser::Firefox];

    pub fn name(self) -> &'static str {
        match self {
            Browser::Chrome => "Chrome",
            Browser::Brave => "Brave",
            Browser::Firefox => "Firefox",
        }
    }

    /// Which browser an app is, if it's one of these.
    pub fn of(app: &App) -> Option<Browser> {
        let all = format!("{} {}", app.name, app.listed_as).to_lowercase();
        let named = |word: &str| all.split(|c: char| !c.is_alphanumeric()).any(|w| w == word);
        let file = app.file.to_lowercase();
        if named("remote") {
            return None;
        }
        match () {
            _ if named("firefox") || file.starts_with("firefox") => Some(Browser::Firefox),
            _ if named("brave") || file.starts_with("bravebrowser") => Some(Browser::Brave),
            _ if named("chrome") || file.starts_with("chromes") || file.starts_with("googlechrome") => Some(Browser::Chrome),
            _ => None,
        }
    }

    fn exe(self) -> &'static str {
        match self {
            Browser::Chrome => "chrome.exe",
            Browser::Brave => "brave.exe",
            Browser::Firefox => "firefox.exe",
        }
    }

    /// Where Windows says it is.
    fn place(self, to: &Places) -> Option<PathBuf> {
        if let Some(pc) = &to.pretend {
            // Pretend installers put nothing there themselves.
            let dir = pc.join("Program Files").join(self.name());
            return fs::create_dir_all(&dir).ok().map(|()| dir.join(self.exe()));
        }
        use winreg::{RegKey, enums::*};
        let key = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{}", self.exe());
        [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, 0)]
            .into_iter()
            .filter_map(|(root, view)| RegKey::predef(root).open_subkey_with_flags(&key, KEY_READ | view).ok()?.get_value::<String, _>("").ok())
            .map(|path| PathBuf::from(path.trim_matches('"')))
            .find(|path| path.exists())
    }

    /// Whether anyone on this PC has opened it.
    pub fn used(self, to: &Places) -> bool {
        let users = to.pretend.as_ref().map_or_else(|| PathBuf::from(std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\Users"), |pc| pc.join("Users"));
        let mut homes: Vec<PathBuf> = fs::read_dir(users).into_iter().flatten().flatten().map(|d| d.path().join("AppData")).collect();
        if to.pretend.is_none() {
            // A company's profiles can be somewhere else.
            homes.extend(std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("AppData")));
        }
        homes.iter().any(|home| match self {
            Browser::Chrome | Browser::Brave => {
                let data = home.join(if self == Browser::Chrome { "Local\\Google\\Chrome\\User Data" } else { "Local\\BraveSoftware\\Brave-Browser\\User Data" });
                ["First Run", "Local State", "Default\\Preferences"].iter().any(|file| data.join(file).exists())
            }
            Browser::Firefox => {
                let data = home.join("Roaming\\Mozilla\\Firefox");
                data.join("profiles.ini").exists() || fs::read_dir(data.join("Profiles")).is_ok_and(|mut all| all.next().is_some())
            }
        })
    }

    /// How the bookmarks get in by hand.
    pub fn by_hand(self) -> String {
        let open = match self {
            Browser::Firefox => "press Ctrl+Shift+O, click Import and Backup, then Import Bookmarks from HTML",
            _ => "press Ctrl+Shift+O, click the three dots at the top right, then Import bookmarks",
        };
        format!("In {}, {open}, and pick bookmarks.html on the PM Installer drive.", self.name())
    }
}

/// What a browser that was just installed gets put beside it.
pub fn put(browser: Browser, list: &[Bookmark], to: &Places) -> Result<(), Trouble> {
    let what = || "They couldn't be added".to_owned();
    let Some(exe) = browser.place(to) else {
        return Err(Trouble::new(what(), format!("Windows doesn't say where {} is, so it may not be installed properly.", browser.name()), browser.by_hand()));
    };
    let dir = exe.parent().unwrap_or(Path::new("."));
    let failed = |path: &Path, e: &io::Error| Trouble::io(what(), e).path("File", path);
    let write = |path: &Path, text: &str| {
        // Written beside it first, so a browser never finds half a file.
        let fresh = path.with_added_extension("new");
        path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&fresh, text)).and_then(|()| fs::rename(&fresh, path)).map_err(|e| failed(path, &e))
    };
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
    match preferences(old.as_deref(), &page) {
        Some(text) => write(&file, &text),
        None => Err(Trouble::new(what(), format!("{} came with settings that can't be read, so they were left as they are.", browser.name()), browser.by_hand()).path("File", &file)),
    }
}

/// The settings Chrome and Brave start with, on top of any that came with the browser. None if those
/// make no sense.
fn preferences(old: Option<&str>, page: &Path) -> Option<String> {
    let mut all: Value = match old.map(|t| t.trim_start_matches('\u{feff}').trim()).filter(|t| !t.is_empty()) {
        Some(text) => serde_json::from_str(text).ok()?,
        None => json!({}),
    };
    let mut set = |part: &str, name: &str, value: Value| {
        let part = all.as_object_mut()?.entry(part).or_insert_with(|| json!({}));
        part.as_object_mut()?.insert(name.to_owned(), value);
        Some(())
    };
    set("distribution", "import_bookmarks_from_file", json!(page.display().to_string()))?;
    set("bookmark_bar", "show_on_all_tabs", json!(true))?;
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
        let read = |old: Option<&str>| preferences(old, page).map(|t| serde_json::from_str::<Value>(&t).unwrap());
        let fresh = read(None).unwrap();
        assert_eq!(fresh, json!({"distribution": {"import_bookmarks_from_file": "C:\\Program Files\\ছবি\\b.html"}, "bookmark_bar": {"show_on_all_tabs": true}}));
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
        assert_eq!((app("Chrome Remote Desktop Host", "", "chromeremotedesktophost.msi"), app("Chromecast setup", "", "x.exe"), app("7-Zip", "", "7z.exe")), (None, None, None));
    }

    #[cfg(feature = "dev")]
    #[test]
    fn puts_them_beside_the_browser() {
        let pc = std::env::temp_dir().join(format!("pm installer bookmarks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&pc);
        let to = Places::pretend(&pc, "Software\\PM Installer Test none");
        for browser in Browser::ALL {
            assert!(!browser.used(&to));
            put(browser, &sample(), &to).unwrap();
            // Another run replaces them.
            put(browser, &sample()[..1], &to).unwrap();
        }
        let read = |file: &str| fs::read_to_string(pc.join("Program Files").join(file)).unwrap();
        for browser in ["Chrome", "Brave"] {
            let settings: Value = serde_json::from_str(&read(&format!("{browser}\\initial_preferences"))).unwrap();
            let page = settings["distribution"]["import_bookmarks_from_file"].as_str().unwrap();
            assert_eq!(read_file(&fs::read(page).unwrap()), sample()[..1]);
        }
        assert!(read("Firefox\\distribution\\distribution.ini").contains("item.1.title=Google"));

        // A manufacturer's own file stays, and so do settings nobody can read.
        fs::write(pc.join("Program Files\\Firefox\\distribution\\distribution.ini"), "[Global]\nid=maker\n").unwrap();
        fs::write(pc.join("Program Files\\Brave\\initial_preferences"), "{").unwrap();
        for browser in [Browser::Firefox, Browser::Brave] {
            let t = put(browser, &sample(), &to).unwrap_err();
            assert!(!t.why.is_empty() && t.fix.contains("bookmarks.html"), "{t:?}");
        }
        assert_eq!(read("Firefox\\distribution\\distribution.ini"), "[Global]\nid=maker\n");

        for (browser, file) in [(Browser::Chrome, "Local\\Google\\Chrome\\User Data\\Local State"), (Browser::Firefox, "Roaming\\Mozilla\\Firefox\\profiles.ini")] {
            let file = pc.join("Users\\Rahim\\AppData").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
            assert!(browser.used(&to));
        }
        assert!(!Browser::Brave.used(&to));
        fs::remove_dir_all(&pc).unwrap();
    }
}
