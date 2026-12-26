//! Development only: a pretend drive full of pretend installers, for trying the app safely.
//!
//! Nothing real is installed, restarted or excluded. The installers are copies of this exe that
//! wait a little and add a name to a registry key of their own. Everything is deleted on exit.

use crate::{
    book::{App, Book, Command, Folders, Runs, Settings, new_id},
    bloat,
    bookmarks::{self, Bookmark, Browser},
    devices::Device,
    drivers::{self, Here, Pretend, Saved},
    files, inf,
    installer::Kind,
    logs, profiles,
    shop::{Places, Shop},
    sites::Website,
    speed,
    starter::{self, ReadyMade},
    stats, sync,
    walls::{self, Pair},
    when, win,
};
use std::{
    env, fs, io,
    io::{Seek, Write},
    path::{Path, PathBuf},
    process::exit,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

/// Stands in for GitHub and other sites, on this PC only.
pub mod web {
    use std::{
        collections::HashMap,
        io::{self, BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        path::PathBuf,
        sync::{Mutex, OnceLock},
        thread,
        time::Duration,
    };

    #[derive(Clone, Default)]
    pub struct Reply {
        pub code: u32,
        /// Extra lines, each with its line break.
        pub headers: String,
        pub body: Vec<u8>,
        /// Sent after the body, then zeros until there are this many bytes.
        pub file: Option<(PathBuf, u64)>,
        /// Megabytes a second, 0 for as fast as it goes.
        pub speed: u64,
    }

    impl Reply {
        pub fn new(code: u32, body: &[u8]) -> Reply {
            Reply { code, body: body.to_vec(), ..Reply::default() }
        }
    }

    static PAGES: Mutex<Option<HashMap<String, Reply>>> = Mutex::new(None);

    /// Its address, without a slash at the end. The first call starts it.
    pub fn base() -> &'static str {
        static BASE: OnceLock<String> = OnceLock::new();
        BASE.get_or_init(|| {
            let server = TcpListener::bind("127.0.0.1:0").expect("a free port");
            let port = server.local_addr().expect("an address").port();
            thread::spawn(move || {
                for visitor in server.incoming().flatten() {
                    thread::spawn(move || answer(visitor));
                }
            });
            format!("http://127.0.0.1:{port}")
        })
    }

    pub fn put(path: &str, reply: Reply) {
        PAGES.lock().unwrap().get_or_insert_default().insert(path.to_owned(), reply);
    }

    fn answer(visitor: TcpStream) -> io::Result<()> {
        let mut lines = BufReader::new(&visitor).lines();
        let first = lines.next().unwrap_or(Ok(String::new()))?;
        let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
        let mut known = String::new();
        for line in lines {
            let line = line?;
            if line.is_empty() {
                break;
            }
            if let Some(tag) = line.strip_prefix("If-None-Match: ") {
                known = format!("ETag: {tag}\r\n");
            }
        }
        let mut reply = PAGES.lock().unwrap().as_ref().and_then(|p| p.get(&path).cloned()).unwrap_or(Reply::new(404, b""));
        if !known.is_empty() && reply.headers.contains(&known) {
            reply = Reply::new(304, b"");
        }
        let size = reply.file.as_ref().map_or(reply.body.len() as u64, |f| f.1);
        let mut out = &visitor;
        write!(out, "HTTP/1.1 {} Demo\r\n{}Content-Length: {size}\r\nConnection: close\r\n\r\n", reply.code, reply.headers)?;
        if let Some((file, size)) = &reply.file {
            reply.body = std::fs::read(file)?;
            reply.body.resize((*size).max(reply.body.len() as u64) as usize, 0);
        }
        for piece in reply.body.chunks(1 << 20) {
            out.write_all(piece)?;
            if reply.speed > 0 {
                thread::sleep(Duration::from_millis(1000 / reply.speed));
            }
        }
        out.flush()
    }
}

/// Stands in for Windows' list of installed apps.
const KEY: &str = if cfg!(test) { "Software\\PM Installer demo test" } else { "Software\\PM Installer demo" };
static ON: AtomicBool = AtomicBool::new(false);

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

fn place() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(if cfg!(test) { "target\\demo test" } else { "target\\demo" })
}

/// Holds a file to try "Add app" with.
pub fn downloads() -> PathBuf {
    place().join("downloads")
}

fn register(name: &str) {
    let _ = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!("{KEY}\\{name}")).and_then(|(k, _)| k.set_value("DisplayName", &name));
}

/// A copy of this exe called "... setup.exe" is one of the pretend installers, and one called
/// "... portable.exe" a pretend app.
/// Its arguments are what to do, for how many seconds, and the name to add, or to take away again.
pub fn act_as_installer() {
    let exe = env::current_exe().unwrap_or_default();
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if stem.to_lowercase().ends_with("portable") {
        rfd::MessageDialog::new().set_title(&stem).set_description("Dummy app. It runs without being installed.").show();
        exit(0);
    }
    let Some(own_name) = stem.to_lowercase().strip_suffix("setup").map(|s| stem[..s.len()].trim().to_owned()) else { return };
    let args: Vec<String> = env::args().skip(1).collect();
    let what = args.first().map_or("window", String::as_str);
    let name = if args.len() > 2 { args[2..].join(" ") } else { own_name.clone() };
    thread::sleep(Duration::from_secs(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0)));
    match what {
        "fail" => exit(1603),
        "quiet" => exit(0),
        // Long enough to need Stop, but never left running for good.
        "stuck" => {
            thread::sleep(Duration::from_secs(600));
            exit(1603)
        }
        "window" => {
            let answer = rfd::MessageDialog::new().set_title(&name).set_description("Dummy installer. Nothing gets installed.").set_buttons(rfd::MessageButtons::OkCancel).show();
            if answer != rfd::MessageDialogResult::Ok {
                exit(1602);
            }
        }
        "remove" => {
            let answer = rfd::MessageDialog::new().set_title(&name).set_description("Dummy uninstaller. OK takes it off the demo's list, and nothing else.").set_buttons(rfd::MessageButtons::OkCancel).show();
            if answer != rfd::MessageDialogResult::Ok {
                exit(1602);
            }
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(format!("{KEY}\\{name}"));
            exit(0)
        }
        _ => {}
    }
    register(&name);
    if let Some(pc) = env::var_os("PM_INSTALLER_PC").map(PathBuf::from) {
        let _ = win::shortcuts(&PathBuf::from(format!("C:\\Program Files\\{own_name}\\{own_name}.exe")), ("", 0), &[pc.join("Start menu").join(format!("{own_name}.lnk"))]);
        if what == "busy" {
            let _ = fs::write(pc.join("taskbar.busy"), "");
        }
    }
    exit(if what == "restart" { 3010 } else { 0 })
}

