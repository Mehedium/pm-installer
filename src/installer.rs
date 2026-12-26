//! What kind of installer a file is, how to run it silently, and what its exit code means.

use crate::{
    trouble::{Trouble, exit_code},
    win,
};
use serde::{Deserialize, Serialize};
use std::{fs::{self, File}, io::Read, path::{Path, PathBuf}};
use winreg::{HKEY, RegKey, enums::*};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Inno,
    Nsis,
    Msi,
    Burn,
    InstallShield,
    Squirrel,
    Msix,
    Script,
    #[default]
    Unknown,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Inno => "Inno Setup",
            Kind::Nsis => "NSIS",
            Kind::Msi => "MSI",
            Kind::Burn => "WiX bundle",
            Kind::InstallShield => "InstallShield",
            Kind::Squirrel => "Squirrel",
            Kind::Msix => "MSIX",
            Kind::Script => "Batch file",
            Kind::Unknown => "Unknown type",
        }
    }

    /// Known not to use Windows Installer inside, so it can run beside other installs.
    pub fn runs_beside_others(self) -> bool {
        matches!(self, Kind::Inno | Kind::Nsis)
    }

    fn silent_args(self) -> &'static str {
        match self {
            Kind::Inno => "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-",
            Kind::Nsis => "/S",
            Kind::Msi => "/qn /norestart",
            Kind::Burn => "/quiet /norestart",
            Kind::InstallShield => "/s /v\"/qn /norestart\"",
            Kind::Squirrel => "--silent",
            Kind::Msix | Kind::Script | Kind::Unknown => "",
        }
    }
}

/// Reads the start of the file for the marks each installer maker leaves, and returns its kind,
/// its silent switches, and whether it can install without a window.
pub fn detect(path: &Path) -> std::io::Result<(Kind, String, bool)> {
    detect_among(path, || beside(path))
}

/// The same for a file that isn't in its own folder now. `beside` names the files that belong there.
pub fn detect_among(path: &Path, beside: impl FnOnce() -> Vec<String>) -> std::io::Result<(Kind, String, bool)> {
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let kind = match ext.as_str() {
        "msi" => Kind::Msi,
        "msix" | "appx" | "msixbundle" | "appxbundle" => Kind::Msix,
        "bat" | "cmd" => Kind::Script,
        _ => {
            let mut head = Vec::new();
            File::open(path)?.take(8 << 20).read_to_end(&mut head)?;
            sniff(&head)
        }
    };
    if kind == Kind::InstallShield
        && let Some(answered) = scripted(&beside())
    {
        return Ok((kind, format!("/s {WAIT}"), answered));
    }
    // Well-known installers whose type alone doesn't give away their switches.
    let known = match () {
        _ if name.starts_with("firefox") => Some("/S"),
        _ if name.starts_with("winrar") || name.starts_with("winrar-x64") => Some("/S"),
        _ if name.contains("chrome") && kind == Kind::Unknown => Some("/silent /install"),
        _ => None,
    };
    let args = known.unwrap_or(kind.silent_args()).to_owned();
    let silent = !args.is_empty() || matches!(kind, Kind::Msix | Kind::Script);
    Ok((kind, args, silent))
}

/// Keeps the first program of an older InstallShield setup open until the setup is over. Newer ones
/// do that anyway. It only counts in capitals.
const WAIT: &str = "/SMS";

/// The names of the files in the same folder.
fn beside(path: &Path) -> Vec<String> {
    fs::read_dir(path.parent().unwrap_or(path)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
}

/// Whether these files belong to an InstallShield setup that runs its own script, without an MSI
/// inside, and then whether the answers it needs to be silent are there. Without them it installs
/// nothing and still says that it worked.
fn scripted(files: &[String]) -> Option<bool> {
    let has = |name: &str| files.iter().any(|f| f.eq_ignore_ascii_case(name));
    let msi = files.iter().any(|f| f.to_lowercase().ends_with(".msi"));
    (!msi && ["setup.inx", "setup.ins", "data1.hdr"].into_iter().any(has)).then(|| has("setup.iss"))
}

/// The switches an app is started with. One that opens its own window gets none of the silent ones,
/// which stay on record in case it's set back.
pub fn switches<'a>(kind: Kind, file: &Path, silent: bool, args: &'a str) -> &'a str {
    match kind {
        _ if silent => args,
        Kind::InstallShield if scripted(&beside(file)).is_some() => WAIT,
        _ => "",
    }
}

