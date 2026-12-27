//! Which antivirus is active, and the Windows Defender exclusion for the installer folders.
//!
//! An install adds it by itself, unless the drive is set to have everything scanned. Those meant
//! for one session are written down first, so if the app is killed the next start on that PC still
//! removes them.

use crate::{book::Folders, shell, trouble::Trouble};
use std::{fs, path::PathBuf, time::Duration};

/// Windows sometimes never answers on a PC that was just set up.
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// Antivirus programs that are switched on.
    pub active: Vec<String>,
    /// Windows Defender is the one protecting this PC.
    pub defender: bool,
    pub excluded: bool,
    /// Why Windows couldn't say.
    pub trouble: Option<Trouble>,
}

fn folders(f: &Folders) -> [PathBuf; 2] {
    [f.apps(), f.work.clone()]
}

fn note(f: &Folders) -> PathBuf {
    f.work.with_file_name("exclusions.txt")
}

fn quoted(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| shell::quote(p.display())).collect::<Vec<_>>().join(", ")
}

fn power(f: &Folders, script: &str) -> Result<String, Trouble> {
    #[cfg(feature = "dev")]
    if crate::demo::on() {
        return Ok(crate::demo::defender(script, f));
    } else if !script.contains("Get-MpComputerStatus") {
        // Tests may look at the real one, but never change it.
        return Err(refused("A development build leaves it alone"));
    }
    power_within(f, script, PATIENCE)
}

fn power_within(f: &Folders, script: &str, limit: Duration) -> Result<String, Trouble> {
    match shell::run_within(script, &f.work, limit) {
        Ok(out) if out.stopped => Err(Trouble::new(
            "Windows Defender didn't answer",
            format!("Windows gave no reply in {} seconds. That's common in the first minutes after Windows was set up or started.", limit.as_secs()),
            "Wait a few minutes and try again.",
        )),
        Ok(out) if out.code == 0 => Ok(out.text),
        Ok(out) => Err(refused(&out.text)),
        Err(e) => Err(Trouble::io("PowerShell didn't start", &e)),
    }
}

/// What Windows Defender's own message means.
fn refused(text: &str) -> Trouble {
    let has = |part: &str| text.to_lowercase().contains(part);
    let (why, fix) = if has("0x800106ba") || has("not recognized") || has("0x80070422") {
        ("Windows Defender's service is off or not installed on this PC.", "Turn it on in Windows Security, or carry on without the exclusion.")
    } else if has("permission") || has("access") && has("denied") {
        ("Windows Defender didn't accept the change. Tamper protection or a company policy can do this.", "Add the folders by hand in Windows Security, under Virus & threat protection, Exclusions.")
    } else {
        ("Windows Defender didn't accept the change.", "Add the folders by hand in Windows Security, under Virus & threat protection, Exclusions.")
    };
    Trouble::new("Windows Defender refused the change", why, fix).fact("Message", text)
}

pub fn status(f: &Folders) -> Status {
    let script = r#"
$ErrorActionPreference = 'Continue'
try { Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct | ForEach-Object { "AV|$($_.productState)|$($_.displayName)" } } catch { }
try { "ON|$((Get-MpComputerStatus).RealTimeProtectionEnabled)" } catch { }
try { (Get-MpPreference).ExclusionPath | ForEach-Object { "EX|$_" } } catch { }
exit 0"#;
    match power(f, script) {
        Ok(text) => read_status(&text, &folders(f)),
        Err(trouble) => Status { trouble: Some(trouble), ..Status::default() },
    }
}

fn read_status(text: &str, paths: &[PathBuf]) -> Status {
    let mut s = Status::default();
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        match line.split_once('|') {
            // The product state has this bit set while the program is switched on.
            Some(("AV", rest)) => {
                if let Some((state, name)) = rest.split_once('|')
                    && state.trim().parse::<u32>().is_ok_and(|v| v & 0x1000 != 0)
                    && !s.active.iter().any(|a| a == name.trim())
                {
                    s.active.push(name.trim().to_owned());
                }
            }
            Some(("ON", v)) => s.defender = v.trim().eq_ignore_ascii_case("true"),
            Some(("EX", p)) => out.push(p.trim().trim_end_matches('\\').to_lowercase()),
            _ => {}
        }
    }
    s.excluded = s.defender && paths.iter().all(|p| out.contains(&p.display().to_string().trim_end_matches('\\').to_lowercase()));
    s
}

/// Excludes both folders. With `keep` false they are removed again by [`clear`].
pub fn exclude(f: &Folders, keep: bool) -> Result<(), Trouble> {
    let paths = folders(f);
    let failed = |e: std::io::Error| Trouble::io("Couldn't add the exclusion", &e).path("Folder", &f.work);
    fs::create_dir_all(&f.work).map_err(failed)?;
    if keep {
        let _ = fs::remove_file(note(f));
    } else {
        fs::write(note(f), paths.iter().map(|p| p.display().to_string() + "\n").collect::<String>()).map_err(failed)?;
    }
    let list = quoted(&paths);
    let done = power(
        f,
        &format!("Add-MpPreference -ExclusionPath @({list})\n$now = (Get-MpPreference).ExclusionPath\nforeach ($p in @({list})) {{ if ($now -notcontains $p) {{ throw 'Windows Defender did not keep the exclusion' }} }}"),
    );
    if done.is_err() {
        let _ = fs::remove_file(note(f));
    }
    done.map(drop)
}