/// Ready-made commands change the PC they run on, so in here they only look like it.
pub fn harmless(one: &mut ReadyMade) {
    let wait = |s: u32| format!("ping -n {} 127.0.0.1 >nul", s + 1);
    let (runs, usual, script) = match one.name.as_str() {
        _ if one.runs == Runs::Clock => return,
        "Repair Windows files" => (Runs::Cmd, 25, format!("echo This is a demo, so nothing is repaired.\n{0}\nfor /l %%p in (5,5,100) do (echo Verification %%p%% complete. & {0})\necho Windows found no damaged files.", wait(1))),
        "Check the disk" => (Runs::Cmd, 4, format!("echo This is a demo, so no disk is checked.\n{}\necho The rest is repaired when this PC restarts.\nexit /b 3010", wait(3))),
        "Reset the network" => (Runs::Cmd, 2, format!("echo This is a demo, so the network stays as it is.\n{}\nexit /b 3010", wait(1))),
        "BitLocker status" => (Runs::Cmd, 1, "echo Volume C: [Windows]\necho     Conversion Status:    Fully Decrypted\necho     Protection Status:    Protection Off".into()),
        "Windows key in the BIOS" => (Runs::PowerShell, 1, "'DEMO1-DEMO2-DEMO3-DEMO4-DEMO5'\n'[4.0] Professional OEM:DM'".into()),
        "Recent blue screens" => (Runs::PowerShell, 1, "'12-12-2026 9:41 PM  0x00000124  WHEA_UNCORRECTABLE_ERROR'\n'03-12-2026 11:05 AM  0x0000001a  MEMORY_MANAGEMENT'".into()),
        "Startup apps" => (Runs::PowerShell, 1, "'On   AnyDesk'\n'Off  OneDrive'\n'On   SecurityHealth'".into()),
        "Internet check" => (Runs::PowerShell, 2, "'Connection  Wi-Fi, Demo wireless adapter'\n'Router      192.168.0.1 answers in 2 ms'\nStart-Sleep 1\n\"Internet    1.1.1.1 doesn't answer\"\n\"DNS         192.168.0.1 doesn't find websites\"\n''\n\"The internet can't be reached. Look at the router and its line.\"".into()),
        "Sudden shutdowns" => (Runs::PowerShell, 1, "'When it was started again after that:'\n'11-12-2026 10:02 AM  power lost, or it froze'".into()),
        "Disk errors" => (Runs::PowerShell, 1, "'  14 x  bad sector, Demo hard disk, last on 20-12-2026 4:31 PM'".into()),
        "Recent app crashes" => (Runs::PowerShell, 1, "'   3 x  demo.exe crashed in demo.dll, last on 19-12-2026 1:15 PM'".into()),
        "Recent updates" => (Runs::PowerShell, 1, "'OK      11-12-2026  Demo update (KB0000001)'\n'Failed  09-12-2026  Demo update (KB0000002), code 0x80070643'".into()),
        "Busiest programs" => (Runs::PowerShell, 1, "'Processor'\n'    12.0 %   demo'\n''\n'Memory, 3.1 of 4.0 GB in use'\n'   1,024 MB  demo'".into()),
        "What fills the disk" => (Runs::PowerShell, 2, "'9 of 119 GB free'\nStart-Sleep 2\n'   41.0 GB  C:\\Users\\Owner\\Videos'\n'   22.5 GB  C:\\Windows'".into()),
        "Restart into the BIOS" => (Runs::Cmd, 1, "echo This PC can't open its BIOS by itself. Press its key while it starts.\nexit /b 1".into()),
        "Test the memory" => (Runs::Cmd, 1, "echo This is a demo, so there won't be one.\nexit /b 3010".into()),
        name => (Runs::PowerShell, 2, format!("'This is a demo, so nothing happens: {name}'\nStart-Sleep 2\n'Done'")),
    };
    (one.runs, one.usual, one.script) = (runs, usual, script);
}

/// Whether a file is one of the pretend ones. Anything else could really change this PC.
pub fn pretend(file: &Path) -> bool {
    win::product_name(file).is_some_and(|n| n == "PM Installer")
}

