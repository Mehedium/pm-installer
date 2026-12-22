//! Development only: a pretend drive full of pretend installers, for trying the app safely.
//!
//! Nothing real is installed, restarted or excluded. The installers are copies of this exe that
//! wait a little and add a name to a registry key of their own. Everything is deleted on exit.

use crate::{
    book::{App, Book, Command, Folders, Settings, new_id},
    files,
    installer::Kind,
    shop::Shop,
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

/// A copy of this exe called "... setup.exe" is one of the pretend installers.
/// Its arguments are what to do, for how many seconds, and the name to add.
pub fn act_as_installer() {
    let exe = env::current_exe().unwrap_or_default();
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy().into_owned();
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
        apps.push(App { id, name: name.into(), file, kind, args: args.into(), silent: !args.is_empty(), from_drive: false, presets, listed_as: String::new(), usual: 0, files: vec![record] });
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
