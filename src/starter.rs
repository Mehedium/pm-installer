//! The ready-made apps behind "Add app": a name, a link and the silent switches for each. The list
//! is a file in the GitHub project, so it can grow without a new version. A copy of it is in here
//! for when there's no internet.

use crate::{
    book::{App, new_id},
    files, net, source,
};
use serde::Deserialize;
use std::{
    fs::{self, File},
    path::Path,
};

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Starter {
    pub name: String,
    pub link: String,
    /// What the installer was called when it was put on the list, to know its next version by.
    pub file: String,
    pub args: String,
    pub listed_as: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct List {
    #[serde(rename = "app")]
    apps: Vec<Starter>,
}

const LIST: &str = include_str!("../starter/apps.toml");

/// The icons of everything on it, called `<id>.ico`.
const ICONS: [(&str, &[u8]); 11] = [
    ("7-zip", include_bytes!("../starter/icons/7-zip.ico")),
    ("anydesk", include_bytes!("../starter/icons/anydesk.ico")),
    ("everything", include_bytes!("../starter/icons/everything.ico")),
    ("firefox", include_bytes!("../starter/icons/firefox.ico")),
    ("pdfcraft", include_bytes!("../starter/icons/pdfcraft.ico")),
    ("potplayer", include_bytes!("../starter/icons/potplayer.ico")),
    ("prism-download-manager", include_bytes!("../starter/icons/prism-download-manager.ico")),
    ("qbittorrent", include_bytes!("../starter/icons/qbittorrent.ico")),
    ("steam", include_bytes!("../starter/icons/steam.ico")),
    ("sumatrapdf", include_bytes!("../starter/icons/sumatrapdf.ico")),
    ("vlc-media-player", include_bytes!("../starter/icons/vlc-media-player.ico")),
];

/// Size and SHA-256 of the Firefox logo in 0.6.0. It was the one of Firefox's installer, in a dark
/// box that can hardly be seen in this app.
const BOXED: (u64, &str) = (33199, "a288764434731a32c9e1224f3047045a93aa30fea96e9688df58fed9f4a38340");

/// Gives an app that was added with that logo the right one.
pub fn renew(ico: &Path) {
    if let Some((_, logo)) = ICONS.iter().find(|(id, _)| *id == "firefox") {
        swap(ico, BOXED, logo);
    }
}

/// Replaces a file, but only if it's exactly the one that's meant.
fn swap(file: &Path, (size, sha256): (u64, &str), new: &[u8]) {
    if fs::metadata(file).is_ok_and(|m| m.len() == size) && File::open(file).and_then(|f| files::hash(f, None, &mut |_| true)).is_ok_and(|(hash, _)| hash == sha256) {
        let _ = fs::write(file, new);
    }
}

/// The folder on GitHub with the list and its icons. A development build has its own.
fn home() -> String {
    #[cfg(feature = "dev")]
    return format!("{}/starter", crate::demo::web::base());
    #[cfg(not(feature = "dev"))]
    "https://raw.githubusercontent.com/Mehedium/pm-installer/main/starter".into()
}

impl Starter {
    pub fn id(&self) -> String {
        new_id(&self.name, [].into_iter())
    }

    /// Whether this app is on someone's list already, by its name or its link.
    pub fn is(&self, app: &App) -> bool {
        let plain = |link: &str| {
            let link = link.trim().trim_end_matches('/').to_lowercase();
            link.split_once("://").map_or(link.clone(), |(_, rest)| rest.trim_start_matches("www.").to_owned())
        };
        app.name.trim().eq_ignore_ascii_case(&self.name) || !app.link.is_empty() && plain(&app.link) == plain(&self.link)
    }

    /// Its icon file: the one in here, or the one on GitHub for an app that was added there later.
    pub fn icon(&self) -> Option<Vec<u8>> {
        let id = self.id();
        if let Some((_, own)) = ICONS.iter().find(|(name, _)| *name == id) {
            return Some(own.to_vec());
        }
        fetch(&format!("{}/icons/{id}.ico", home()), 1 << 20).filter(|data| data.starts_with(&[0, 0, 1, 0]))
    }
}

/// All of a small file, if it can be had.
pub fn fetch(url: &str, most: usize) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let read = net::get(url, &mut |piece| {
        data.extend_from_slice(piece);
        if data.len() > most { Err(source::stopped()) } else { Ok(()) }
    });
    read.ok().map(|()| data)
}

/// The list inside the app.
pub fn own() -> Vec<Starter> {
    read(LIST).unwrap_or_default()
}

