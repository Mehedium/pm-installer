//! Finds a newer PM Installer on GitHub and puts it in place of this one.
//!
//! Only the program's own exe is ever replaced. The new one is downloaded beside it and checked,
//! then the two swap names when the app closes. The apps folder, apps.toml and logs are not
//! touched, and nothing happens during an install.

use crate::{files, net, trouble::Trouble};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const PAGE: &str = "https://github.com/Mehedium/pm-installer/releases";

/// `latest.toml`, made by the release workflow.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Release {
    pub version: String,
    file: String,
    size: u64,
    sha256: String,
}

fn number(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

pub fn newer(theirs: &str, ours: &str) -> bool {
    matches!((number(theirs), number(ours)), (Some(a), Some(b)) if a > b)
}

/// A test server, in development builds only.
fn stand_in() -> Option<String> {
    if cfg!(feature = "dev") { std::env::var("PM_INSTALLER_UPDATE_FROM").ok() } else { None }
}

/// The newest release, if it's newer than this one.
pub fn check() -> Result<Option<Release>, Trouble> {
    let url = stand_in().unwrap_or_else(|| format!("{PAGE}/latest/download")) + "/latest.toml";
    let answer = net::ask(&url, "")?;
    match answer.code() {
        200 => {}
        404 => return Err(Trouble::new("No update information found", "The download page answered, but it has no released version.", "Try again later, or look at the project's page.").fact("Address", &url).fact("Answer", 404)),
        _ => return Err(answer.refused()),
    }
    let release = read(&answer.text(64 << 10)?).map_err(|t| t.fact("Address", &url))?;
    Ok(newer(&release.version, VERSION).then_some(release))
}

fn odd(problem: impl std::fmt::Display) -> Trouble {
    Trouble::new("The update information makes no sense", "What arrived isn't what a release contains. A sign-in page on public Wi-Fi often answers in place of the real site.", "Open any website in a browser first, then try again.").fact("Problem", problem)
}

fn read(text: &str) -> Result<Release, Trouble> {
    let release: Release = toml::from_str(text).map_err(|e| odd(e.message()))?;
    // These become part of an address and a file name.
    let plain = release.file.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)) && files::stays_inside(&release.file);
    if number(&release.version).is_none() || !plain || release.sha256.len() != 64 || release.size > 200 << 20 {
        return Err(odd("a value in it isn't valid"));
    }
    Ok(release)
}

fn beside(exe: &Path, ending: &str) -> PathBuf {
    exe.with_extension(ending)
}

/// Downloads a release next to `exe` and checks it. `step` gets the share that's done.
pub fn fetch(release: &Release, exe: &Path, step: &mut dyn FnMut(f32)) -> Result<(), Trouble> {
    let from = stand_in().unwrap_or_else(|| format!("{PAGE}/download/v{}", release.version));
    let to = beside(exe, "update");
    let result = download(&format!("{from}/{}", release.file), &to, release, step);
    if result.is_err() {
        let _ = fs::remove_file(&to);
    }
    result
}

fn download(url: &str, to: &Path, release: &Release, step: &mut dyn FnMut(f32)) -> Result<(), Trouble> {
    let failed = |e: &std::io::Error| Trouble::io("Couldn't save the update", e).path("File", to);
    let mut file = File::create(to).map_err(|e| failed(&e))?;
    let (mut sha, mut got) = (Sha256::new(), 0u64);
    net::get(url, &mut |piece| {
        sha.update(piece);
        got += piece.len() as u64;
        step((got as f32 / release.size.max(1) as f32).min(1.0));
        if got > release.size {
            return Err(wrong(release, got, ""));
        }
        file.write_all(piece).map_err(|e| failed(&e))
    })?;
    file.sync_all().map_err(|e| failed(&e))?;
    let hash = files::hex(&sha.finalize());
    if hash == release.sha256.to_lowercase() { Ok(()) } else { Err(wrong(release, got, &hash)) }
}

