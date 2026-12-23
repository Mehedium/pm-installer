//! `apps.toml`: the list of apps and commands, and the folders beside the exe.

use crate::{bookmarks::Bookmark, files, installer::Kind, shop::Shop, trouble::Trouble};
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

    /// Where its icon is kept, if not in its installer.
    pub fn ico(&self, folders: &Folders) -> PathBuf {
        folders.app(&self.id).join("icon.ico")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub name: String,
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
    fn parse(text: &str) -> Result<Book, String> {
        let book: Book = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        for app in &book.apps {
            let inside = files::stays_inside(&app.id) && files::stays_inside(&app.file) && (!app.zipped() || files::stays_inside(&app.inside)) && app.files.iter().all(|f| files::stays_inside(&f.path));
            if !inside || app.id.contains(['\\', '/']) {
                return Err(format!("{} points outside its folder", app.name));
            }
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

    /// Writes a new file and swaps it in, so a drive pulled mid-save can't lose the list.
    pub fn save(&self, folders: &Folders) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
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
            settings: Settings { main_folder: "D:\\PM Installer".into(), no_auto_update: true, drive_speed: 31, scan: true, no_bookmarks: true },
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
                usual: 7,
                files: vec![files::Record { path: "7z.exe".into(), size: 5, sha256: "00".into() }],
                ..App::default()
            }],
            commands: vec![Command { id: "x".into(), name: "X".into(), sha256: files::hash_text(&script), script, presets: vec![], usual: 0 }],
            bookmarks: vec![Bookmark { name: "Banks & \"more\"".into(), address: "https://example.com/?a=1&b=2".into(), folder: "Money/Banks".into() }],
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
    }

    #[test]
    fn ids_are_unique_and_safe() {
        assert_eq!(new_id("VLC media player", [].into_iter()), "vlc-media-player");
        assert_eq!(new_id("7-Zip", ["7-zip"].into_iter()), "7-zip-2");
        assert_eq!(new_id("***", [].into_iter()), "app");
        assert_eq!(new_id("CON", [].into_iter()), "con-2");
    }
}