/// Projects on a GitHub of its own, with newer versions of some of the apps.
fn projects(apps: &mut [App]) -> io::Result<()> {
    let exe = env::current_exe()?;
    let publish = |repo: &str, tag: &str, files: &[(&str, PathBuf, u64, &str)], speed: u64| {
        let files: Vec<String> = files
            .iter()
            .map(|(name, from, megabytes, sha256)| {
                let path = format!("/files/{repo}/{tag}/{}", name.replace(' ', "%20"));
                let size = fs::metadata(from).map_or(0, |m| m.len()).max(megabytes << 20);
                web::put(&path, web::Reply { file: Some((from.clone(), size)), speed, ..web::Reply::new(200, b"") });
                let digest = if sha256.is_empty() { "null".to_owned() } else { format!("\"sha256:{sha256}\"") };
                format!(r#"{{"name":"{name}","size":{size},"digest":{digest},"browser_download_url":"{}{path}"}}"#, web::base())
            })
            .collect();
        let text = format!(r#"{{"tag_name":"{tag}","assets":[{}]}}"#, files.join(","));
        web::put(&format!("/api/repos/pm-demo/{repo}/releases/latest"), web::Reply::new(200, text.as_bytes()));
    };
    let zip = place().join("downloads newer").join("IrfanView.zip");
    zipped(&zip, &["IrfanView setup.exe", "Read this too.exe"])?;
    for app in apps {
        let (repo, version) = match app.id.as_str() {
            "google-chrome" => ("chrome", "131.0"),
            "7-zip" => ("7-zip", "24.08"),
            "notepad" => ("notepad", "8.9.9"),
            "libreoffice" => ("libreoffice", "24.8"),
            "irfanview" => ("irfanview", "4.70"),
            "discord" => ("discord", ""),
            _ => continue,
        };
        app.link = format!("github.com/pm-demo/{repo}");
        app.version = version.into();
        let file = app.file.as_str();
        match repo {
            "chrome" => publish(repo, "v143.0", &[(file, exe.clone(), 90, "")], 12),
            "7-zip" => publish(repo, "26.06", &[(file, exe.clone(), 12, "")], 8),
            "notepad" => publish(repo, "v8.9.9", &[(file, exe.clone(), 11, &app.files[0].sha256)], 0),
            "libreoffice" => publish(repo, "26.2", &[(file, exe.clone(), 70, "")], 20),
            "irfanview" => publish(repo, "4.75", &[(file, zip.clone(), 0, "")], 4),
            // Discord's is gone.
            _ => {}
        }
    }
    let more = [("Paint.Tool.3.2.x64.setup.exe", 24), ("Paint.Tool.3.2.x86.setup.exe", 21), ("Paint.Tool.3.2.x64.portable.exe", 24)];
    publish("paint-tool", "v3.2", &more.map(|(name, megabytes)| (name, exe.clone(), megabytes, "")), 8);
    Ok(())
}

/// The ready-made apps, with pretend installers behind the links of a GitHub of its own.
fn starters() -> io::Result<()> {
    let exe = env::current_exe()?;
    let apps = [
        ("7-Zip", 2, 0),
        ("AnyDesk", 5, 6),
        ("Everything", 2, 0),
        ("Firefox", 66, 25),
        ("PdfCraft", 24, 12),
        ("PotPlayer", 38, 20),
        ("Prism Download Manager", 9, 6),
        ("qBittorrent", 41, 20),
        ("Steam", 2, 0),
        ("SumatraPDF", 9, 6),
        ("VLC media player", 44, 20),
    ];
    let mut list = String::new();
    for (name, megabytes, speed) in apps {
        let (file, path) = (format!("{name} setup.exe"), format!("/starter/files/{}.exe", new_id(name, [].into_iter())));
        // Steam's is gone.
        if name != "Steam" {
            let size = fs::metadata(&exe)?.len().max(megabytes << 20);
            let headers = format!("Content-Disposition: attachment; filename=\"{file}\"\r\n");
            web::put(&path, web::Reply { headers, file: Some((exe.clone(), size)), speed, ..web::Reply::new(200, b"") });
        }
        list += &format!("[[app]]\nname = '{name}'\nlink = '{}{path}'\nfile = '{file}'\nargs = 'ok 3 {name}'\n\n", web::base());
    }
    web::put("/starter/apps.toml", web::Reply::new(200, list.as_bytes()));
    Ok(())
}

/// Answers for Windows Defender, so the real one is never asked or changed.
pub fn defender(script: &str, f: &Folders) -> String {
    let excluded = place().join("excluded");
    thread::sleep(Duration::from_millis(700));
    if script.starts_with("Add-MpPreference") {
        let _ = fs::write(&excluded, "");
    } else if script.starts_with("Remove-MpPreference") {
        let _ = fs::remove_file(&excluded);
    }
    let list = if excluded.exists() { format!("EX|{}\nEX|{}\n", f.apps().display(), f.work.display()) } else { String::new() };
    format!("AV|397568|Windows Defender\nON|True\n{list}")
}

/// Pretend installers all look like this app, so the list borrows icons from programs on the PC.
pub fn icon_file(id: &str) -> Option<PathBuf> {
    let files: &[&str] = match id {
        "google-chrome" => &["C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe"],
        "7-zip" => &["C:\\Program Files\\7-Zip\\7zFM.exe", "C:\\Windows\\explorer.exe"],
        "vlc-media-player" => &["C:\\Program Files\\VideoLAN\\VLC\\vlc.exe", "C:\\Program Files\\Windows Media Player\\wmplayer.exe"],
        "notepad" => &["C:\\Program Files\\Notepad++\\notepad++.exe", "C:\\Windows\\System32\\notepad.exe"],
        "anydesk" => &["C:\\Program Files (x86)\\AnyDesk\\AnyDesk.exe", "C:\\Windows\\System32\\mstsc.exe"],
        "libreoffice" => &["C:\\Program Files\\LibreOffice\\program\\soffice.exe", "C:\\Windows\\write.exe"],
        "visual-c-runtime" => &["C:\\Windows\\System32\\msiexec.exe"],
        "winrar" => &["C:\\Program Files\\WinRAR\\WinRAR.exe", "C:\\Windows\\System32\\cleanmgr.exe"],
        "zoom" => &["C:\\Program Files\\Zoom\\bin\\Zoom.exe", "C:\\Windows\\System32\\magnify.exe"],
        "irfanview" => &["C:\\Program Files\\IrfanView\\i_view64.exe", "C:\\Windows\\System32\\mspaint.exe"],
        "rufus" => &["C:\\Windows\\System32\\dfrgui.exe"],
        // What an installer without an icon looks like.
        "adobe-reader" | "discord" => &["-"],
        _ => return None,
    };
    // The pictures in the README don't show one app under another's icon.
    let own = if env::var_os("PM_INSTALLER_OWN_ICONS").is_some() { 1 } else { files.len() };
    let file = files.iter().take(own).map(Path::new).find(|f| f.exists());
    Some(file.unwrap_or(Path::new("-")).to_owned())
}

/// Pretends to find and download a newer version.
pub fn update(step: &mut dyn FnMut(&str, f32)) {
    thread::sleep(Duration::from_secs(2));
    for i in 0..=20 {
        thread::sleep(Duration::from_millis(150));
        step("9.9.9", i as f32 / 20.0);
    }
}

/// This exe, padded with zeros to a believable size.
fn installer(to: &Path, megabytes: u64) -> io::Result<files::Record> {
    fs::create_dir_all(to.parent().unwrap())?;
    fs::copy(env::current_exe()?, to)?;
    let file = fs::OpenOptions::new().write(true).open(to)?;
    let size = file.metadata()?.len().max(megabytes << 20);
    file.set_len(size)?;
    drop(file);
    let (sha256, size) = files::hash(files::lock(to)?, None, &mut |_| true)?;
    Ok(files::Record { path: to.file_name().unwrap().to_string_lossy().into_owned(), size, sha256 })
}

/// A zip with pretend programs, each in a folder of its own name or not.
fn zipped(to: &Path, programs: &[&str]) -> io::Result<files::Record> {
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
    fs::create_dir_all(to.parent().unwrap())?;
    let exe = fs::read(env::current_exe()?)?;
    let mut zip = ZipWriter::new(io::BufWriter::new(fs::File::create(to)?));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).compression_level(Some(1));
    for name in programs {
        zip.start_file(*name, options)?;
        zip.write_all(&exe)?;
    }
    zip.start_file("Read me.txt", options)?;
    zip.write_all(b"Only here to try the app with.")?;
    zip.finish()?.flush()?;
    let (sha256, size) = files::hash(files::lock(to)?, None, &mut |_| true)?;
    Ok(files::Record { path: to.file_name().unwrap().to_string_lossy().into_owned(), size, sha256 })
}

/// A picture of hills under a sky of these colours, as large as a usual screen.
pub fn scenery(to: &Path, sky: [u8; 3], ground: [u8; 3]) -> io::Result<()> {
    const SIZE: (u32, u32) = (1920, 1080);
    fs::create_dir_all(to.parent().unwrap())?;
    let mut rows = Vec::with_capacity((SIZE.0 * SIZE.1 * 3) as usize);
    for y in 0..SIZE.1 {
        let down = y as f32 / SIZE.1 as f32;
        for x in 0..SIZE.0 {
            let across = x as f32 / SIZE.0 as f32;
            // Three rows of hills, each darker than the one behind it.
            let hill = |n: f32| 0.48 + 0.15 * n + 0.07 * ((across * (4.0 + 2.0 * n) + n * 1.7).sin() + 0.4 * (across * 13.0 + n * 3.1).sin());
            let before = [0.0, 1.0, 2.0].into_iter().filter(|n| down > hill(*n)).count();
            let (colour, light) = if before == 0 { (sky, 0.55 + 0.75 * down) } else { (ground, 1.15 - 0.27 * before as f32) };
            rows.extend(colour.map(|c| (c as f32 * light).min(255.0) as u8));
        }
    }
    let mut png = png::Encoder::new(io::BufWriter::new(fs::File::create(to)?), SIZE.0, SIZE.1);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    png.set_compression(png::Compression::Fast);
    png.write_header().and_then(|mut w| w.write_image_data(&rows)).map_err(io::Error::other)
}

/// Logs of runs that never were, `ago` days back.
fn old_logs(folders: &Folders) -> io::Result<()> {
    let today = logs::day(&win::now().0).unwrap_or_default();
    let runs = [
        (2, "RAHIM-LAPTOP", "Google Chrome: ok, 0:41\r\n7-Zip: ok, 0:06\r\nVLC media player: ok, 0:19\r\nShop details: left on this PC\r\n"),
        (9, "DESKTOP-4F7KQ2", "Google Chrome: ok, 0:38\r\nAdobe Reader: FAILED\r\n    The installer failed\r\n    Why: It ran into a serious error.\r\n    Fix: Restart the PC and try again.\r\n    Exit code: 1603\r\n"),
        (24, "OFFICE-PC-3", "LibreOffice: ok, 1:52\r\nDiscord: NOT CONFIRMED, 0:09\r\n    No app by this name showed up in Windows' list.\r\n"),
        (35, "DESKTOP-9ABT1", "7-Zip: ok, 0:05\r\nNotepad++: ok, 0:08\r\n"),
        (61, "KARIM-PC", "Google Chrome: cancelled before it started\r\n"),
        (140, "DESKTOP-77XZ0", "Google Chrome: ok, 0:55\r\nZoom: FAILED\r\n    Stopped\r\n"),
    ];
    fs::create_dir_all(folders.logs())?;
    for (i, (ago, pc, text)) in runs.into_iter().enumerate() {
        let date = logs::date(today - ago);
        fs::write(folders.logs().join(format!("{pc} {date} 1{i}-24-0{i}.txt")), format!("{pc}, {}\r\n\r\n{text}", when::both(&date, &format!("1{i}-24"))))?;
    }
    Ok(())
}

/// A flash drive that was synced with the pretend PC, and has been to some customers since.
fn flash_drive(ours: &Folders, saved_there: Saved) -> io::Result<()> {
    let theirs = Folders { root: place().join("flash drive\\PM Installer"), work: ours.work.clone() };
    // Skype was on both. Nobody needs it any more.
    let skype = App { id: "skype".into(), name: "Skype".into(), kind: Kind::Inno, args: "ok 3 Skype".into(), silent: true, files: vec![installer(&ours.app("skype").join("Skype setup.exe"), 21)?], file: "Skype setup.exe".into(), ..App::default() };
    let mut book = Book::load(ours).0;
    book.apps.push(skype);
    book.save(ours)?;
    for path in files::list(&ours.root)? {
        let (from, to) = (ours.root.join(&path), theirs.root.join(&path));
        fs::create_dir_all(to.parent().unwrap())?;
        // Quicker than a copy, and nothing ever writes into these files.
        if path.extension().is_none_or(|e| e == "toml" || e == "txt") || fs::hard_link(&from, &to).is_err() {
            fs::copy(from, to)?;
        }
    }
    installer(&theirs.root.join("PMInstaller.exe"), 0)?;
    // Everything is the same, and this writes it down.
    let _ = sync::look(ours, &book, &theirs.root, None);

    let mut there = book.clone();
    let edit = |book: &mut Book, id: &str, change: &dyn Fn(&mut App)| book.apps.iter_mut().filter(|a| a.id == id).for_each(change);
    book.apps.retain(|a| a.id != "skype");
    fs::remove_dir_all(ours.app("skype"))?;
    book.apps.push(App { id: "greenshot".into(), name: "Greenshot".into(), kind: Kind::Inno, args: "ok 3 Greenshot".into(), silent: true, presets: vec!["Office".into()], files: vec![installer(&ours.app("greenshot").join("Greenshot setup.exe"), 26)?], file: "Greenshot setup.exe".into(), ..App::default() });
    edit(&mut book, "notepad", &|a| a.presets.push("Office".into()));
    edit(&mut book, "vlc-media-player", &|a| a.presets.push("Office".into()));
    edit(&mut there, "vlc-media-player", &|a| a.pin = false);
    let script = |book: &mut Book, script: &str| (book.commands[1].script, book.commands[1].sha256) = (script.into(), files::hash_text(script));
    script(&mut book, "Get-PSDrive -PSProvider FileSystem | Format-Table Name, Used, Free");
    script(&mut there, "Get-Volume | Format-Table DriveLetter, SizeRemaining, Size");
    there.shop.phone = "01800-000000".into();
    there.drivers.push(saved_there);
    for (id, usual) in [("google-chrome", 38), ("7-zip", 5), ("notepad", 8)] {
        edit(&mut there, id, &|a| a.usual = usual);
    }
    book.save(ours)?;
    there.save(&theirs)?;

    let today = logs::day(&win::now().0).unwrap_or_default();
    let mut rows = String::new();
    for (ago, pc, model, took) in [(4, "SALMA-PC", "HP 250 G8", 44), (3, "DESKTOP-K2PL9", "Lenovo IdeaPad 3", 52), (1, "FRONT-DESK", "Acer Aspire 5", 37)] {
        let date = logs::date(today - ago);
        fs::write(theirs.logs().join(format!("{pc} {date} 16-10-00.txt")), format!("{pc}, {}\r\n\r\nGoogle Chrome: ok, 0:{took}\r\n7-Zip: ok, 0:06\r\n", when::both(&date, "16-10")))?;
        for (name, kind, megabytes, took) in [("Google Chrome", "Installer", 40, took), ("7-Zip", "NSIS", 9, 6)] {
            rows += &format!("{date} 16:10,0.7.0,{model},Intel Core i3,4,8,SSD,Windows 11 build 26100,1.40,{name},{kind},no,no,{megabytes}.0,3.1,30.0,{took}.0,yes,installed,0,,,,60.0,{took}.0\r\n");
        }
    }
    stats::add(&theirs, &rows)?;
    // The oldest log was deleted here.
    let oldest = logs::list(ours, false).pop();
    oldest.map_or(Ok(()), |log| fs::remove_file(log.file))
}

/// What's in the pretend laptop, with a fresh Windows on it. Nobody knows the last one.
pub fn laptop() -> Vec<Device> {
    let device = |ids: &[&str], said: &str| Device { id: format!("{}\\3&11583659&0", ids[0]), ids: ids.iter().map(|s| (*s).to_owned()).collect(), own: 1, said: said.into(), problem: 28, ..Device::default() };
    let pci = |vendor: &str, number: &str, class: &str, said: &str| {
        let id = format!("PCI\\VEN_{vendor}&DEV_{number}");
        device(&[&format!("{id}&SUBSYS_0A2E1028&REV_20"), &id, &format!("{id}&CC_{class}")], said)
    };
    let known = |d: Device, said: &str, inf: &str, problem: u32| Device { said: said.into(), inf: inf.into(), problem, ..d };
    vec![
        pci("8086", "A0F0", "0280", "Network Controller"),
        pci("8086", "15FC", "0200", "Ethernet Controller"),
        Device { service: "BasicDisplay".into(), ..known(pci("8086", "9A49", "0300", ""), "Microsoft Basic Display Adapter", "display.inf", 0) },
        device(&["HDAUDIO\\FUNC_01&VEN_10EC&DEV_0236&SUBSYS_10280A2E", "HDAUDIO\\FUNC_01&VEN_10EC&DEV_0236"], "Audio Device"),
        device(&["USB\\VID_0A5C&PID_5843", "USB\\CLASS_FF"], "58200"),
        pci("8086", "A0EF", "1180", "PCI Data Acquisition and Signal Processing Controller"),
        known(device(&["USB\\VID_0BDA&PID_5520", "USB\\CLASS_0E"], ""), "Integrated Webcam", "usbvideo.inf", 43),
        pci("1234", "0001", "1300", "PCI Device"),
    ]
}

/// Saves the drivers of two pretend laptops. The second one goes to the flash drive, where it was
/// plugged in. The first got a fresh Windows since, and is what this PC pretends to be.
fn laptops(ours: &Folders, theirs: &Folders, pc: &Path) -> io::Result<[Saved; 3]> {
    let put = |laptop: &Path, folder: &str, class: &str, by: (&str, &str, &str), id: &str, megabytes: usize| {
        let dir = laptop.join("DriverStore").join(folder);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(format!("{}.inf", folder.split('_').next().unwrap_or_default())), inf::sample(class, by.0, by.1, by.2, &[id]))?;
        fs::write(dir.join("dummy.cat"), "Only here to try the app with.")?;
        // Something that can't be packed any smaller, like most of what's in a driver.
        let mut seed = 2_463_534_242u32;
        let noise = std::iter::repeat_with(|| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        });
        fs::write(dir.join("dummy.sys"), noise.take(megabytes << 20).collect::<Vec<u8>>())
    };
    let what = |t: crate::trouble::Trouble| io::Error::other(t.text());
    let base = place().join("laptops");
    let one = base.join("one");
    put(&one, "netwtw08_amd64_1", "Net", ("Intel", "3/7/2024", "23.40.0.4"), "PCI\\VEN_8086&DEV_A0F0", 6)?;
    put(&one, "e1d_amd64_2", "Net", ("Intel", "1/9/2024", "12.19.2.60"), "PCI\\VEN_8086&DEV_15FC", 2)?;
    put(&one, "iigd_amd64_3", "Display", ("Intel", "2/20/2024", "31.0.101.5333"), "PCI\\VEN_8086&DEV_9A49", 24)?;
    put(&one, "hdxdell_amd64_4", "Media", ("Realtek", "10/3/2023", "6.0.9581.1"), "HDAUDIO\\FUNC_01&VEN_10EC&DEV_0236", 9)?;
    let (name, model) = ("Dell Latitude 5420".to_owned(), "dell inc.|latitude 5420".to_owned());
    let mut now = Pretend { name, model, slow: 700, devices: laptop(), ..Pretend::default() };
    now.online = [["USB\\VID_0A5C", "Dell ControlVault", ""], ["PCI\\VEN_8086&DEV_A0EF", "Intel Integrated Sensor", "0x80240016"]].map(|o| o.map(str::to_owned)).to_vec();
    now.write(&one)?;
    let dell = drivers::save(&Here(Some(one)), &[], ours, &mut |_, _| true).map_err(what)?;
    now.write(pc)?;

    let two = base.join("two");
    put(&two, "mtkwl6_amd64_1", "Net", ("MediaTek", "4/4/2024", "3.3.0.908"), "PCI\\VEN_14C3&DEV_7961", 5)?;
    put(&two, "u0398_amd64_2", "Display", ("AMD", "2/2/2024", "31.0.21921.1000"), "PCI\\VEN_1002&DEV_15E7", 21)?;
    let device = |id: &str| Device { id: id.into(), ids: vec![id.into()], own: 1, problem: 28, ..Device::default() };
    Pretend { name: "HP 250 G9".into(), model: "hp|hp 250 g9".into(), devices: vec![device("PCI\\VEN_14C3&DEV_7961"), device("PCI\\VEN_1002&DEV_15E7")], ..Pretend::default() }.write(&two)?;
    let hp = drivers::save(&Here(Some(two)), std::slice::from_ref(&dell), theirs, &mut |_, _| true).map_err(what)?;

    // To add by hand: one with a driver, and one that only has a setup program.
    let lan = base.join("lan");
    put(&lan, "rt640x64_amd64_1", "Net", ("Realtek", "6/6/2024", "10.72.524.2024"), "PCI\\VEN_10EC&DEV_8168", 1)?;
    let lan = lan.join("DriverStore\\rt640x64_amd64_1");
    let mut zip = zip::ZipWriter::new(fs::File::create(downloads().join("Realtek LAN drivers.zip"))?);
    for name in ["rt640x64.inf", "dummy.cat", "dummy.sys"] {
        zip.start_file(format!("WIN10/{name}"), zip::write::SimpleFileOptions::default())?;
        zip.write_all(&fs::read(lan.join(name))?)?;
    }
    zip.finish()?;
    let intel = drivers::add(&lan.join("rt640x64.inf"), std::slice::from_ref(&dell), ours, &mut |_, _| true).map_err(what)?;
    Ok([dell, Saved { name: "Realtek LAN".into(), ..intel }, hp])
}

