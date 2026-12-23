//! Slow work on the stored files: adding an app, checking everything, and copying files back.

use crate::{
    book::{App, Book, Folders},
    files,
    trouble::Trouble,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Copies a new installer into the app's folder and records every file, with `ico` beside them if
/// it can't give its own icon. The old files are only replaced once the new ones are complete.
pub fn store(folders: &Folders, mut app: App, source: &Path, whole_folder: bool, ico: Option<&[u8]>, step: &mut dyn FnMut(f32) -> bool) -> Result<App, Trouble> {
    let failed = |e: &std::io::Error| Trouble::io(format!("Couldn't save {}", app.name), e);
    let (Some(from), Some(name)) = (source.parent(), source.file_name()) else {
        return Err(Trouble::new(format!("Couldn't save {}", app.name), "What was picked isn't a file.", "Pick the installer file itself.").path("Picked", source));
    };
    let name = name.to_string_lossy().into_owned();
    let list = if whole_folder { files::list(from).map_err(|e| failed(&e).path("Folder", from))? } else { vec![PathBuf::from(&name)] };
    let total: u64 = list.iter().map(|p| fs::metadata(from.join(p)).map_or(0, |m| m.len())).sum();

    let target = folders.app(&app.id);
    if from.starts_with(&target) {
        return Err(Trouble::new(format!("Couldn't save {}", app.name), "The file is already inside this app's own folder, which is about to be replaced.", "Copy it somewhere else first, and pick that copy.").path("Picked", source));
    }
    let fresh = folders.apps().join(format!("{}.new", app.id));
    let old = folders.apps().join(format!("{}.old", app.id));
    let _ = fs::remove_dir_all(&fresh);
    let mut done = 0u64;
    let mut records = Vec::new();
    for path in &list {
        let copied = files::copy(&from.join(path), &fresh.join(path), &mut |n| {
            done += n;
            step((done as f32 / total.max(1) as f32).min(1.0))
        });
        match copied {
            Ok((sha256, size)) => records.push(files::Record { path: path.to_string_lossy().into_owned(), size, sha256 }),
            Err(e) => {
                let _ = fs::remove_dir_all(&fresh);
                return Err(Trouble::io(format!("Couldn't copy {}", path.display()), &e).path("From", &from.join(path)).path("To", &fresh.join(path)));
            }
        }
    }
    if let Some(ico) = ico {
        // Only a picture. Without it the list shows a letter.
        let _ = fs::write(fresh.join("icon.ico"), ico);
    }
    let _ = fs::remove_dir_all(&old);
    if target.exists() {
        fs::rename(&target, &old).map_err(|e| failed(&e).path("Folder", &target))?;
    }
    if let Err(e) = fs::rename(&fresh, &target) {
        let _ = fs::rename(&old, &target);
        return Err(failed(&e).path("Folder", &target));
    }
    let _ = fs::remove_dir_all(&old);
    app.file = name;
    app.files = records;
    Ok(app)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub name: String,
    /// The app's folder and the file inside it. None for a command.
    pub file: Option<(String, String)>,
    /// Its `what` is one word: Missing, Changed or Unreadable.
    pub trouble: Trouble,
}

/// A file that no longer has the hash it was added with.
pub fn changed(path: &Path, was: &files::Record, hash: &str, size: u64) -> Trouble {
    let why = if size == was.size {
        "The file is the same size but its contents are different. The drive may be failing, or something altered it."
    } else {
        "The file is a different size than when it was added. It was replaced, or a copy was cut short."
    };
    Trouble::new("Changed", why, "Copy it back from the main PC on the Maintenance screen. If you replaced it on purpose, edit the app and pick the file again.")
        .path("File", path)
        .fact("Size", format!("{size} bytes, was {}", was.size))
        .fact("SHA-256", hash)
        .fact("Was", &was.sha256)
}

fn missing(path: &Path) -> Trouble {
    Trouble::new("Missing", "The file isn't on the drive any more. Antivirus programs often remove installers without asking.", "Look at the antivirus's quarantine list, then copy the file back from the main PC on the Maintenance screen.").path("File", path)
}

/// Why a stored file can't be opened.
pub fn unreadable(path: &Path, e: &std::io::Error) -> Trouble {
    if path.exists() { Trouble::io("Unreadable", e).path("File", path) } else { missing(path) }
}

/// Compares every stored file and command with its hash. `step` gets the number checked.
pub fn check(book: &Book, folders: &Folders, step: &mut dyn FnMut(usize)) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut done = 0;
    for app in &book.apps {
        if app.files.is_empty() {
            problems.push(Problem { name: app.name.clone(), file: Some((app.id.clone(), app.file.clone())), trouble: no_files() });
        }
        for record in &app.files {
            let path = folders.app(&app.id).join(&record.path);
            let trouble = match files::lock(&path).and_then(|f| files::hash(f, None, &mut |_| true)) {
                Ok((hash, _)) if hash == record.sha256 => None,
                Ok((hash, size)) => Some(changed(&path, record, &hash, size)),
                Err(e) => Some(unreadable(&path, &e)),
            };
            problems.extend(trouble.map(|trouble| Problem { name: app.name.clone(), file: Some((app.id.clone(), record.path.clone())), trouble }));
            done += 1;
            step(done);
        }
    }
    for command in &book.commands {
        if !command.intact() {
            problems.push(Problem { name: command.name.clone(), file: None, trouble: changed_command() });
        }
        done += 1;
        step(done);
    }
    problems
}

