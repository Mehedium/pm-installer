//! What kind of installer a file is, how to run it silently, and what its exit code means.

use crate::trouble::{Trouble, exit_code};
use serde::{Deserialize, Serialize};
use std::{fs::{self, File}, io::Read, path::Path};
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

/// Where Windows says an app went, and its version. Empty for what it doesn't say.
pub fn place(name: &str, listed_as: &str) -> (String, String) {
    #[cfg(feature = "dev")]
    if let Ok(path) = std::env::var("PM_INSTALLER_UNINSTALL_KEY") {
        return place_in(HKEY_CURRENT_USER, &path, 0, name, listed_as).unwrap_or_default();
    }
    const LIST: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, 0)]
        .into_iter()
        .find_map(|(root, view)| place_in(root, LIST, view, name, listed_as))
        .unwrap_or_default()
}

fn place_in(root: HKEY, path: &str, view: u32, name: &str, listed_as: &str) -> Option<(String, String)> {
    let list = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | view).ok()?;
    let key = list.enum_keys().flatten().filter_map(|key| list.open_subkey_with_flags(key, KEY_READ | view).ok()).find(|key| {
        let here: String = key.get_value("DisplayName").unwrap_or_default();
        is_installed(&[here], name, listed_as)
    })?;
    let text = |value: &str| key.get_value::<String, _>(value).unwrap_or_default().trim().to_owned();
    let given = text("InstallLocation").trim_matches('"').trim_end_matches('\\').to_owned();
    // Many only give away their folder through their icon or their uninstaller.
    let folder = if given.is_empty() { [text("DisplayIcon"), text("UninstallString")].iter().find_map(|line| folder_in(line)).unwrap_or_default() } else { given };
    Some((folder, text("DisplayVersion")))
}

/// The folder of the program a line starts with, such as `"C:\App\uninstall.exe" /S`.
fn folder_in(line: &str) -> Option<String> {
    let file = match line.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => &line[..line.to_lowercase().find(".exe").filter(|i| line.is_char_boundary(*i)).map_or(line.rfind(',').unwrap_or(line.len()), |i| i + 4)],
    };
    let (folder, _) = file.rsplit_once('\\')?;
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
