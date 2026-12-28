//! Portable apps: programs that run as they are, without an installer. Each gets a folder in
//! `C:\Portable apps`, shortcuts, and an entry in Windows' list of apps that removes it again.

use crate::{book::App, files, shell, shop::Places, trouble::Trouble, win};
use std::{fs, io, path::Path};

/// Moves an app that's unpacked in `fresh` to its place, over an older copy. `run` is its program,
/// inside `fresh`. Returns its folder and version.
pub fn put(app: &App, fresh: &Path, run: &Path, to: &Places) -> Result<(String, String), Trouble> {
    let what = || format!("Couldn't put {} on this PC", app.name);
    let failed = |path: &Path, e: &io::Error| Trouble::io(what(), e).path("File", path);
    let name = files::name(&app.name, &app.id);
    let folder = to.programs.join(&name);
    let old = to.programs.join(format!("{name}.old"));

    if folder.exists() {
        let _ = files::clear(&old);
        // Windows refuses this while the app is open, before anything has changed.
        files::rename(&folder, &old).map_err(|e| Trouble { why: "An older copy of it is probably open right now.".into(), fix: "Close it, also beside the clock, and try again.".into(), ..failed(&folder, &e) })?;
    }
    if let Err(e) = files::rename(fresh, &folder) {
        let _ = fs::rename(&old, &folder);
        return Err(failed(&folder, &e));
    }
    // Settings and anything else the new copy didn't bring stay.
    for path in files::list(&old).unwrap_or_default() {
        let target = folder.join(&path);
        if !target.exists() {
            let _ = target.parent().map(fs::create_dir_all);
            let _ = fs::rename(old.join(&path), &target);
        }
    }
    let _ = files::clear(&old);

    let program = folder.join(run.strip_prefix(fresh).unwrap_or(run));
    let links = to.links(&name);
    win::shortcuts(&program, (&program.display().to_string(), 0), &links).map_err(|t| Trouble { what: what(), ..t })?;
    // It gets administrator rights, so it can't be in the app's folder, where anyone can write.
    let script = to.removers.join(format!("Remove {name}.ps1"));
    let key = format!("{}\\portable-{}", to.list, app.id);
    fs::create_dir_all(&to.removers).and_then(|()| shell::write_script(&script, &remover(&app.name, &folder, &links, to, &key))).map_err(|e| failed(&script, &e))?;
    let version = win::about(&program, "ProductVersion").unwrap_or_default();
    let size = files::list(&folder).unwrap_or_default().iter().map(|p| fs::metadata(folder.join(p)).map_or(0, |m| m.len())).sum::<u64>();
    let list = || -> io::Result<()> {
        let key = to.key(&key)?;
        key.set_value("DisplayName", &app.name)?;
        key.set_value("DisplayVersion", &version)?;
        key.set_value("DisplayIcon", &program.display().to_string())?;
        key.set_value("InstallLocation", &folder.display().to_string())?;
        key.set_value("UninstallString", &format!("\"{}\" -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"", shell::powershell(), script.display()))?;
        key.set_value("EstimatedSize", &((size / 1024) as u32))?;
        key.set_value("NoModify", &1u32)?;
        key.set_value("NoRepair", &1u32)
    };
    list().map_err(|e| Trouble::io(format!("Couldn't add {} to Windows' list of apps", app.name), &e).fact("Registry key", &key))?;
    Ok((folder.display().to_string(), version))
}

/// What Windows runs to remove it. The folder is renamed first, which fails while the app is
/// open, so it's either gone completely or still whole.
fn remover(name: &str, folder: &Path, links: &[std::path::PathBuf], to: &Places, key: &str) -> String {
    let q = |s: &dyn std::fmt::Display| shell::quote(s);
    let elevate = r#"$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    exit
}
"#;
    let links = links.iter().map(|l| q(&l.display())).collect::<Vec<_>>().join(", ");
    let leaf = folder.file_name().unwrap_or_default().to_string_lossy().into_owned() + ".gone";
    format!(
        r#"# Removes {}. PM Installer put this here.
{}Set-Location $env:SystemRoot
$gone = {}
try {{ Rename-Item -LiteralPath {} -NewName {} -ErrorAction Stop }} catch {{
    $null = (New-Object -ComObject WScript.Shell).Popup({}, 60, {}, 48)
    exit 1
}}
Remove-Item -LiteralPath {links} -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath {} -Recurse -Force -ErrorAction SilentlyContinue
# Unlike Remove-Item, this never follows a link out of the folder.
& $env:SystemRoot\System32\cmd.exe /d /c rd /s /q $gone
Remove-Item -LiteralPath $PSCommandPath
foreach ($all in (Split-Path $gone), $PSScriptRoot) {{
    if (-not (Get-ChildItem -LiteralPath $all -Force)) {{ Remove-Item -LiteralPath $all }}
}}
"#,
        name.replace(['\r', '\n'], " "),
        if to.machine { elevate } else { "" },
        q(&folder.with_file_name(&leaf).display()),
        q(&folder.display()),
        q(&leaf),
        q(&format!("Close {name} and try again.")),
        q(&name),
        q(&format!("Registry::{}\\{key}", if to.machine { "HKEY_LOCAL_MACHINE" } else { "HKEY_CURRENT_USER" })),
    )
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;
    use std::{path::PathBuf, process::Command};
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    struct Clean(PathBuf, String);

    impl Drop for Clean {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.1);
        }
    }

    #[test]
    fn puts_an_app_in_place_and_takes_it_away() {
        let _alone = crate::queue::tests::LIST.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!("pm installer portable-{}", std::process::id()));
        let key = format!("Software\\PM Installer Test portable-{}", std::process::id());
        let _clean = Clean(base.clone(), key.clone());
        let pc = Places::pretend(&base.join("pc"), &key);
        let app = App { id: "tool".into(), name: "Rahim's Tool: ছবি".into(), portable: true, ..App::default() };
        let fresh = pc.programs.join("Tool.new");
        let unpack = |text: &str| {
            fs::create_dir_all(fresh.join("bin")).unwrap();
            fs::copy("C:\\Windows\\System32\\whoami.exe", fresh.join("bin\\tool.exe")).unwrap();
            fs::write(fresh.join("version.txt"), text).unwrap();
        };
        unpack("1");
        let go = || put(&app, &fresh, &fresh.join("bin\\tool.exe"), &pc);
        let (folder, version) = go().unwrap();
        let folder = PathBuf::from(folder);
        assert_eq!(folder, base.join("pc\\Portable apps\\Rahim's Tool ছবি"));
        assert_eq!(fs::read_dir(&pc.removers).unwrap().count(), 1);
        assert!(!version.is_empty() && folder.join("bin\\tool.exe").exists() && !fresh.exists());
        let links = pc.links("Rahim's Tool ছবি");
        assert!(links.iter().all(|l| l.exists()));
        let entry = || RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!("{}\\portable-tool", pc.list));
        let line: String = entry().unwrap().get_value("UninstallString").unwrap();
        assert_eq!(entry().unwrap().get_value::<String, _>("DisplayName").unwrap(), app.name);

        // A newer copy replaces it, and what the app saved stays.
        fs::write(folder.join("settings.ini"), "mine").unwrap();
        unpack("2");
        go().unwrap();
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!((read("version.txt").as_str(), read("settings.ini").as_str()), ("2", "mine"));
        assert_eq!(fs::read_dir(&pc.programs).unwrap().count(), 1, "no half copies are left");

        // While it's open, the old copy stays whole.
        let open = files::lock(&folder.join("version.txt")).unwrap();
        unpack("3");
        let refused = go().unwrap_err();
        assert!(refused.fix.contains("Close it") && read("version.txt") == "2" && folder.join("bin\\tool.exe").exists(), "{refused:?}");
        drop(open);
        fs::remove_dir_all(&fresh).unwrap();

        // Windows runs this line when someone uninstalls it.
        let (program, args) = line[1..].split_once("\" ").unwrap();
        use std::os::windows::process::CommandExt;
        let out = Command::new(program).raw_arg(args).creation_flags(0x0800_0000).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(!folder.exists() && !pc.programs.exists() && !pc.removers.exists() && links.iter().all(|l| !l.exists()) && entry().is_err());
    }
}