pub fn no_files() -> Trouble {
    Trouble::new("Missing", "The app list has no installer on record for it.", "Edit the app and pick its installer again.")
}

pub fn changed_command() -> Trouble {
    Trouble::new("Changed", "Its text in apps.toml isn't what was saved in PM Installer. Someone or something edited the file.", "Edit the command, read it through, and save it again if it's right.")
}

pub fn count(book: &Book) -> usize {
    book.apps.iter().map(|a| a.files.len()).sum::<usize>() + book.commands.len()
}

/// Copies damaged files back from the PM Installer folder on the main PC. Only a file that still has
/// the recorded hash is accepted. Returns how many came back.
pub fn restore(book: &Book, folders: &Folders, main: &Path, problems: &[Problem]) -> Result<usize, Trouble> {
    let source = if main.join("apps").is_dir() { main.join("apps") } else { main.to_owned() };
    let mut back = 0;
    const WHAT: &str = "Couldn't copy the files back";
    let mut why = Trouble::new(WHAT, "That folder doesn't have good copies of these files. They're missing there too, or they've changed as well.", "Pick the PM Installer folder on the main PC, the one with the apps folder in it. Otherwise add the installers again.").path("Looked in", &source);
    for (id, path) in problems.iter().filter_map(|p| p.file.as_ref()) {
        let Some(record) = book.apps.iter().find(|a| &a.id == id).and_then(|a| a.files.iter().find(|f| &f.path == path)) else { continue };
        let (from, to) = (source.join(id).join(path), folders.app(id).join(path));
        if !from.exists() || from == to {
            continue;
        }
        let fresh = to.with_added_extension("new");
        match files::copy(&from, &fresh, &mut |_| true) {
            Ok((hash, _)) if hash == record.sha256 => match fs::rename(&fresh, &to) {
                Ok(()) => back += 1,
                Err(e) => why = Trouble::io(WHAT, &e).path("File", &to),
            },
            Ok(_) => _ = fs::remove_file(&fresh),
            Err(e) => {
                let _ = fs::remove_file(&fresh);
                why = Trouble::io(WHAT, &e).path("From", &from).path("To", &to);
            }
        }
    }
    if back == 0 { Err(why) } else { Ok(back) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::Command;

    #[test]
    fn add_damage_check_and_restore() {
        let base = std::env::temp_dir().join(format!("pm installer tasks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let folders = Folders { root: base.join("stick"), work: base.join("work") };
        let source = base.join("downloads");
        fs::create_dir_all(source.join("data")).unwrap();
        fs::write(source.join("setup.exe"), b"installer").unwrap();
        fs::write(source.join("data\\config.xml"), b"<config/>").unwrap();
        let blank = App { id: "office".into(), name: "Office".into(), ..App::default() };

        let one = store(&folders, blank.clone(), &source.join("setup.exe"), false, Some(b"icon"), &mut |_| true).unwrap();
        assert_eq!((one.file.as_str(), one.files.len()), ("setup.exe", 1));
        assert!(one.ico(&folders).exists() && check(&Book { apps: vec![one], ..Book::default() }, &folders, &mut |_| {}).is_empty());
        let mut last = 0.0;
        let app = store(&folders, blank, &source.join("setup.exe"), true, None, &mut |p| {
            last = p;
            true
        }).unwrap();
        assert_eq!((app.files.len(), last), (2, 1.0));
        assert!(!folders.apps().join("office.new").exists() && !folders.apps().join("office.old").exists());

        let command = Command { id: "c".into(), name: "C".into(), script: "exit 0".into(), presets: vec![], sha256: files::hash_text("exit 0"), usual: 0 };
        let mut book = Book { apps: vec![app], commands: vec![command], ..Book::default() };
        assert_eq!((check(&book, &folders, &mut |_| {}), count(&book)), (vec![], 3));

        // A good second copy, as on the main PC.
        let main = base.join("main");
        for f in &book.apps[0].files {
            files::copy(&folders.app("office").join(&f.path), &main.join("apps\\office").join(&f.path), &mut |_| true).unwrap();
        }
        fs::remove_file(folders.app("office").join("setup.exe")).unwrap();
        fs::write(folders.app("office").join("data\\config.xml"), b"<hacked/>").unwrap();
        book.commands[0].script = "exit 1".into();
        let found = check(&book, &folders, &mut |_| {});
        assert_eq!(found.iter().map(|p| (p.name.as_str(), p.trouble.what.as_str())).collect::<Vec<_>>(), [("Office", "Changed"), ("Office", "Missing"), ("C", "Changed")]);
        assert_eq!(restore(&book, &folders, &main, &found), Ok(2));
        assert_eq!(check(&book, &folders, &mut |_| {}).len(), 1);
        assert!(restore(&book, &folders, &base, &found).is_err());
        fs::remove_dir_all(&base).unwrap();
    }
}