/// The one on GitHub, if there's an internet connection.
pub fn newest() -> Option<Vec<Starter>> {
    read(&String::from_utf8(fetch(&format!("{}/apps.toml", home()), 1 << 20)?).ok()?)
}

/// Every entry that makes sense, by name. None if nothing does.
fn read(text: &str) -> Option<Vec<Starter>> {
    let mut all = toml::from_str::<List>(text).ok()?.apps;
    let one_line = |t: &str| !t.contains(char::is_control);
    all.retain(|s| !s.name.trim().is_empty() && source::read(&s.link).is_ok() && [&s.name, &s.file, &s.args, &s.listed_as].iter().all(|t| one_line(t)));
    all.sort_by_cached_key(|s| s.name.to_lowercase());
    all.dedup_by_key(|s| s.id());
    (!all.is_empty()).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_inside_the_app_is_complete() {
        let list = own();
        let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["7-Zip", "AnyDesk", "Everything", "Firefox", "PdfCraft", "PotPlayer", "Prism Download Manager", "qBittorrent", "Steam", "SumatraPDF", "VLC media player"]);
        for starter in &list {
            assert!(!starter.file.is_empty() && !starter.args.is_empty(), "{starter:?}");
            assert!(ICONS.iter().any(|(id, data)| *id == starter.id() && data.starts_with(&[0, 0, 1, 0])), "no icon for {}", starter.name);
        }
        let anydesk = list.iter().find(|s| s.name == "AnyDesk").unwrap();
        assert!(anydesk.args.contains("--create-desktop-icon") && anydesk.args.contains("--create-shortcuts") && !anydesk.args.contains("start-with-win"));
    }

    #[test]
    fn only_the_old_logo_is_replaced() {
        let file = std::env::temp_dir().join(format!("pm installer logo-{}.ico", std::process::id()));
        let old = files::hash_text("old");
        for (is, becomes) in [("old", "new one"), ("own", "own"), ("another", "another")] {
            fs::write(&file, is).unwrap();
            swap(&file, (3, old.as_str()), b"new one");
            assert_eq!(fs::read_to_string(&file).unwrap(), becomes);
        }
        let _ = fs::remove_file(&file);
        assert!(ICONS.iter().all(|(_, logo)| logo.len() as u64 != BOXED.0));
    }

    #[test]
    fn leaves_out_what_makes_no_sense() {
        let text = "[[app]]\nname = \"B\"\nlink = \"https://e.com/b.exe\"\n[[app]]\nname = \" \"\nlink = \"https://e.com/x.exe\"\n[[app]]\nname = \"C\"\nlink = \"ftp://e.com/c.exe\"\n[[app]]\nname = \"a\"\nlink = \"github.com/a/a\"\nnew_thing = 1\n[[app]]\nname = \"A\"\nlink = \"github.com/a/b\"\n";
        assert_eq!(read(text).unwrap().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["a", "B"]);
        assert_eq!((read("[[app"), read("other = 1")), (None, None));
    }

    #[test]
    fn knows_what_is_there_already() {
        let starter = Starter { name: "7-Zip".into(), link: "https://github.com/ip7z/7zip".into(), ..Starter::default() };
        let app = |name: &str, link: &str| App { name: name.into(), link: link.into(), ..App::default() };
        assert!(starter.is(&app("7-zip ", "")) && starter.is(&app("Zip", "GitHub.com/ip7z/7zip/")) && starter.is(&app("Zip", "https://www.github.com/ip7z/7zip")));
        assert!(!starter.is(&app("Zip", "")) && !starter.is(&app("7-Zip ZS", "github.com/mcmilk/7-Zip-zstd")));
    }

    /// Downloads everything on the list from where it really is, and installs nothing.
    #[test]
    #[ignore = "needs the internet"]
    fn real_downloads() {
        let base = std::env::temp_dir().join(format!("pm installer starters-{}", std::process::id()));
        let folders = crate::book::Folders { root: base.join("drive"), work: base.join("work") };
        for starter in own() {
            match crate::tasks::add(&folders, &starter, starter.id(), &mut |_| true) {
                Ok(app) => println!("{}: {} {:?}, version {:?}, {:?}, {}, icon {}", app.name, app.file, app.kind, app.version, app.args, crate::files::size_text(app.size()), app.ico(&folders).exists()),
                Err(t) => println!("{}: {}", starter.name, t.text()),
            }
        }
        let _ = std::fs::remove_dir_all(base);
    }
}
