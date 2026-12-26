//! `apps.toml`: the list of apps and commands, and the folders beside the exe.

use crate::{bookmarks::Bookmark, drivers::Saved, files, installer::Kind, shop::Shop, sites::Website, trouble::Trouble, walls::Wallpaper};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub settings: Settings,
    pub shop: Shop,
    #[serde(rename = "app")]
    pub apps: Vec<App>,
    #[serde(rename = "command")]
    pub commands: Vec<Command>,
    #[serde(rename = "bookmark", skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<Bookmark>,
    /// They get a shortcut on the desktop.
    #[serde(rename = "website", skip_serializing_if = "Vec::is_empty")]
    pub websites: Vec<Website>,
    #[serde(rename = "wallpaper", skip_serializing_if = "Vec::is_empty")]
    pub wallpapers: Vec<Wallpaper>,
    /// From before the Windows of each model was wiped, and some that were added by hand.
    #[serde(rename = "driver", skip_serializing_if = "Vec::is_empty")]
    pub drivers: Vec<Saved>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The PM Installer folder on the main PC, for copying damaged files back.
    pub main_folder: String,
    /// Look for a new version only when asked.
    pub no_auto_update: bool,
    /// How fast this drive was last time, in megabytes a second. 0 until it's known.
    #[serde(skip_serializing_if = "is_zero")]
    pub drive_speed: u32,
    /// Windows Defender scans the installer folders during installs too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub scan: bool,
    /// The bookmarks are filled in, but no browser gets them for now.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_bookmarks: bool,
    /// Opens the shop's own pages. A light lock against curious hands, not against someone who
    /// can open this file. Empty for none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub password: String,
    /// The time zone and the clock stay as they are.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_time_zone: bool,
    /// So do the icons on the desktop.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_desktop_icons: bool,
    /// The ready-made commands were put on the list. Those that were deleted since stay away.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ready_made: bool,
    /// Every PC gets one of the wallpapers.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wallpapers: bool,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct App {
    /// Its folder inside `apps`.
    pub id: String,
    pub name: String,
    /// The installer, inside that folder.
    pub file: String,
    /// What to run in it, when `file` is a zip.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub inside: String,
    /// It runs as it is. A folder and shortcuts are all it needs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub portable: bool,
    pub kind: Kind,
    #[serde(default)]
    pub args: String,
    /// False when the installer opens its own window.
    #[serde(default)]
    pub silent: bool,
    #[serde(default)]
    pub from_drive: bool,
    #[serde(default)]
    pub presets: Vec<String>,
    /// It gets a place on the taskbar once it's installed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pin: bool,
    /// The number its installer or the app itself asks for, to copy during an install.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
    /// It's copied one block at a time, for installers with a field for each.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub license_blocks: bool,
    /// The name Windows lists it under once installed.
    #[serde(default)]
    pub listed_as: String,
    /// How many seconds it usually takes to install. 0 until it has been timed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub usual: u32,
    /// Where a newer installer can be downloaded, if anywhere.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// The version that was last downloaded from there, and what the server called it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mark: String,
    #[serde(default)]
    pub files: Vec<files::Record>,
}

impl App {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    pub fn zipped(&self) -> bool {
        !self.inside.is_empty()
    }

    /// Whether it goes ahead without anyone answering a window.
    pub fn quiet(&self) -> bool {
        self.silent || self.portable
    }

    /// Whether it can install while others do.
    pub fn shares(&self) -> bool {
        self.portable || self.silent && self.kind.runs_beside_others()
    }

    pub fn type_text(&self) -> String {
        match (self.portable, self.zipped()) {
            (true, _) => "Portable app".into(),
            (_, true) => format!("{} in a zip", self.kind.label()),
            _ => self.kind.label().into(),
        }
    }

    /// Takes in what an update made of `was`. What was edited while it was going on stays, as long
    /// as it still fits the installer.
    pub fn take_over(&mut self, was: &App, new: &App) {
        let fits = new.kind == was.kind && new.zipped() == was.zipped() && self.inside == was.inside;
        let edited = (&self.args, self.silent, self.portable, self.from_drive) != (&was.args, was.silent, was.portable, was.from_drive);
        if !(fits && edited) {
            (self.args, self.silent, self.portable, self.from_drive) = (new.args.clone(), new.silent, new.portable, new.from_drive);
        }
        // Another link that was typed meanwhile hasn't been looked at yet.
        if self.link == was.link || self.link.trim() == new.link {
            (self.link, self.mark) = (new.link.clone(), new.mark.clone());
        } else {
            self.mark.clear();
        }
        (self.kind, self.inside, self.file) = (new.kind, new.inside.clone(), new.file.clone());
        (self.files, self.version) = (new.files.clone(), new.version.clone());
    }