/// What the pretend PC came with: apps from the Store, one of which won't go, and an antivirus.
fn bloated(pc: &Path) -> io::Result<()> {
    let names = |all: &[&str]| all.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    let user = [
        "Microsoft.WindowsStore",
        "Microsoft.WindowsCalculator",
        "Microsoft.549981C3F5F10",
        "Microsoft.BingWeather",
        "Microsoft.GetHelp",
        "Microsoft.Getstarted",
        "Microsoft.Microsoft3DViewer",
        "Microsoft.MicrosoftOfficeHub",
        "Microsoft.MicrosoftSolitaireCollection",
        "Microsoft.MixedReality.Portal",
        "Microsoft.People",
        "Microsoft.SkypeApp",
        "Microsoft.windowscommunicationsapps",
        "Microsoft.WindowsFeedbackHub",
        "Microsoft.WindowsMaps",
        "Microsoft.XboxApp",
        "Microsoft.XboxIdentityProvider",
        "Microsoft.YourPhone",
        "Microsoft.ZuneVideo",
        "RealtekSemiconductorCorp.RealtekAudioControl",
        "SpotifyAB.SpotifyMusic",
        "king.com.CandyCrushSaga",
        "AD2F1837.HPJumpStarts",
    ];
    let stuck = [["Microsoft.People", "Deployment failed with HRESULT: 0x80073CFA, Removal failed. Please contact your software vendor."]].map(|s| s.map(str::to_owned)).to_vec();
    bloat::Pretend { slow: 900, user: names(&user), new: names(&["Microsoft.WindowsStore", "Microsoft.BingWeather", "MicrosoftTeams"]), stuck }.write(pc)?;
    let file = pc.join("Program Files\\Trial antivirus\\Trial antivirus setup.exe");
    installer(&file, 12)?;
    const NAME: &str = "McAfee LiveSafe";
    register(NAME);
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!("{KEY}\\{NAME}"))?;
    key.set_value("UninstallString", &format!("\"{}\" remove 1 {NAME}", file.display()))
}