fn sniff(head: &[u8]) -> Kind {
    let has = |mark: &str| {
        let plain = mark.as_bytes();
        let wide: Vec<u8> = mark.encode_utf16().flat_map(u16::to_le_bytes).collect();
        find(head, plain) || find(head, &wide)
    };
    if has(".wixburn") {
        Kind::Burn
    } else if has("JR.Inno.Setup") || has("Inno Setup Setup Data") {
        Kind::Inno
    } else if has("Nullsoft.NSIS") || has("NullsoftInst") {
        Kind::Nsis
    } else if has("SquirrelTemp") || has("SquirrelSetup") {
        Kind::Squirrel
    } else if has("InstallShield") {
        Kind::InstallShield
    } else {
        Kind::Unknown
    }
}

fn find(all: &[u8], part: &[u8]) -> bool {
    let first = part[0];
    let mut rest = all;
    while let Some(i) = rest.iter().position(|b| *b == first) {
        if rest[i..].starts_with(part) {
            return true;
        }
        rest = &rest[i + 1..];
    }
    false
}

/// The full command line for a file that is ready to install.
pub fn command_line(kind: Kind, file: &Path, args: &str) -> String {
    let file = file.display();
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let line = match kind {
        Kind::Msi => format!("\"{system}\\System32\\msiexec.exe\" /i \"{file}\" {args}"),
        Kind::Script => format!("\"{system}\\System32\\cmd.exe\" /d /s /c \"\"{file}\" {args}\""),
        _ => format!("\"{file}\" {args}"),
    };
    line.trim_end().to_owned()
}

/// Asks the installers that can to write down what goes wrong. The log says why an install
/// failed, where the exit code often can't.
pub fn log_switch(kind: Kind, args: &str, log: &Path) -> String {
    let args = args.to_lowercase();
    match kind {
        Kind::Msi if !args.contains("/l") => format!(" /lewmo! \"{}\"", log.display()),
        Kind::Inno if !args.contains("/log") => format!(" /LOG=\"{}\"", log.display()),
        _ => String::new(),
    }
}

/// The last lines of such a log.
pub fn log_end(log: &Path) -> String {
    let Ok(data) = fs::read(log) else { return String::new() };
    let text = match data.strip_prefix(b"\xff\xfe") {
        Some(wide) => String::from_utf16_lossy(&wide.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect::<Vec<_>>()),
        None => String::from_utf8_lossy(&data).into_owned(),
    };
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(12)..].join("\n")
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Good { restart: bool },
    /// Another install is running. Try again later.
    Busy,
    Bad(Trouble),
}

pub fn verdict(kind: Kind, code: u32) -> Verdict {
    match code {
        0 => Verdict::Good { restart: false },
        3010 | 1641 => Verdict::Good { restart: true },
        1618 => Verdict::Busy,
        _ => Verdict::Bad(exit_code(kind, code)),
    }
}

/// The names in Windows' list of installed apps.
pub fn installed() -> Vec<String> {
    #[cfg(feature = "dev")]
    if let Ok(path) = std::env::var("PM_INSTALLER_UNINSTALL_KEY") {
        return names(HKEY_CURRENT_USER, &path, 0);
    }
    const LIST: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    let mut all = names(HKEY_LOCAL_MACHINE, LIST, KEY_WOW64_64KEY);
    all.extend(names(HKEY_LOCAL_MACHINE, LIST, KEY_WOW64_32KEY));
    all.extend(names(HKEY_CURRENT_USER, LIST, 0));
    all
}