    /// Where its icon is kept, if not in its installer.
    pub fn ico(&self, folders: &Folders) -> PathBuf {
        folders.app(&self.id).join("icon.ico")
    }
}

/// What a command is run by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runs {
    #[default]
    PowerShell,
    /// Starts much faster, but knows less.
    Cmd,
    /// PM Installer puts the clock right itself, and there's no script.
    Clock,
}

impl Runs {
    fn usual(&self) -> bool {
        *self == Runs::PowerShell
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Runs::usual")]
    pub runs: Runs,
    pub script: String,
    #[serde(default)]
    pub presets: Vec<String>,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub usual: u32,
}

impl Command {
    pub fn intact(&self) -> bool {
        files::hash_text(&self.script) == self.sha256
    }
}

/// Where everything lives.
#[derive(Clone, Debug)]
pub struct Folders {
    pub root: PathBuf,
    /// Copies on this PC, deleted after each install.
    pub work: PathBuf,
}

impl Folders {
    pub fn find() -> Folders {
        #[cfg(feature = "dev")]
        if let (Some(root), Some(work)) = (std::env::var_os("PM_INSTALLER_ROOT"), std::env::var_os("PM_INSTALLER_WORK")) {
            return Folders { root: root.into(), work: work.into() };
        }
        let exe = std::env::current_exe().unwrap_or_default();
        let data = std::env::var_os("ProgramData").map_or_else(|| PathBuf::from("C:\\ProgramData"), PathBuf::from);
        Folders { root: exe.parent().unwrap_or(Path::new(".")).to_owned(), work: data.join("PM Installer\\work") }
    }

    pub fn apps(&self) -> PathBuf {
        self.root.join("apps")
    }

    pub fn app(&self, id: &str) -> PathBuf {
        self.apps().join(id)
    }

    /// Holds the icon of a website.
    pub fn website(&self, id: &str) -> PathBuf {
        self.root.join("websites").join(id)
    }

    /// Holds a pair of wallpapers.
    pub fn wallpaper(&self, id: &str) -> PathBuf {
        self.root.join("wallpapers").join(id)
    }

    /// Holds a zip with drivers.
    pub fn driver(&self, id: &str) -> PathBuf {
        self.root.join("drivers").join(id)
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// For logs that can't be written to the drive.
    pub fn logs_here(&self) -> PathBuf {
        self.work.with_file_name("logs")
    }
}

/// A folder name made from an app's name, unlike any in `taken`.
pub fn new_id<'a>(name: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let mut id: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    while id.contains("--") {
        id = id.replace("--", "-");
    }
    let id: String = id.trim_matches('-').chars().take(40).collect();
    let id = if id.is_empty() { "app".to_owned() } else { id.trim_matches('-').to_owned() };
    // A suffix also keeps clear of names Windows reserves, such as "con".
    let reserved = ["con", "prn", "aux", "nul"].contains(&id.as_str()) || (id.len() == 4 && (id.starts_with("com") || id.starts_with("lpt")));
    (1 + reserved as u32..).map(|n| if n == 1 { id.clone() } else { format!("{id}-{n}") }).find(|id| taken.clone().all(|t| t != id)).unwrap()
}

impl Book {
    /// Reads the text of `apps.toml`. Anything in it that points outside its folder is refused.
    pub fn parse(text: &str) -> Result<Book, String> {
        let book: Book = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        for app in &book.apps {
            let inside = files::stays_inside(&app.id) && files::stays_inside(&app.file) && (!app.zipped() || files::stays_inside(&app.inside)) && app.files.iter().all(|f| files::stays_inside(&f.path));
            if !inside || app.id.contains(['\\', '/']) {
                return Err(format!("{} points outside its folder", app.name));
            }
        }
        // These have no folders inside theirs.
        let plain = |name: &str| files::stays_inside(name) && !name.contains(['\\', '/']);
        let odd = book.websites.iter().find(|w| !plain(&w.id)).map(|w| &w.name);
        let empty = |name: &str| name.is_empty();
        let odd = odd.or(book.wallpapers.iter().find(|w| !plain(&w.id) || ![&w.desktop, &w.lock].into_iter().all(|n| empty(n) || plain(n)) || !w.files.iter().all(|f| plain(&f.path))).map(|w| &w.name));
        let odd = odd.or(book.drivers.iter().find(|d| !plain(&d.id) || !d.files.iter().all(|f| plain(&f.path))).map(|d| &d.name));
        if let Some(name) = odd {
            return Err(format!("{name} points outside its folder"));
        }
        Ok(book)
    }

