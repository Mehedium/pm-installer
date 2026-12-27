//! Errors in plain words: what happened, why, what to do about it, and the facts behind it.

use crate::{installer::Kind, win};
use std::{fmt::Write, io, path::Path};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trouble {
    pub what: String,
    pub why: String,
    pub fix: String,
    /// Codes, paths and output, for someone who wants to look further.
    pub detail: String,
}

impl Trouble {
    pub fn new(what: impl Into<String>, why: impl Into<String>, fix: impl Into<String>) -> Trouble {
        Trouble { what: what.into(), why: why.into(), fix: fix.into(), detail: String::new() }
    }

    /// Something Windows refused to do.
    pub fn io(what: impl Into<String>, e: &io::Error) -> Trouble {
        let (why, fix) = reason(e);
        Trouble::new(what, why, fix).fact("Windows says", e)
    }

    pub fn fact(mut self, name: &str, value: impl std::fmt::Display) -> Trouble {
        let value = value.to_string();
        if !value.trim().is_empty() {
            let gap = if self.detail.is_empty() { "" } else { "\n" };
            let _ = write!(self.detail, "{gap}{name}: {}", value.trim());
        }
        self
    }

    pub fn path(self, name: &str, path: &Path) -> Trouble {
        self.fact(name, path.display())
    }

    /// Everything, for the clipboard and the log.
    pub fn text(&self) -> String {
        let parts = [("", &self.what), ("Why: ", &self.why), ("What to do: ", &self.fix), ("", &self.detail)];
        parts.iter().filter(|(_, t)| !t.is_empty()).map(|(name, t)| format!("{name}{t}")).collect::<Vec<_>>().join("\n")
    }
}

/// Why Windows refused something, and what helps.
fn reason(e: &io::Error) -> (String, &'static str) {
    let (why, fix) = match e.raw_os_error().unwrap_or(0) {
        2 | 3 => ("The file or folder isn't there any more. Antivirus programs often remove installers without asking.", "Look at the antivirus's quarantine list. Then copy the file back from the main PC on the Maintenance screen."),
        5 => ("Windows denied access. The file is protected, open in another program, or held by the antivirus.", "Close other programs that use it, exclude the folders from the antivirus on the Maintenance screen, and try again."),
        19 => ("The drive is write-protected.", "Slide the lock switch on the drive or card to the other side, or use another drive."),
        21 | 55 | 433 | 1167 | 1617 => ("The drive was unplugged or stopped answering.", "Plug it in again, into another USB port if it happens twice."),
        23 | 1117 | 1392 | 1393 => ("The drive can't read or write part of itself. It's probably wearing out.", "Copy this folder to another drive, then use Check on the Maintenance screen to find damaged files."),
        32 | 33 => ("Another program is using the file. It's often the antivirus scanning it.", "Wait a moment and try again, or exclude the folders on the Maintenance screen."),
        223 => ("The file is too large for the way the drive is formatted. FAT32 can't hold a file of 4 GB or more.", "Use a drive that's formatted as exFAT or NTFS."),
        39 | 112 => ("The drive is full.", "Free up some space and try again."),
        193 | 216 => ("This PC can't run the file. It's damaged, or made for another kind of processor.", "Download the 64-bit (x64) installer again and replace this one."),
        225 | 226 => ("The antivirus blocked the file because it looks like a threat to it.", "If you trust the file, exclude the folders on the Maintenance screen, copy the file back and try again."),
        740 => ("It needs administrator rights.", "Close PM Installer and open it with Run as administrator."),
        1260 => ("This PC's policy doesn't allow the program. PCs from a company or school often have one.", "Ask whoever manages this PC to allow it."),
        _ if e.kind() == io::ErrorKind::InvalidData => ("The contents aren't what they should be.", "Try again. If it keeps happening, use another copy of the file."),
        _ => ("", "Try again. If it keeps happening, copy the details and look up the message."),
    };
    // Without an explanation of our own, Windows' words are the reason.
    (if why.is_empty() { plain(&e.to_string()) } else { why.to_owned() }, fix)
}

/// Windows' own error text without the error number.
fn plain(error: &str) -> String {
    match (error.find(" (os error"), error.rfind(')')) {
        (Some(from), Some(to)) if to > from => format!("{}{}", &error[..from], &error[to + 1..]),
        _ => error.to_owned(),
    }
}