fn names(root: HKEY, path: &str, view: u32) -> Vec<String> {
    let Ok(list) = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | view) else { return Vec::new() };
    list.enum_keys()
        .flatten()
        .filter_map(|key| list.open_subkey_with_flags(key, KEY_READ | view).ok()?.get_value::<String, _>("DisplayName").ok())
        .filter(|name| !name.trim().is_empty())
        .collect()
}

/// An app on Windows' list that says how to remove it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub name: String,
    /// The command that removes it.
    pub line: String,
    /// Its own place on the list, and whether that belongs to one user only.
    path: String,
    user: bool,
    view: u32,
}

impl Listed {
    #[cfg(feature = "dev")]
    pub fn sample(name: &str) -> Listed {
        Listed { name: name.into(), line: String::new(), path: String::new(), user: true, view: 0 }
    }

    /// Whether it's still on the list.
    pub fn there(&self) -> bool {
        let root = if self.user { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE };
        RegKey::predef(root).open_subkey_with_flags(&self.path, KEY_READ | self.view).is_ok_and(|key| !text(&key, "DisplayName").is_empty())
    }
}

/// Everything on Windows' list that can be removed by a command, or on the list that stands in
/// for it.
pub fn removable(pretend: Option<&str>) -> Vec<Listed> {
    const LIST: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    let lists = match pretend {
        Some(list) => vec![(list, true, 0)],
        None => vec![(LIST, false, KEY_WOW64_64KEY), (LIST, false, KEY_WOW64_32KEY), (LIST, true, 0)],
    };
    let mut all = Vec::new();
    for (path, user, view) in lists {
        let root = if user { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE };
        let Ok(list) = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | view) else { continue };
        for id in list.enum_keys().flatten() {
            let Ok(key) = list.open_subkey_with_flags(&id, KEY_READ | view) else { continue };
            let line = [text(&key, "UninstallString"), text(&key, "QuietUninstallString")].into_iter().find(|l| !l.is_empty());
            let (name, part) = (text(&key, "DisplayName"), key.get_value::<u32, _>("SystemComponent").is_ok_and(|v| v == 1));
            if let Some(line) = line.filter(|_| !name.is_empty() && !part) {
                all.push(Listed { name, line, path: format!("{path}\\{id}"), user, view });
            }
        }
    }
    all
}

/// Where Windows says an app went, and its version. Empty for what it doesn't say.
pub fn place(name: &str, listed_as: &str) -> (String, String) {
    entry(name, listed_as).map(|key| (folder(&key), text(&key, "DisplayVersion"))).unwrap_or_default()
}

/// The program that opens an installed app, for one whose installer made no shortcut to it. None
/// if it isn't clear which one that is.
pub fn program(name: &str, listed_as: &str) -> Option<PathBuf> {
    let key = entry(name, listed_as)?;
    program_among([name, listed_as], &text(&key, "DisplayIcon"), &folder(&key))
}

/// `icon` is the line that says where the app's icon is, which often is in the program itself.
fn program_among(names: [&str; 2], icon: &str, folder: &str) -> Option<PathBuf> {
    /// Nobody opens these.
    const PARTS: [&str; 4] = ["runtime", "redistributable", "driver", "drivers"];
    /// In the names of programs that are for something else.
    const OTHER: [&str; 8] = ["unins", "setup", "install", "update", "crash", "helper", "repair", "report"];
    if names.iter().flat_map(|n| words(n)).any(|w| PARTS.contains(&w.as_str())) {
        return None;
    }
    let plain = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let names: Vec<String> = names.iter().map(|n| plain(&words(n).concat())).filter(|n| n.chars().count() >= 3).collect();
    let alike = |t: &str| {
        let t = plain(t);
        t.chars().count() >= 3 && names.iter().any(|n| n.starts_with(&t) || t.starts_with(n.as_str()))
    };
    let stem = |file: &Path| file.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let opens = |file: &PathBuf| {
        let own = stem(file);
        file.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && file.is_file() && !OTHER.iter().any(|o| own.contains(o)) && (alike(&own) || win::product_name(file).is_some_and(|n| alike(&n)))
    };
    if let Some(file) = folder_in(icon).and(file_in(icon)).map(PathBuf::from).filter(opens) {
        return Some(file);
    }
    if folder.is_empty() {
        return None;
    }
    let all: Vec<PathBuf> = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(opens).collect();
    let named = all.iter().filter(|f| alike(&stem(f))).min_by_key(|f| stem(f).len());
    named.or(if all.len() == 1 { all.first() } else { None }).cloned()
}