    /// The saved list, plus a message if something was wrong with it.
    pub fn load(folders: &Folders) -> (Book, Option<Trouble>) {
        let path = folders.root.join("apps.toml");
        let backup = folders.logs().join("apps.toml.bak");
        let read = |p: &Path| fs::read_to_string(p).map_err(|e| e.to_string()).and_then(|t| Book::parse(&t));
        match (read(&path), path.exists()) {
            (Ok(book), _) => (book, None),
            (Err(_), false) if !backup.exists() => (Book::default(), None),
            (Err(why), existed) => {
                let kept = folders.logs().join("apps.damaged.toml");
                if existed {
                    let _ = fs::rename(&path, &kept);
                }
                let what = if existed { "The app list was damaged" } else { "The app list was missing" };
                let cause = if existed { "It may have been cut short when the drive was pulled out, or edited by hand with a mistake in it." } else { "Someone or something deleted apps.toml from the drive." };
                let mut trouble = Trouble::new(what, cause, "").path("File", &path).fact("Problem", why);
                if existed {
                    trouble = trouble.path("Damaged copy kept in", &kept);
                }
                match read(&backup) {
                    Ok(book) => {
                        let _ = book.save(folders);
                        trouble.fix = "The last backup is back in place. Changes made after it have to be made again.".into();
                        (book, Some(trouble))
                    }
                    Err(backup) => {
                        trouble.fix = "There was no good backup either, so the list starts empty. The installers are still in the apps folder and can be added again.".into();
                        (Book::default(), Some(trouble.fact("Backup", backup)))
                    }
                }
            }
        }
    }

    pub fn save(&self, folders: &Folders) -> io::Result<()> {
        Book::write(&toml::to_string_pretty(self).map_err(io::Error::other)?, folders)
    }

