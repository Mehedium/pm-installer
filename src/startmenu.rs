//! The Start menu, which is where Windows' search finds apps and what the taskbar's pins come
//! from. An app whose installer left no shortcut there gets one.

use crate::{
    book::App,
    files,
    installer::{self, Kind},
    shop::Places,
    taskbar::{find, links},
    trouble::Trouble,
    win,
};
use std::{fs, path::Path};

/// Makes the shortcuts that are missing, and says for the log how it is with each of these apps.
pub fn complete(apps: &[App], to: &Places) -> Vec<String> {
    let (start, desktop): (Vec<_>, Vec<_>) = to.link_folders().into_iter().partition(|(_, inside)| *inside);
    let (there, beside) = (links(&start), links(&desktop));
    let (mut had, mut added, mut none, mut failed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    // Portable apps got theirs when they were put in place, and Windows lists its own packages.
    for app in apps.iter().filter(|a| !a.portable && a.kind != Kind::Msix) {
        let Some(link) = to.links(&files::name(&app.name, &app.id)).pop() else { continue };
        let (name, names) = (app.name.as_str(), [app.name.as_str(), app.listed_as.as_str()]);
        let (folder, _) = installer::place(&app.name, &app.listed_as);
        if link.exists() || find(&there, names, &folder).is_some() {
            had.push(name);
            continue;
        }
        let made = if let Some(own) = find(&beside, names, &folder) {
            // The installer's own on the desktop, with everything that's set in it.
            copy(&own.file, &link)
        } else if let Some(program) = installer::program(&app.name, &app.listed_as) {
            win::shortcuts(&program, (&program.display().to_string(), 0), &[link])
        } else {
            none.push(name);
            continue;
        };
        match made {
            Ok(()) => added.push(name),
            Err(why) => failed.push((name, why)),
        }
    }
    let said: Vec<String> = [("Added", added), ("Already there", had), ("No program found for", none)].into_iter().filter(|(_, names)| !names.is_empty()).map(|(what, names)| format!("{what}: {}", names.join(", "))).collect();
    let mut lines = Vec::new();
    if !said.is_empty() {
        lines.push(format!("Start menu: {}", said.join(". ")));
    }
    for (name, why) in failed {
        lines.push(format!("Start menu: {name} couldn't be added"));
        lines.extend(why.text().lines().map(|l| format!("    {l}")));
    }
    lines
}

fn copy(from: &Path, link: &Path) -> Result<(), Trouble> {
    let made = link.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::copy(from, link));
    made.map(|_| ()).map_err(|e| Trouble::io("Couldn't make a shortcut", &e).path("File", link).path("Copied from", from))
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;

    #[test]
    fn every_app_can_be_found() {
        let pc = std::env::temp_dir().join(format!("pm installer start menu-{}", std::process::id()));
        let _ = fs::remove_dir_all(&pc);
        let to = Places::pretend(&pc, &format!("Software\\PM Installer Test start menu-{}", std::process::id()));
        let app = |name: &str| App { id: name.to_lowercase(), name: name.into(), ..App::default() };
        let link = |place: &str, name: &str| win::shortcuts(Path::new(&format!("C:\\Apps\\{name}\\{name}.exe")), ("", 0), &[pc.join(place).join(format!("{name}.lnk"))]).unwrap();
        link("Desktop", "Far Desk Test");
        link("Start menu\\Bee Test", "Bee Test");
        let apps = [app("Far Desk Test"), app("Bee Test"), app("Hidden Test"), App { portable: true, ..app("Carried Test") }, App { kind: Kind::Msix, ..app("Package Test") }];
        assert_eq!(complete(&apps, &to), ["Start menu: Added: Far Desk Test. Already there: Bee Test. No program found for: Hidden Test"]);
        let made = pc.join("Start menu\\Far Desk Test.lnk");
        assert_eq!(win::shortcut_target(&made).unwrap(), Path::new("C:\\Apps\\Far Desk Test\\Far Desk Test.exe"));
        // Once is enough.
        assert_eq!(complete(&apps[..2], &to), ["Start menu: Already there: Far Desk Test, Bee Test"]);
        assert!(complete(&apps[3..], &to).is_empty() && complete(&[], &to).is_empty());
        // One that's in the way of the folder is no reason to stop.
        fs::remove_dir_all(pc.join("Start menu")).unwrap();
        fs::write(pc.join("Start menu"), "").unwrap();
        let lines = complete(&apps[..1], &to);
        assert!(lines[0] == "Start menu: Far Desk Test couldn't be added" && lines[1..].iter().all(|l| l.starts_with("    ")) && lines.len() > 1, "{lines:?}");
        fs::remove_dir_all(&pc).unwrap();
    }
}