/// What Windows' list of installed apps has on an app.
fn entry(name: &str, listed_as: &str) -> Option<RegKey> {
    #[cfg(feature = "dev")]
    if let Ok(path) = std::env::var("PM_INSTALLER_UNINSTALL_KEY") {
        return entry_in(HKEY_CURRENT_USER, &path, 0, name, listed_as);
    }
    const LIST: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, 0)]
        .into_iter()
        .find_map(|(root, view)| entry_in(root, LIST, view, name, listed_as))
}

fn entry_in(root: HKEY, path: &str, view: u32, name: &str, listed_as: &str) -> Option<RegKey> {
    let list = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | view).ok()?;
    list.enum_keys().flatten().filter_map(|key| list.open_subkey_with_flags(key, KEY_READ | view).ok()).find(|key| is_installed(&[text(key, "DisplayName")], name, listed_as))
}

fn text(key: &RegKey, value: &str) -> String {
    key.get_value::<String, _>(value).unwrap_or_default().trim().to_owned()
}

fn folder(key: &RegKey) -> String {
    let given = text(key, "InstallLocation").trim_matches('"').trim_end_matches('\\').to_owned();
    if !given.is_empty() {
        return given;
    }
    // Many only give away their folder through their icon or their uninstaller.
    ["DisplayIcon", "UninstallString"].iter().find_map(|value| folder_in(&text(key, value))).unwrap_or_default()
}

/// The file a line starts with, such as `"C:\App\uninstall.exe" /S`.
pub fn file_in(line: &str) -> Option<&str> {
    match line.strip_prefix('"') {
        Some(rest) => rest.split('"').next(),
        None => line.get(..line.to_lowercase().find(".exe").map_or(line.rfind(',').unwrap_or(line.len()), |i| i + 4)),
    }
}

fn folder_in(line: &str) -> Option<String> {
    let (folder, _) = file_in(line)?.rsplit_once('\\')?;
    // Windows Installer keeps icons and its own program in these.
    let lower = folder.to_lowercase();
    (!lower.contains("\\windows\\installer") && !lower.ends_with("\\system32") && !lower.contains("\\package cache")).then(|| folder.to_owned())
}

/// Whether `installed` holds this app. Version numbers change, so only the name's words count.
pub fn is_installed(installed: &[String], name: &str, listed_as: &str) -> bool {
    let key = words(if listed_as.is_empty() { name } else { listed_as });
    !key.is_empty() && installed.iter().any(|entry| words(entry).starts_with(&key))
}

/// Of the apps that appeared during an install, the one that is it. A single newcomer with a
/// different name only counts when nothing else was installing (`alone`).
pub fn new_entry(before: &[String], after: &[String], name: &str, alone: bool) -> Option<String> {
    let fresh: Vec<&String> = after.iter().filter(|a| !before.contains(a)).collect();
    let first = words(name).into_iter().next()?;
    fresh.iter().find(|f| words(f).contains(&first)).or(if alone && fresh.len() == 1 { fresh.first() } else { None }).map(|s| (*s).clone())
}