    /// Writes a new file and swaps it in, so a drive pulled mid-save can't lose the list.
    pub fn write(text: &str, folders: &Folders) -> io::Result<()> {
        fs::create_dir_all(folders.logs())?;
        let path = folders.root.join("apps.toml");
        for target in [path, folders.logs().join("apps.toml.bak")] {
            let fresh = target.with_extension("new");
            let mut file = fs::File::create(&fresh)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&fresh, &target)?;
        }
        Ok(())
    }

    pub fn presets(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for p in self.apps.iter().flat_map(|a| &a.presets).chain(self.commands.iter().flat_map(|c| &c.presets)) {
            if !all.contains(p) {
                all.push(p.clone());
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Book {
        let script = "Write-Output 'hi'\nexit 3\n".to_owned();
        Book {
            settings: Settings { main_folder: "D:\\PM Installer".into(), no_auto_update: true, drive_speed: 31, scan: true, ready_made: true, no_bookmarks: true, password: "a \"b\"".into(), no_time_zone: true, no_desktop_icons: true, wallpapers: true },
            shop: Shop { name: "The \"shop\"".into(), phone: "01700-000000".into(), ..Shop::default() },
            apps: vec![App {
                id: "7-zip".into(),
                name: "7-Zip".into(),
                file: "7z.exe".into(),
                kind: Kind::Nsis,
                args: "/S".into(),
                silent: true,
                from_drive: false,
                presets: vec!["Home".into()],
                listed_as: "7-Zip 24.08 (x64)".into(),
                pin: true,
                license: "AB12-\"C\"-34".into(),
                license_blocks: true,
                usual: 7,
                files: vec![files::Record { path: "7z.exe".into(), size: 5, sha256: "00".into() }],
                ..App::default()
            }],
            commands: vec![Command { id: "x".into(), name: "X".into(), sha256: files::hash_text(&script), script, runs: Runs::Cmd, ..Command::default() }],
            bookmarks: vec![Bookmark { name: "Banks & \"more\"".into(), address: "https://example.com/?a=1&b=2".into(), folder: "Money/Banks".into() }],
            websites: vec![Website { id: "shop".into(), name: "The \"shop\"".into(), address: "https://example.com/?a=1".into() }],
            wallpapers: vec![Wallpaper { id: "hills".into(), name: "Hills".into(), desktop: "desktop.jpg".into(), lock: String::new(), files: vec![files::Record { path: "desktop.jpg".into(), size: 7, sha256: "02".into() }] }],
            drivers: vec![Saved { id: "latitude".into(), name: "Dell Latitude 5420".into(), model: "dell inc.|latitude 5420".into(), date: "2026-12-12".into(), count: 63, files: vec![files::Record { path: "drivers-03.zip".into(), size: 9, sha256: "03".into() }] }],
        }
    }

    fn scratch(name: &str) -> Folders {
        let root = std::env::temp_dir().join(format!("pm installer test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Folders { work: root.join("work"), root }
    }

    #[test]
    fn survives_a_round_trip_and_a_damaged_file() {
        let f = scratch("book");
        let book = sample();
        book.save(&f).unwrap();
        assert_eq!(Book::load(&f), (book.clone(), None));
        assert!(Book::load(&f).0.commands[0].intact());

        fs::write(f.root.join("apps.toml"), "[[app]]\nid = \"7-zi").unwrap();
        let (back, message) = Book::load(&f);
        assert_eq!(back, book);
        assert!(message.unwrap().fix.contains("backup is back"));
        fs::remove_dir_all(&f.root).unwrap();
    }

    #[test]
    fn refuses_paths_outside_the_folder() {
        let mut book = sample();
        let refused = |book: &Book| Book::parse(&toml::to_string(book).unwrap()).is_err();
        (book.apps[0].inside, book.apps[0].portable) = ("App\\app.exe".into(), true);
        assert!(!refused(&book));
        book.apps[0].inside = "..\\app.exe".into();
        assert!(refused(&book));
        book.apps[0].inside.clear();
        book.apps[0].file = "..\\..\\evil.exe".into();
        assert!(refused(&book));
        let changed = |change: &dyn Fn(&mut Book)| {
            let mut book = sample();
            change(&mut book);
            refused(&book)
        };
        assert!(!changed(&|_| {}) && changed(&|b| b.websites[0].id = "..".into()) && changed(&|b| b.wallpapers[0].id = "a\\b".into()));
        assert!(changed(&|b| b.drivers[0].id = "..".into()) && changed(&|b| b.drivers[0].files[0].path = "..\\x.zip".into()));
        assert!(changed(&|b| b.wallpapers[0].desktop = "..\\a.jpg".into()) && changed(&|b| b.wallpapers[0].files[0].path = "C:\\a.jpg".into()));
    }

    #[test]
    fn an_update_keeps_what_was_edited_meanwhile() {
        let was = App { link: "github.com/a/a".into(), mark: "1".into(), version: "1.0".into(), ..sample().apps.remove(0) };
        let record = files::Record { path: "7z-2.exe".into(), size: 6, sha256: "01".into() };
        let new = App { file: "7z-2.exe".into(), files: vec![record], version: "2.0".into(), mark: "2".into(), ..was.clone() };
        let taken = |mut app: App, new: &App| {
            app.take_over(&was, new);
            app
        };
        assert_eq!(taken(was.clone(), &new), new, "nothing was edited");
        let edited = App { name: "Zip".into(), pin: false, args: "/S /D=C:\\Zip".into(), presets: vec![], license: String::new(), ..was.clone() };
        let both = App { file: new.file.clone(), files: new.files.clone(), version: new.version.clone(), mark: new.mark.clone(), ..edited.clone() };
        assert_eq!(taken(edited.clone(), &new), both);
        // Switches for one kind of installer are wrong for another.
        let other = App { kind: Kind::Inno, args: "/VERYSILENT".into(), ..new.clone() };
        assert_eq!(taken(edited, &other).args, "/VERYSILENT");
        let link = taken(App { link: "github.com/b/b".into(), ..was.clone() }, &new);
        assert_eq!((link.link.as_str(), link.mark.as_str(), link.version.as_str()), ("github.com/b/b", "", "2.0"));
    }

    #[test]
    fn ids_are_unique_and_safe() {
        assert_eq!(new_id("VLC media player", [].into_iter()), "vlc-media-player");
        assert_eq!(new_id("7-Zip", ["7-zip"].into_iter()), "7-zip-2");
        assert_eq!(new_id("***", [].into_iter()), "app");
        assert_eq!(new_id("CON", [].into_iter()), "con-2");
    }
}
