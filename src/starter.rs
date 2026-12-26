//! The ready-made apps behind "Add app": a name, a link and the silent switches for each. The list
//! is a file in the GitHub project, so it can grow without a new version. A copy of it is in here
//! for when there's no internet.
//!
//! The ready-made commands are here too. Those only come with the app itself.

use crate::{
    book::{App, Book, Command, Runs, new_id},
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

/// A ready-made command.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ReadyMade {
    pub name: String,
    /// Something to know before it runs, if there's anything.
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub runs: Runs,
    /// Seconds, until it has run on a PC.
    pub usual: u32,
    #[serde(default)]
    pub script: String,
}

impl ReadyMade {
    /// Whether it's on someone's list already, whatever it's called there.
    pub fn is(&self, command: &Command) -> bool {
        command.name.trim().eq_ignore_ascii_case(&self.name) || self.does(command)
    }

    /// Whether a command still does what this one does.
    pub fn does(&self, command: &Command) -> bool {
        command.runs == self.runs && command.script.trim().lines().map(str::trim_end).eq(self.script.lines().map(str::trim_end))
    }

    pub fn command(self, id: String) -> Command {
        Command { id, name: self.name, runs: self.runs, sha256: files::hash_text(&self.script), script: self.script, usual: self.usual, ..Command::default() }
    }
}

/// Puts all of them on the list, once. Whoever deletes one is rid of it. Says if it did.
pub fn stock(book: &mut Book) -> bool {
    if book.settings.ready_made {
        return false;
    }
    book.settings.ready_made = true;
    for one in commands() {
        if !book.commands.iter().any(|c| one.is(c)) {
            let id = new_id(&one.name, book.commands.iter().map(|c| c.id.as_str()));
            book.commands.push(one.command(id));
        }
    }
    true
}

/// Ready-made commands that aren't any more, by name, with the SHA-256 of what they did: what runs
/// them, then their lines. Most are part of Diagnostics now.
const RETIRED: [(&str, &str); 24] = [
    ("Repair Windows files", "9c7c344dc4b2ec97a00368b9f340c0b97247ea8d8d1655099bf95a794e26630f"),
    ("Check the disk", "c0246c2065b597b83508dd3874cb219757abbf1031e7c0d520b4b8d72dfe82fe"),
    ("Reset Windows Update", "f9de76300ed5f0767c055e8a6d16760c66a3e4a941da5b0e782808879c2d15a3"),
    ("Reset the network", "80e9cb4d9298a447236468a4584b444c8408f6c9b8e86b52c387e42135ad1e88"),
    ("Reset the firewall", "ba5527f08336ca8af49cfb881e51aeb5b59287be3aaaf5a6db6990601428f095"),
    ("Clear the printer queue", "92f3dbcf58fc3ee838ea079adf49a9f82c017b92ec5202852216dd0f7a37940e"),
    ("Restart the sound", "20c37a973cd172a74865fbc7ca10427e514ff2dd0c46614426b5997dba43cc8c"),
    ("Restart the taskbar", "fc4bf4db57a79f61d865cfb89c78ffe0e0c02f90511baeb016fc732c34224ee0"),
    ("Rebuild the search index", "02d5a6c8b50adf9865d8e2bdc25551065e4040a1d71d1f8dc9f8864b4a3151ca"),
    ("Quick virus scan", "6a257e2dd9b640f23467d185aa9715131ddc4fdb8768474daf83e8c8b23d1bea"),
    ("Internet check", "127dc65b7294bbd4775a0ad9b7d85a929edeb758f832af922e8bf807af104222"),
    ("BitLocker status", "4f5bdf7e9e4f6103ff3d64f3e6758f580f33800d7045b8e560336dc50a049060"),
    ("Windows key in the BIOS", "1f1456c45cb5e12021e3be6525353acbfb53a6598426ebec6a431cf39b351c6e"),
    ("Recent blue screens", "8a04a0011a524268eb263e5f3e38c635248ea095a36f3c3762f135d8563dd3ea"),
    ("Sudden shutdowns", "abcac06292c5a71a3143224f70955b1b149f6dbe1445f405227d5f30b35df45d"),
    ("Disk errors", "d8d55b83918d7273c693e611918347e79721ac550ac9638d2d7fae0dc8a45a07"),
    ("Recent app crashes", "17157b812607d4817fc85617b518602a692602e06f0dc91a76c9e77c7539519f"),
    ("Recent updates", "73d58626b966182327277f4febbfd8e040f96ee22938ae60e667eb106665da30"),
    ("Startup apps", "28ea4912bf9291d82bccd7a4308e1a50fcdd57894b628c55ab5e891a6d07f8df"),
    ("Busiest programs", "49849d9871d5275d75e5e815efabe373f0f0846ad6e62c5acd71e1eb7b5da5d8"),
    ("Turn off fast startup", "772bfa36a4854c31ffa33fdd904357a22c1a3dd03eeb71f955e62f178a3b59c5"),
    ("Test the memory", "4366bc40c39c4799ff2d864a34783aee36382637bde88b5e013a27217a0aa7dc"),
    ("Startup options", "927e2419f9b49e73e98f2802f210cc4e34cf2dda9f9049aaf16cd003e9590508"),
    ("Restart into the BIOS", "8d56f6b8d58ebefb5812c9f312de32552563b7cd3992be89f7339ab602254006"),
];