fn remove(f: &Folders, paths: &[PathBuf]) -> Result<(), Trouble> {
    let list = quoted(paths);
    power(
        f,
        &format!("Remove-MpPreference -ExclusionPath @({list})\n$now = (Get-MpPreference).ExclusionPath\nforeach ($p in @({list})) {{ if ($now -contains $p) {{ throw 'Windows Defender kept the exclusion' }} }}"),
    )?;
    let _ = fs::remove_file(note(f));
    Ok(())
}

pub fn include_again(f: &Folders) -> Result<(), Trouble> {
    remove(f, &folders(f))
}

/// Excludes these folders too, for as long as a sync takes, and returns those that weren't before.
/// [`include_these`] ends it. If the app is killed in between, the next start does.
pub fn exclude_too(f: &Folders, paths: &[PathBuf]) -> Result<Vec<PathBuf>, Trouble> {
    if cfg!(feature = "dev") {
        // Development builds leave Windows Defender alone.
        return Ok(Vec::new());
    }
    let now = power(f, "(Get-MpPreference).ExclusionPath | ForEach-Object { \"EX|$_\" }")?;
    let new = not_yet(&now, paths);
    if new.is_empty() {
        return Ok(new);
    }
    let noted = fs::read_to_string(note(f)).unwrap_or_default();
    let failed = |e: std::io::Error| Trouble::io("Couldn't add the exclusion", &e).path("Folder", &f.work);
    fs::create_dir_all(&f.work).and_then(|()| fs::write(note(f), with(&noted, &new))).map_err(failed)?;
    if let Err(why) = power(f, &format!("Add-MpPreference -ExclusionPath @({})", quoted(&new))) {
        forget(f, &new);
        return Err(why);
    }
    Ok(new)
}

pub fn include_these(f: &Folders, paths: &[PathBuf]) {
    if !paths.is_empty() && power(f, &format!("Remove-MpPreference -ExclusionPath @({})", quoted(paths))).is_ok() {
        forget(f, paths);
    }
}

fn not_yet(now: &str, paths: &[PathBuf]) -> Vec<PathBuf> {
    let now: Vec<String> = now.lines().filter_map(|l| l.strip_prefix("EX|")).map(|p| p.trim().trim_end_matches('\\').to_lowercase()).collect();
    paths.iter().filter(|p| !now.contains(&p.display().to_string().to_lowercase())).cloned().collect()
}

/// The note with these folders in it.
fn with(note: &str, paths: &[PathBuf]) -> String {
    let new = paths.iter().map(|p| p.display().to_string());
    note.lines().map(str::to_owned).chain(new).map(|line| line + "\n").collect()
}

fn without(note: &str, paths: &[PathBuf]) -> String {
    note.lines().filter(|line| !paths.iter().any(|p| p.display().to_string() == *line)).map(|line| format!("{line}\n")).collect()
}

/// Takes them out of the note.
fn forget(f: &Folders, paths: &[PathBuf]) {
    let left = without(&fs::read_to_string(note(f)).unwrap_or_default(), paths);
    let _ = if left.is_empty() { fs::remove_file(note(f)) } else { fs::write(note(f), left) };
}

/// Whether a one-session exclusion is waiting to be removed.
pub fn temporary(f: &Folders) -> bool {
    note(f).exists()
}

/// Removes the one-session exclusions, from this run or one that was cut short.
pub fn clear(f: &Folders) -> Result<(), Trouble> {
    let Ok(text) = fs::read_to_string(note(f)) else { return Ok(()) };
    let paths: Vec<PathBuf> = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect();
    if paths.is_empty() { Ok(()) } else { remove(f, &paths) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_up_when_windows_does_not_answer() {
        let base = std::env::temp_dir().join(format!("pm installer guard-{}", std::process::id()));
        let f = Folders { root: base.clone(), work: base.join("work") };
        let started = std::time::Instant::now();
        let answer = power_within(&f, "Start-Sleep 60", Duration::from_millis(1500));
        assert_eq!(answer.unwrap_err().what, "Windows Defender didn't answer");
        assert!(started.elapsed() < Duration::from_secs(10));
        crate::files::clear(&base).unwrap();
    }

    #[test]
    fn a_sync_only_takes_back_its_own() {
        let [own, drive] = ["C:\\PM Installer\\apps", "E:\\PM Installer\\apps"].map(PathBuf::from);
        assert_eq!(not_yet("EX|c:\\pm installer\\apps\\\nEX|D:\\Other", &[own.clone(), drive.clone()]), [drive.clone()]);
        let before = with("", &[own.clone()]);
        let during = with(&before, &[drive.clone()]);
        assert_eq!(during.lines().count(), 2);
        assert_eq!(without(&during, &[drive]), before);
        assert_eq!(without(&before, &[own]), "");
    }

    #[test]
    fn reads_what_windows_reports() {
        let paths = [PathBuf::from("E:\\PM Installer\\apps"), PathBuf::from("C:\\ProgramData\\PM Installer\\work")];
        let defender = "AV|397568|Windows Defender\nON|True\nEX|e:\\pm installer\\apps\nEX|C:\\ProgramData\\PM Installer\\work\\";
        assert_eq!(read_status(defender, &paths), Status { active: vec!["Windows Defender".into()], defender: true, excluded: true, trouble: None });
        let other = "AV|266240|Kaspersky\nAV|266240|Kaspersky\nAV|393472|Windows Defender\nON|False";
        assert_eq!(read_status(other, &paths), Status { active: vec!["Kaspersky".into()], defender: false, excluded: false, trouble: None });
        assert!(!read_status("ON|True\nEX|E:\\PM Installer\\apps", &paths).excluded);
    }
}