/// Builds the pretend drive and points the app at it.
pub fn set_up() -> io::Result<()> {
    ON.store(true, Ordering::Relaxed);
    clear();
    let folders = Folders { root: place().join("drive"), work: place().join("this PC\\work") };
    let main = place().join("main PC");

    let lines: [(&str, Kind, &str, u64, &[&str]); 11] = [
        ("Google Chrome", Kind::Unknown, "ok 6 Google Chrome", 40, &["Home", "Office"]),
        ("7-Zip", Kind::Nsis, "ok 3 7-Zip 24.08 (x64)", 9, &["Home", "Office"]),
        ("VLC media player", Kind::Nsis, "ok 4 VLC media player", 20, &["Home"]),
        ("Notepad++", Kind::Nsis, "ok 5 Notepad++ (64-bit x64)", 11, &["Home"]),
        ("AnyDesk (own window)", Kind::Unknown, "", 10, &["Home"]),
        ("LibreOffice (a pin fails once)", Kind::Unknown, "busy 8 LibreOffice 24.8", 60, &["Office"]),
        ("Visual C++ Runtime (needs restart)", Kind::Burn, "restart 3 Visual C++ Runtime", 14, &["Office"]),
        ("Adobe Reader (fails)", Kind::Unknown, "fail 3", 30, &["Problems"]),
        ("Discord (can't be confirmed)", Kind::Unknown, "quiet 2", 22, &["Problems"]),
        ("WinRAR (damaged file)", Kind::Unknown, "ok 2 WinRAR", 9, &["Problems"]),
        ("Zoom (gets stuck)", Kind::Nsis, "stuck", 18, &["Problems"]),
    ];
    let mut apps = Vec::new();
    for (name, kind, args, megabytes, presets) in lines {
        let plain = name.split(" (").next().unwrap();
        let id = new_id(plain, [].into_iter());
        let file = format!("{plain} setup.exe");
        let record = installer(&folders.app(&id).join(&file), megabytes)?;
        if name.contains("damaged") {
            // The main PC still has a good one, to copy back.
            files::copy(&folders.app(&id).join(&file), &main.join("apps").join(&id).join(&file), &mut |_| true)?;
            let mut damaged = fs::OpenOptions::new().write(true).open(folders.app(&id).join(&file))?;
            damaged.seek(io::SeekFrom::End(-8))?;
            damaged.write_all(b"damaged!")?;
        }
        let presets = presets.iter().map(|p| p.to_string()).collect();
        let pin = ["Google Chrome", "VLC media player", "LibreOffice"].contains(&plain);
        let license_blocks = plain == "AnyDesk";
        let license = if license_blocks { "DEMO-1234-5678-ABCD" } else { "" }.into();
        apps.push(App { id, name: name.into(), file, kind, args: args.into(), silent: !args.is_empty(), pin, license, license_blocks, presets, files: vec![record], ..App::default() });
    }
    for (name, file, inside, args) in [("IrfanView (in a zip)", "IrfanView.zip", "IrfanView setup.exe", "ok 4 IrfanView 4.70 (64-bit)"), ("Rufus (portable)", "Rufus.zip", "Rufus 4.6\\Rufus portable.exe", "")] {
        let id = new_id(name.split(" (").next().unwrap(), [].into_iter());
        let record = zipped(&folders.app(&id).join(file), &[&inside.replace('\\', "/")])?;
        let portable = args.is_empty();
        apps.push(App { id, name: name.into(), file: file.into(), inside: inside.into(), portable, args: args.into(), silent: !portable, presets: vec!["Home".into()], files: vec![record], ..App::default() });
    }
    projects(&mut apps)?;
    starters()?;
    let command = |name: &str, script: &str, presets: &[&str]| Command {
        id: new_id(name, [].into_iter()),
        name: name.into(),
        script: script.into(),
        presets: presets.iter().map(|p| p.to_string()).collect(),
        sha256: files::hash_text(script),
        ..Command::default()
    };
    let shop = Shop {
        name: "Your shop".into(),
        phone: "01700-000000".into(),
        website: "example.com".into(),
        address: "12 Example Road".into(),
        hours: "10 to 8, closed on Fridays".into(),
        ..Shop::default()
    };
    let window = "# It waits for a moment, like one that downloads something first.\nStart-Sleep 3\nStart-Process cmd -ArgumentList '/c title Demo & echo Leave this open as long as you like. The clock stands still. & pause' -Wait";
    let commands = vec![
        command("Show the Windows version", "(Get-CimInstance Win32_OperatingSystem).Caption", &["Home", "Office"]),
        command("Show free disk space", "Get-PSDrive C | Format-List Used, Free", &[]),
        command("Opens its own window", window, &[]),
        command("Command that fails", "Get-Item 'C:\\no such file'", &["Problems"]),
    ];
    let mark = |name: &str, address: &str, folder: &str| Bookmark { name: name.into(), address: address.into(), folder: folder.into() };
    let bookmarks = vec![
        mark("Your shop", "https://example.com/", ""),
        mark("Gmail", "https://mail.google.com/", ""),
        mark("YouTube", "https://www.youtube.com/", ""),
        mark("Google Docs", "https://docs.google.com/", "Office"),
        mark("Google Drive", "https://drive.google.com/", "Office"),
    ];
    fs::write(folders.root.join(bookmarks::FILE), bookmarks::html(&bookmarks))?;
    let site = |name: &str, address: &str, picture: &str| {
        let site = Website { id: new_id(name, [].into_iter()), name: name.into(), address: address.into() };
        site.keep(&fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("branding\\ico").join(picture))?, &folders)?;
        Ok::<Website, io::Error>(site)
    };
    let websites = vec![site("Your shop", "https://example.com/", "pm-installer-round.ico")?, site("Warranty check", "https://example.com/warranty", "pm-installer-done.ico")?];
    let pictures = [("Blue hills.png", [96, 150, 214], [52, 96, 92]), ("Blue night.png", [28, 40, 84], [20, 34, 48]), ("Red evening.png", [214, 112, 84], [92, 44, 52]), ("Green morning.png", [170, 206, 190], [58, 116, 70])];
    for (name, sky, ground) in pictures {
        scenery(&downloads().join(name), sky, ground)?;
    }
    fs::write(downloads().join("Not really a picture.jpg"), "Only here to try the app with.")?;
    let pair = Pair { pictures: [0, 1].map(|i: usize| Some(downloads().join(pictures[i].0))), ..Pair::default() };
    let wallpapers = walls::keep(&[pair], &[], &folders).map_err(|t| io::Error::other(t.what))?;
    let settings = Settings { main_folder: main.to_string_lossy().into_owned(), password: "1234".into(), ..Settings::default() };
    let mut book = Book { settings, shop, apps, commands, bookmarks, websites, wallpapers, drivers: Vec::new() };
    starter::stock(&mut book);
    book.save(&folders)?;
    fs::write(downloads().join("Bookmarks to import.html"), bookmarks::html(&[mark("YouTube", "https://www.youtube.com/", ""), mark("Wikipedia", "https://www.wikipedia.org/", ""), mark("Speed test", "https://fast.com/", "Tools")]))?;
    // The pretend PC comes with Edge. Its owner saved a bookmark in Brave, and pinned something.
    // Firefox's installer has been at work, but nobody opened it.
    let pc = place().join("this PC");
    for browser in ["Edge", "Brave"] {
        fs::create_dir_all(pc.join("Program Files").join(browser))?;
    }
    let home = pc.join("Users\\Owner\\AppData");
    profiles::chromium_add(Browser::Brave, &home.join("Local\\BraveSoftware\\Brave-Browser\\User Data\\Default"), &[mark("Wikipedia", "https://www.wikipedia.org/", "")])?;
    fs::create_dir_all(home.join("Roaming\\Mozilla\\Firefox"))?;
    fs::write(home.join("Roaming\\Mozilla\\Firefox\\profiles.ini"), "[BackgroundTasksProfiles]\nMozillaBackgroundTask-308046B0AF4A39CB-defaultagent=ab.MozillaBackgroundTask\n")?;
    fs::write(pc.join("taskbar.txt"), "File Explorer.lnk|Microsoft.Windows.Explorer|w|\nMicrosoft Edge.lnk|MSEdge|w|\n|Microsoft.WindowsStore_8wekyb3d8bbwe!App|w|\nCalculator.lnk||p|\n")?;
    // Its clock is as wrong as one on a real shop PC was.
    fs::write(pc.join("clock.txt"), "50400")?;
    installer(&downloads().join("Paint Tool setup.exe"), 12)?;
    zipped(&downloads().join("Sketch pad.zip"), &["Sketch pad/Sketch pad portable.exe", "Sketch pad/tools/Converter portable.exe"])?;
    old_logs(&folders)?;
    let theirs = Folders { root: place().join("flash drive\\PM Installer"), work: folders.work.clone() };
    let [dell, lan, hp] = laptops(&folders, &theirs, &pc)?;
    book.drivers = vec![dell, lan];
    book.save(&folders)?;
    flash_drive(&folders, hp)?;
    register("VLC media player");
    unsafe {
        env::set_var("PM_INSTALLER_ROOT", &folders.root);
        env::set_var("PM_INSTALLER_WORK", &folders.work);
        env::set_var("PM_INSTALLER_FLASH", place().join("flash drive"));
        env::set_var("PM_INSTALLER_UNINSTALL_KEY", KEY);
        env::set_var("PM_INSTALLER_PC", place().join("this PC"));
    }
    bloated(&pc)?;
    speed::furnish(&Places::pretend(&pc, &format!("{KEY} PC")))
}

