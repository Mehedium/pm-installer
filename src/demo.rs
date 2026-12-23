//! Development only: a pretend drive full of pretend installers, for trying the app safely.
//!
//! Nothing real is installed, restarted or excluded. The installers are copies of this exe that
//! wait a little and add a name to a registry key of their own. Everything is deleted on exit.

use crate::{
    book::{App, Book, Command, Folders, Settings, new_id},
    files,
    installer::Kind,
    logs,
    shop::Shop,
    win,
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

/// Stands in for Windows' list of installed apps.
const KEY: &str = "Software\\PM Installer demo";
static ON: AtomicBool = AtomicBool::new(false);

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

fn place() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target\\demo")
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
/// Its arguments are what to do, for how many seconds, and the name to add.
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
    let name = if args.len() > 2 { args[2..].join(" ") } else { own_name };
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
        _ => {}
    }
    register(&name);
    exit(if what == "restart" { 3010 } else { 0 })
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
        fs::write(folders.logs().join(format!("{pc} {date} 1{i}-24-0{i}.txt")), format!("{pc}, {date} 1{i}:24:0{i}\r\n\r\n{text}"))?;
    }
    Ok(())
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
        ("LibreOffice", Kind::Unknown, "ok 8 LibreOffice 24.8", 60, &["Office"]),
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
        apps.push(App { id, name: name.into(), file, kind, args: args.into(), silent: !args.is_empty(), presets, files: vec![record], ..App::default() });
    }
    for (name, file, inside, args) in [("IrfanView (in a zip)", "IrfanView.zip", "IrfanView setup.exe", "ok 4 IrfanView 4.70 (64-bit)"), ("Rufus (portable)", "Rufus.zip", "Rufus 4.6\\Rufus portable.exe", "")] {
        let id = new_id(name.split(" (").next().unwrap(), [].into_iter());
        let record = zipped(&folders.app(&id).join(file), &[&inside.replace('\\', "/")])?;
        let portable = args.is_empty();
        apps.push(App { id, name: name.into(), file: file.into(), inside: inside.into(), portable, args: args.into(), silent: !portable, presets: vec!["Home".into()], files: vec![record], ..App::default() });
    }
    let command = |name: &str, script: &str, presets: &[&str]| Command {
        id: new_id(name, [].into_iter()),
        name: name.into(),
        script: script.into(),
        presets: presets.iter().map(|p| p.to_string()).collect(),
        sha256: files::hash_text(script),
        usual: 0,
    };
    let shop = Shop {
        name: "Your shop".into(),
        phone: "01700-000000".into(),
        website: "example.com".into(),
        address: "12 Example Road".into(),
        hours: "10 to 8, closed on Fridays".into(),
        ..Shop::default()
    };
    let commands = vec![
        command("Show the Windows version", "(Get-CimInstance Win32_OperatingSystem).Caption", &["Home", "Office"]),
        command("Show free disk space", "Get-PSDrive C | Format-List Used, Free", &[]),
        command("Command that fails", "Get-Item 'C:\\no such file'", &["Problems"]),
    ];
    Book { settings: Settings { main_folder: main.to_string_lossy().into_owned(), ..Settings::default() }, shop, apps, commands }.save(&folders)?;
    installer(&downloads().join("Paint Tool setup.exe"), 12)?;
    zipped(&downloads().join("Sketch pad.zip"), &["Sketch pad/Sketch pad portable.exe", "Sketch pad/tools/Converter portable.exe"])?;
    old_logs(&folders)?;
    register("VLC media player");
    unsafe {
        env::set_var("PM_INSTALLER_ROOT", &folders.root);
        env::set_var("PM_INSTALLER_WORK", &folders.work);
        env::set_var("PM_INSTALLER_UNINSTALL_KEY", KEY);
        env::set_var("PM_INSTALLER_PC", place().join("this PC"));
    }
    Ok(())
}

/// Deletes everything the demo made.
pub fn clear() {
    for dir in ["drive", "main PC", "downloads", "this PC"] {
        let _ = fs::remove_dir_all(place().join(dir));
    }
    let _ = fs::remove_file(place().join("excluded"));
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(KEY);
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(format!("{KEY} PC"));
}