fn wrong(release: &Release, got: u64, hash: &str) -> Trouble {
    Trouble::new("The downloaded update is damaged", "It isn't the file that was released, so it was thrown away. This version keeps working.", "Try again. If it keeps happening, something on this network changes downloads.")
        .fact("Size", format!("{got} bytes, should be {}", release.size))
        .fact("SHA-256", hash)
        .fact("Should be", &release.sha256)
}

/// Copies another PM Installer to where a downloaded one would be, for [`swap`].
pub fn take(from: &Path, exe: &Path) -> Result<(), Trouble> {
    let to = beside(exe, "update");
    let result = files::copy(from, &to, &mut |_| true).and_then(|(sha256, _)| {
        let (hash, _) = files::hash(files::lock(&to)?, None, &mut |_| true)?;
        if hash == sha256 { Ok(()) } else { Err(std::io::ErrorKind::InvalidData.into()) }
    });
    result.map_err(|e| {
        let _ = fs::remove_file(&to);
        Trouble::io("Couldn't copy PM Installer itself", &e).path("From", from).path("To", &to)
    })
}

/// Puts the downloaded exe in place of `exe`, which may be running. Windows allows renaming a
/// running program, just not overwriting it.
pub fn swap(exe: &Path) -> Result<(), Trouble> {
    let (fresh, old) = (beside(exe, "update"), beside(exe, "old"));
    let failed = |e: std::io::Error| Trouble::io("Couldn't put the update in place", &e).path("File", exe);
    let _ = fs::remove_file(&old);
    fs::rename(exe, &old).map_err(failed)?;
    fs::rename(&fresh, exe).map_err(|e| {
        let _ = fs::rename(&old, exe);
        failed(e)
    })
}

/// Deletes what an earlier update left beside the exe.
pub fn tidy(exe: &Path) {
    for ending in ["old", "update"] {
        let _ = fs::remove_file(beside(exe, ending));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_is_newer() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0.0", "0.99.99"));
        for (theirs, ours) in [("0.2.0", "0.2.0"), ("0.1.9", "0.2.0"), ("1.0", "0.2.0"), ("nonsense", "0.2.0"), ("1.0.0.0", "0.2.0")] {
            assert!(!newer(theirs, ours), "{theirs} over {ours}");
        }
    }

    #[test]
    fn refuses_odd_answers() {
        let text = |version: &str, file: &str, sha: &str| format!("version = \"{version}\"\nfile = \"{file}\"\nsize = 5\nsha256 = \"{sha}\"\n");
        let sha = "0".repeat(64);
        assert!(read(&text("1.2.3", "PMInstaller.exe", &sha)).is_ok());
        for bad in [text("1.2", "a.exe", &sha), text("1.2.3", "..", &sha), text("1.2.3", "a/b.exe", &sha), text("1.2.3", "a.exe", "00"), "<html>Sign in</html>".into()] {
            assert!(read(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn swaps_only_the_exe() {
        let dir = std::env::temp_dir().join(format!("pm installer update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("apps\\chrome")).unwrap();
        let exe = dir.join("My own name.exe");
        for (file, text) in [("My own name.exe", "old"), ("My own name.update", "new"), ("apps.toml", "list"), ("apps\\chrome\\setup.exe", "chrome")] {
            fs::write(dir.join(file), text).unwrap();
        }
        swap(&exe).unwrap();
        tidy(&exe);
        assert_eq!(fs::read_to_string(&exe).unwrap(), "new");
        assert_eq!(files::list(&dir).unwrap(), ["My own name.exe", "apps\\chrome\\setup.exe", "apps.toml"].map(PathBuf::from));
        assert_eq!(fs::read_to_string(dir.join("apps\\chrome\\setup.exe")).unwrap(), "chrome");
        // Without a downloaded one, the old one stays.
        assert!(swap(&exe).is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "new");
        fs::remove_dir_all(&dir).unwrap();
    }
}