/// Deletes everything the demo made.
pub fn clear() {
    for dir in ["drive", "flash drive", "main PC", "downloads", "downloads newer", "this PC", "laptops"] {
        let _ = fs::remove_dir_all(place().join(dir));
    }
    let _ = fs::remove_file(place().join("excluded"));
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(KEY);
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(format!("{KEY} PC"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashSet, sync::atomic::AtomicBool};

    /// The dummy data does what it's there to show. By itself, since other tests don't expect a demo.
    #[test]
    #[ignore = "has to run alone"]
    fn the_pretend_laptop_gets_its_drivers() {
        set_up().unwrap();
        let folders = Folders { root: place().join("drive"), work: place().join("this PC\\work") };
        let (book, trouble) = Book::load(&folders);
        assert!(trouble.is_none() && book.drivers.len() == 2);
        let here = Here(Some(place().join("this PC")));
        let (packs, bad) = drivers::packs(&book.drivers, &folders);
        assert!(bad.is_empty());
        let found = drivers::look(&here, &packs, &HashSet::new());
        assert_eq!((found.missing.len(), found.back, found.connected, found.missing.iter().filter(|m| m.saved).count()), (8, 4, false, 4));
        let go = || drivers::online(&here, &folders.work, &AtomicBool::new(false), &mut |_, _| {});
        assert!(go().is_err(), "it's offline until its Wi-Fi works");
        let came = drivers::put_back(&here, &packs, &folders, &mut |_, _| true);
        assert_eq!((came.added, came.restart, came.troubles.len()), (4, true, 0));
        let came = go().unwrap();
        assert_eq!((came.added, came.troubles.len(), came.without.len()), (1, 1, 2));
        assert_eq!(drivers::look(&here, &packs, &HashSet::new()).missing.len(), 3);
        let lan = drivers::add(&downloads().join("Realtek LAN drivers.zip"), &book.drivers, &folders, &mut |_, _| true).unwrap();
        assert_eq!((lan.name.as_str(), lan.count), ("Realtek LAN drivers", 1));
        let crate::sync::Look::Plan(plan) = crate::sync::look(&folders, &book, &place().join("flash drive\\PM Installer"), None).unwrap() else { panic!("nothing newer is on it") };
        assert!(plan.items.iter().any(|i| i.name == "HP 250 G9" && i.trouble().is_none()));
        clear();
        let _ = fs::remove_dir(place());
    }
}