/// What an installer's exit code says went wrong.
pub fn exit_code(kind: Kind, code: u32) -> Trouble {
    const OWN_WINDOW: &str = "Edit the app, set it to install in its own window, and run it again to see its message.";
    let windows = matches!(kind, Kind::Msi | Kind::Burn | Kind::InstallShield) || code > 0xffff || (1600..=1660).contains(&code);
    let (what, why, fix) = match (kind, code) {
        (_, 1602 | 1223) | (Kind::Inno, 2 | 5) | (Kind::Nsis, 1) => ("Cancelled in the installer", "Someone pressed Cancel in the installer's window, or it cancelled itself because it couldn't go on.", "Try again. If nobody pressed Cancel, close other programs first and check the silent switches."),
        (Kind::Inno, 1) => ("The installer couldn't start", "Inno Setup failed while starting up. The file is usually damaged, or the PC is low on memory.", "Check the files on the Maintenance screen, close other programs and try again."),
        (Kind::Inno, 3 | 4) => ("The installer failed", "Inno Setup hit an error it couldn't recover from, often a file in use or a full disk.", "Close the app if it's already running, restart the PC and try again."),
        (Kind::Inno, 7 | 8) => ("The installer refused to go on", "It found something that has to be sorted out first, usually a restart that's still waiting.", "Restart the PC and try again."),
        (Kind::Nsis, 2) => ("The installer stopped itself", "Its own script gave up. Common reasons are an older or running copy of the app, or no internet for one that downloads its files.", OWN_WINDOW),
        (_, 1601) => ("Windows Installer didn't answer", "The Windows service that installs MSI packages isn't working.", "Restart the PC and try again."),
        (_, 1603) => ("The installer failed", "A fatal error stopped it. The usual reasons are a full disk, a copy of the app that's still running, a restart that's still waiting, or missing rights to a folder.", "Restart the PC and try again. If it still fails, remove any older version of the app first."),
        (_, 1612) => ("The installer's files are missing", "Windows Installer can't find the package an older version was installed from.", "Remove the older version of the app and try again."),
        (_, 1619 | 1620) => ("Windows couldn't open the installer", "The package is damaged, incomplete, or locked by another program.", "Check the files on the Maintenance screen, or download the installer again and replace it."),
        (_, 1625 | 1643 | 1644) => ("Blocked by this PC's policy", "A rule set by whoever manages this PC doesn't allow this install.", "Ask them to allow it. PCs from a company or school often have such rules."),
        (_, 1632) => ("The temporary folder can't be used", "Windows' folder for temporary files is full or can't be reached.", "Free up space on the Windows drive and try again."),
        (_, 1633) => ("Made for a different kind of PC", "The installer doesn't support this processor or Windows version.", "Get the 64-bit (x64) version of the installer and replace this one."),
        (_, 1638) => ("Another version is already installed", "Windows has a different version of this app, and the installer won't replace it.", "Remove the installed version in Windows' settings first, or keep it."),
        (_, 1639) => ("The switches are wrong", "Windows Installer doesn't understand the command line.", "Edit the app and correct its silent switches."),
        (_, 0xC0000005 | 0xC0000409 | 0xC0000374 | 0xE0434352) => ("The installer crashed", "It hit an error inside its own program.", "Restart the PC and try again. If it crashes again, download a newer installer."),
        (_, 0xC0000135 | 0xC0000139) => ("The installer is missing a part of Windows", "It needs a DLL or a .NET version this PC doesn't have.", "Install the Visual C++ or .NET runtime it needs first, then try again."),
        (_, 0xC000007B) => ("The installer is damaged", "Windows found a program file in it that isn't valid.", "Download the installer again and replace it."),
        (_, 0x80070005) => ("Access denied", "Windows didn't let the installer change a file or setting. An antivirus or a policy can do this.", "Exclude the folders on the Maintenance screen and try again."),
        (_, 0x80070070 | 112) if windows => ("The disk is full", "There wasn't enough space on the Windows drive.", "Free up some space and try again."),
        (_, 0x80072EE7 | 0x80072EFD | 0x80072EE2 | 0x80072F8F) => ("The installer needs the internet", "It downloads the app while installing, and it couldn't reach its server.", "Connect the PC to the internet, or replace this with the full offline installer."),
        _ => ("The installer failed", "It ended with a code that only its maker can explain.", OWN_WINDOW),
    };
    let shown = if code > 0xffff { format!("0x{code:08X}") } else { code.to_string() };
    let trouble = Trouble::new(what, why, fix).fact("Exit code", shown);
    if windows { trouble.fact("Windows says", plain(&io::Error::from_raw_os_error(code as i32).to_string())) } else { trouble }
}

/// What this PC looks like, for the details of a failed install.
pub fn this_pc(t: Trouble) -> Trouble {
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\";
    t.fact("PC", win::version()).fact("Free on Windows' drive", crate::files::size_text(win::free_space(Path::new(&system))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_says_why_and_what_to_do() {
        for code in (0..=4000).chain([0x80070005, 0xC0000005, 0x80072EE7, 0xDEADBEEF, 0xffffffff]) {
            for kind in [Kind::Inno, Kind::Nsis, Kind::Msi, Kind::Burn, Kind::Unknown] {
                let t = exit_code(kind, code);
                assert!(!t.what.is_empty() && !t.why.is_empty() && !t.fix.is_empty() && t.detail.contains("Exit code"), "{kind:?} {code}");
            }
            let t = Trouble::io("It didn't work", &io::Error::from_raw_os_error(code as i32));
            assert!(!t.why.is_empty() && !t.fix.is_empty() && !t.why.contains("os error"), "{code}: {t:?}");
        }
    }

    #[test]
    fn reads_well_as_text() {
        let t = Trouble::new("A", "B", "").fact("Code", 5).fact("Empty", " ").fact("File", "x.exe");
        assert_eq!(t.text(), "A\nWhy: B\nCode: 5\nFile: x.exe");
    }
}