/// Takes them off the list, unless someone has rewritten one. That one is theirs. Says if it did.
pub fn retire(book: &mut Book) -> bool {
    let before = book.commands.len();
    book.commands.retain(|c| {
        // The one for the clock had no script, and nothing else has none.
        if c.script.trim().is_empty() {
            return false;
        }
        let Some((_, was)) = RETIRED.iter().find(|(name, _)| c.name.trim().eq_ignore_ascii_case(name)) else { return true };
        let runs = if c.runs == Runs::Cmd { "cmd" } else { "powershell" };
        let lines: Vec<&str> = c.script.trim().lines().map(str::trim_end).collect();
        files::hash_text(&format!("{runs}\n{}", lines.join("\n"))) != *was
    });
    book.commands.len() != before
}

/// All ready-made commands.
pub fn commands() -> Vec<ReadyMade> {
    #[derive(Deserialize)]
    struct All {
        command: Vec<ReadyMade>,
    }
    let mut all = toml::from_str::<All>(include_str!("../starter/commands.toml")).map(|a| a.command).unwrap_or_default();
    for one in &mut all {
        one.script = one.script.trim().to_owned();
        #[cfg(feature = "dev")]
        if crate::demo::on() {
            crate::demo::harmless(one);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ready_made_commands_are_complete() {
        let all = commands();
        let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["What fills the disk", "Free up space"]);
        for one in &all {
            assert!(one.usual > 0 && !one.script.is_empty() && !one.about.is_empty(), "{one:?}");
            let command = one.clone().command("x".into());
            assert!(command.intact() && one.is(&command));
            assert_eq!(all.iter().filter(|other| other.is(&command)).count(), 1, "{}", one.name);
        }
        let named = Command { name: " free UP space".into(), ..Command::default() };
        assert!(all[1].is(&named) && !all[0].is(&named));
        // Saved with other line ends and under another name it's still the same.
        let copy = Command { name: "sizes".into(), script: all[0].script.replace('\n', "\r\n") + "\r\n", ..Command::default() };
        assert!(all[0].is(&copy) && !all[0].is(&Command { runs: Runs::Cmd, ..copy }));
    }

    #[test]
    fn they_go_on_the_list_once() {
        let mut book = Book { commands: vec![Command { id: "free-up-space".into(), name: "free up space".into(), script: "mine".into(), ..Command::default() }], ..Book::default() };
        assert!(stock(&mut book));
        let all = commands();
        assert!(book.commands.len() == all.len() && book.commands[0].script == "mine", "the user's own one stays");
        let ids: std::collections::BTreeSet<&str> = book.commands.iter().map(|c| c.id.as_str()).collect();
        assert!(ids.len() == all.len() && book.commands[1..].iter().all(Command::intact));
        // Deleted ones don't come back, also after the list was read again.
        book.commands.truncate(1);
        let mut again = Book::parse(&toml::to_string_pretty(&book).unwrap()).unwrap();
        assert!(!stock(&mut again) && again.commands.len() == 1);
    }

    #[test]
    fn the_old_ones_go_unless_they_were_rewritten() {
        let old = |name: &str, runs: &str, script: &str| format!("[[command]]\nid = '{name}'\nname = '{name}'\nruns = '{runs}'\nscript = '''\n{script}'''\nsha256 = ''\n");
        let text = [
            old("Startup options", "cmd", "shutdown.exe /r /o /t 5\r\n"),
            old("Sync the clock", "clock", ""),
            old("Reset the firewall", "cmd", "netsh.exe advfirewall reset  \n\n"),
            // Changed, called something else, and someone's own.
            old("reset the FIREWALL", "cmd", "netsh.exe advfirewall reset\necho done"),
            old("Safe mode", "cmd", "shutdown.exe /r /o /t 5"),
            old("Mine", "powershell", "'hi'"),
        ];
        let mut book = Book::parse(&text.concat()).unwrap();
        assert!(retire(&mut book) && !retire(&mut book));
        assert_eq!(book.commands.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["reset the FIREWALL", "Safe mode", "Mine"]);
        assert!(!stock(&mut Book { settings: crate::book::Settings { ready_made: true, ..Default::default() }, ..Book::default() }));
    }

    /// PowerShell only reads them here. Running them on this PC is out of the question.
    #[test]
    fn powershell_understands_the_ready_made_commands() {
        let dir = std::env::temp_dir().join(format!("pm installer ready-made-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let list: Vec<String> = commands().into_iter().filter(|c| c.runs == Runs::PowerShell).enumerate().map(|(i, one)| {
            let file = dir.join(format!("{i}.txt"));
            crate::shell::write_script(&file, &one.script).unwrap();
            crate::shell::quote(file.display())
        }).collect();
        let look = format!("foreach ($f in {}) {{ $e = $null; [void][Management.Automation.Language.Parser]::ParseFile($f, [ref]$null, [ref]$e); $e | % {{ \"$f $_\" }} }}; 'read'", list.join(", "));
        let out = crate::shell::run_within(&look, &dir, std::time::Duration::from_secs(60)).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(list.len() == 2 && out.text == "read", "{}", out.text);
    }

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