/// Lowercase words, without version numbers or anything in brackets.
fn words(name: &str) -> Vec<String> {
    let mut depth = 0;
    let plain: String = name
        .chars()
        .filter(|c| {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => {
                    depth -= 1;
                    return false;
                }
                _ => {}
            }
            depth == 0
        })
        .collect();
    let version = |w: &str| w.trim_start_matches(['v', 'V']).chars().all(|c| c.is_ascii_digit() || c == '.') && w.chars().any(|c| c.is_ascii_digit());
    plain.split_whitespace().filter(|w| !version(w) && *w != "-").map(str::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_installers() {
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
        assert_eq!(sniff(b"MZ....JR.Inno.Setup...."), Kind::Inno);
        assert_eq!(sniff(&[b"MZxx".to_vec(), wide("Nullsoft.NSIS.exehead")].concat()), Kind::Nsis);
        assert_eq!(sniff(b"MZ .wixburn InstallShield"), Kind::Burn);
        assert_eq!(sniff(b"MZ nothing here"), Kind::Unknown);
        assert!(find(b"aab", b"ab") && !find(b"aa", b"ab"));
    }

    #[test]
    fn older_installshield_setups_need_answers_to_be_silent() {
        let dir = std::env::temp_dir().join(format!("pm installer shield-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("SETUP.EXE");
        let put = |name: &str| fs::write(dir.join(name), "x").unwrap();
        fs::write(&file, b"MZ InstallShield").unwrap();
        let msi = "/s /v\"/qn /norestart\"";
        assert_eq!(detect(&file).unwrap(), (Kind::InstallShield, msi.into(), true));
        assert_eq!(switches(Kind::InstallShield, &file, false, msi), "", "a window needs no switches");
        // The files beside Photoshop CS and Illustrator 10.
        for name in ["DATA1.CAB", "DATA1.HDR", "LAYOUT.BIN", "SETUP.INX", "setup.log"] {
            put(name);
        }
        assert_eq!(detect(&file).unwrap(), (Kind::InstallShield, "/s /SMS".into(), false));
        assert_eq!(switches(Kind::InstallShield, &file, false, msi), "/SMS");
        assert_eq!(switches(Kind::InstallShield, &file, true, msi), msi, "what someone typed stays");
        put("Setup.iss");
        assert_eq!(detect(&file).unwrap(), (Kind::InstallShield, "/s /SMS".into(), true));
        // One with a script and an MSI takes the MSI's switches.
        put("App.msi");
        assert_eq!(detect(&file).unwrap(), (Kind::InstallShield, msi.into(), true));
        assert_eq!(switches(Kind::Nsis, &file, false, "/S"), "");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn finds_the_folder_in_a_line() {
        let folder = |line: &str| folder_in(line).unwrap_or_default();
        assert_eq!(folder("\"C:\\Program Files\\7-Zip\\Uninstall.exe\" /S"), "C:\\Program Files\\7-Zip");
        assert_eq!(folder("C:\\Program Files\\VideoLAN\\VLC\\vlc.exe,0"), "C:\\Program Files\\VideoLAN\\VLC");
        assert_eq!(folder("C:\\Apps\\A B\\icon.ico,0"), "C:\\Apps\\A B");
        assert_eq!(folder("MsiExec.exe /X{1234}"), "");
        assert_eq!(folder("C:\\Windows\\Installer\\{12}\\app.exe"), "");
        assert_eq!(folder(""), "");
    }

    #[test]
    fn finds_the_program_of_an_app() {
        let dir = std::env::temp_dir().join(format!("pm installer program-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for name in ["Blue Notes.exe", "Blue Notes Viewer.exe", "Blue Notes Setup.exe", "bn.exe", "Blue Notes.ico"] {
            fs::write(dir.join(name), "x").unwrap();
        }
        let folder = dir.display().to_string();
        let get = |name: &str, icon: &str| program_among([name, ""], &icon.replace("%", &folder), &folder).map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).unwrap_or_default();
        assert_eq!(get("Blue Notes 4.2 (x64)", ""), "Blue Notes.exe");
        assert_eq!(get("Blue Notes", "\"%\\Blue Notes Viewer.exe\",0"), "Blue Notes Viewer.exe");
        // What only sets it up isn't it, and neither is a picture or something that's gone.
        for icon in ["%\\Blue Notes Setup.exe", "%\\Blue Notes.ico,0", "%\\Blue Notes 3.exe,0", "C:\\Windows\\Installer\\{12}\\app.exe"] {
            assert_eq!(get("Blue Notes", icon), "Blue Notes.exe");
        }
        for name in ["Red Notes", "Blue Notes Driver", "Blue Notes Runtime", "B", ""] {
            assert_eq!(get(name, ""), "", "{name}");
        }
        assert_eq!(program_among(["Blue Notes", ""], "", ""), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn matches_names_across_versions() {
        let list = ["7-Zip 24.08 (x64)", "Mozilla Firefox (x64 en-US)", "Zoom Workplace", "VLC media player"].map(String::from);
        assert!(is_installed(&list, "7-Zip", ""));
        assert!(is_installed(&list, "7-Zip", "7-Zip 23.01 (x64)"));
        assert!(is_installed(&list, "Firefox", "Mozilla Firefox (x64 en-GB)"));
        assert!(!is_installed(&list, "Google Chrome", ""));
        assert!(!is_installed(&list, "", ""));
    }

    #[test]
    fn picks_the_app_that_appeared() {
        let before = vec!["Edge".to_owned()];
        let after = ["Edge", "Mozilla Maintenance Service", "Mozilla Firefox (x64)"].map(String::from);
        assert_eq!(new_entry(&before, &after, "Firefox", false).as_deref(), Some("Mozilla Firefox (x64)"));
        assert_eq!(new_entry(&before, &after, "Something", true), None);
        assert_eq!(new_entry(&before, &after[..2], "Something", true).as_deref(), Some("Mozilla Maintenance Service"));
        assert_eq!(new_entry(&before, &after[..2], "Something", false), None);
    }

    #[test]
    fn reads_exit_codes() {
        assert_eq!(verdict(Kind::Msi, 3010), Verdict::Good { restart: true });
        assert_eq!(verdict(Kind::Burn, 1618), Verdict::Busy);
        assert!(matches!(verdict(Kind::Inno, 5), Verdict::Bad(t) if t.what == "Cancelled in the installer"));
        assert!(matches!(verdict(Kind::Unknown, 0x80070005), Verdict::Bad(t) if t.detail.contains("0x80070005")));
    }

    #[test]
    fn reads_both_kinds_of_log() {
        let path = std::env::temp_dir().join(format!("pm installer log-{}", std::process::id()));
        let text = (0..20).map(|n| format!("line {n}\r\n\r\n")).collect::<String>() + "Error 1925. é";
        let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        for data in [wide, text.clone().into_bytes()] {
            fs::write(&path, data).unwrap();
            let end = log_end(&path);
            assert!(end.starts_with("line 9\nline 10") && end.ends_with("Error 1925. é"), "{end}");
        }
        fs::remove_file(&path).unwrap();
        assert_eq!(log_switch(Kind::Msi, "/qn /L*v x.txt", &path), "");
        assert!(log_switch(Kind::Inno, "/VERYSILENT", &path).starts_with(" /LOG=\""));
        assert_eq!(log_switch(Kind::Unknown, "", &path), "");
    }

    #[test]
    fn builds_command_lines() {
        assert!(command_line(Kind::Msi, Path::new("C:\\a b\\x.msi"), "/qn").ends_with("msiexec.exe\" /i \"C:\\a b\\x.msi\" /qn"));
        assert_eq!(command_line(Kind::Unknown, Path::new("C:\\x.exe"), ""), "\"C:\\x.exe\"");
    }
}
