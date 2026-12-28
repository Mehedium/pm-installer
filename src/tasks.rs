//! Slow work on the stored files: adding an app, checking everything, and copying files back.

use crate::{
    book::{App, Book, Folders},
    files,
    installer::{self, Kind},
    source::{self, Fetched, Have, Offer, Step},
    starter::Starter,
    trouble::Trouble,
    zips,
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

/// Puts another installer in place of the stored one, and leaves everything else in its folder
/// alone. The old one goes once the new one is complete. `picture` is what becomes of the icon
/// beside it.
fn replace(folders: &Folders, mut app: App, source: &Path, picture: Picture, step: &mut dyn FnMut(f32) -> bool) -> Result<App, Trouble> {
    let name = source.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let dir = folders.app(&app.id);
    let (old, target) = (dir.join(&app.file), dir.join(&name));
    let (fresh, aside) = (dir.join("installer.new"), dir.join("installer.old"));
    let what = format!("Couldn't update {}", app.name);
    let failed = |e: &std::io::Error, path: &Path| {
        let _ = fs::remove_file(&fresh);
        Trouble::io(what.clone(), e).path("File", path)
    };
    let total = fs::metadata(source).map_or(0, |m| m.len()).max(1);
    let mut done = 0u64;
    let (sha256, size) = files::copy(source, &fresh, &mut |n| {
        done += n;
        step((done as f32 / total as f32).min(1.0))
    })
    .map_err(|e| failed(&e, &fresh))?;
    let _ = fs::remove_file(&aside);
    let had = !app.file.is_empty() && old.exists();
    if had {
        files::rename(&old, &aside).map_err(|e| failed(&e, &old))?;
    }
    if let Err(e) = files::rename(&fresh, &target) {
        if had {
            let _ = files::rename(&aside, &old);
        }
        return Err(failed(&e, &target));
    }
    let _ = fs::remove_file(&aside);
    picture.keep(folders, &app);
    app.files.retain(|f| !f.path.eq_ignore_ascii_case(&app.file) && !f.path.eq_ignore_ascii_case(&name));
    app.files.insert(0, files::Record { path: name.clone(), size, sha256 });
    app.file = name;
    Ok(app)
}

/// What becomes of the icon beside an installer when that changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Picture {
    #[default]
    Stays,
    New(Vec<u8>),
    Goes,
}

impl Picture {
    /// Only a picture. Without it the list shows a letter.
    pub fn keep(&self, folders: &Folders, app: &App) {
        let _ = match self {
            Picture::Stays => Ok(()),
            Picture::New(ico) => fs::write(app.ico(folders), ico),
            Picture::Goes => fs::remove_file(app.ico(folders)),
        };
    }
}

/// Fits an app to another installer. How it's installed stays as it was set, unless this is another
/// kind of installer. `was` says what kind the old one was, or the old zip with this file in it.
pub fn fit(app: &mut App, file: &Path, was: &dyn Fn(Option<&str>) -> Option<Kind>, work: &Path) -> Result<Picture, Trouble> {
    if zips::is_zip(file) {
        let list = zips::programs(file)?;
        let wanted = source::alike(list.iter().map(|e| e.path.as_str()), &app.inside).filter(|_| app.zipped());
        let found = zips::look(file, wanted, 32, work)?;
        if wanted.is_none() || found.kind != was(Some(&app.inside)).unwrap_or(app.kind) {
            (app.kind, app.args, app.silent, app.portable) = (found.kind, found.args, found.silent, found.portable);
        }
        (app.inside, app.from_drive) = (found.inside, false);
        return Ok(found.ico.map_or(Picture::Goes, Picture::New));
    }
    let (kind, args, silent) = installer::detect(file).map_err(|e| Trouble::io("Couldn't read the installer", &e).path("File", file))?;
    // The icon of one from inside a zip belongs to the file that was in there.
    let picture = if app.zipped() { Picture::Goes } else { Picture::Stays };
    if app.zipped() || kind != was(None).unwrap_or(app.kind) {
        (app.kind, app.args, app.silent) = (kind, args, silent);
    }
    (app.inside, app.portable) = (String::new(), false);
    Ok(picture)
}

pub enum Updated {
    /// The stored one is the newest.
    Same(App),
    New(App),
    /// Only a person can tell which file it is.
    Several(Vec<Offer>),
}

/// Downloads the newest installer from an app's link and puts it in place of the stored one.
/// Nothing gets installed. `chosen` is the file someone picked out of several, and `tell` returns
/// false to stop.
pub fn update(folders: &Folders, mut app: App, chosen: Option<Offer>, tell: &mut dyn FnMut(Step) -> bool) -> Result<Updated, Trouble> {
    let old = folders.app(&app.id).join(&app.file);
    // A stored file that's gone or cut short has to come again, even if there's no newer one.
    let whole = app.files.iter().find(|f| f.path == app.file).filter(|r| fs::metadata(&old).is_ok_and(|m| m.len() == r.size));
    let have = Have { file: app.file.clone(), sha256: whole.map(|r| r.sha256.clone()).unwrap_or_default(), mark: app.mark.clone() };
    let got = match source::fetch(&app.link, chosen, &have, &folders.work, tell)? {
        Fetched::Several(all) => return Ok(Updated::Several(all)),
        Fetched::Same { version, mark } => {
            if !version.is_empty() {
                app.version = version;
            }
            app.mark = mark;
            return Ok(Updated::Same(app));
        }
        Fetched::New(got) => got,
    };
    let was = |inside: Option<&str>| match inside {
        Some(_) => zips::look(&old, inside, 32, &folders.work).ok().map(|f| f.kind),
        None => installer::detect(&old).ok().map(|f| f.0),
    };
    let picture = fit(&mut app, &got.file, &was, &folders.work)?;
    if !tell(Step::Storing(0.0)) {
        return Err(source::stopped());
    }
    let mut app = replace(folders, app, &got.file, picture, &mut |share| tell(Step::Storing(share)))?;
    (app.version, app.mark) = (got.version.clone(), got.mark.clone());
    Ok(Updated::New(app))
}

/// Downloads one of the ready-made apps and stores it under `id`, filled in and ready to install.
pub fn add(folders: &Folders, starter: &Starter, id: String, tell: &mut dyn FnMut(Step) -> bool) -> Result<App, Trouble> {
    let have = Have { file: starter.file.clone(), ..Have::default() };
    let got = match source::fetch(&starter.link, None, &have, &folders.work, tell)? {
        Fetched::New(got) => got,
        Fetched::Several(all) => {
            return Err(Trouble::new("Its file has another name now", "None of the files there is named like the one PM Installer knows, so it isn't clear which one to take.", "Add it by hand: paste this link, press Download and pick the file.")
                .fact("Link", &starter.link)
                .fact("Files there", all.iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(", ")));
        }
        Fetched::Same { .. } => return Err(source::stopped()),
    };
    let mut app = App { id, name: starter.name.clone(), link: starter.link.clone(), listed_as: starter.listed_as.clone(), version: got.version.clone(), mark: got.mark.clone(), ..App::default() };
    // Not every installer carries the app's own icon, so it always gets the one that was on the list.
    let mut ico = starter.icon();
    if zips::is_zip(&got.file) {
        let found = zips::look(&got.file, None, 32, &folders.work)?;
        (app.inside, app.kind, app.args, app.silent, app.portable) = (found.inside, found.kind, found.args, found.silent, found.portable);
        ico = ico.or(found.ico);
    } else {
        (app.kind, app.args, app.silent) = installer::detect(&got.file).map_err(|e| Trouble::io("Couldn't read the download", &e).path("File", &got.file))?;
    }
    if !starter.args.is_empty() && !app.portable {
        (app.args, app.silent) = (starter.args.clone(), true);
    }
    if !tell(Step::Storing(0.0)) {
        return Err(source::stopped());
    }
    store(folders, app, &got.file, false, ico.as_deref(), &mut |share| tell(Step::Storing(share)))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub name: String,
    /// The app's folder and the file inside it. None for a command.
    pub file: Option<(String, String)>,
    /// Its `what` is one word: Missing, Changed or Unreadable.
    pub trouble: Trouble,
}

/// How a run says that, behind the file's name.
pub const ALTERED: &str = "has changed since it was added";

/// A file that no longer has the hash it was added with.
pub fn changed(path: &Path, was: &files::Record, hash: &str, size: u64) -> Trouble {
    let why = if size == was.size {
        "The file is the same size but its contents are different. The drive may be failing, or something altered it."
    } else {
        "The file is a different size than when it was added. It was replaced, or a copy was cut short."
    };
    Trouble::new("Changed", why, "Copy it back from the main PC on the Maintenance screen. If you changed it on purpose, edit the app and press Save.")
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
    fn updates_only_the_installer() {
        use crate::demo::web::{self, Reply};
        let base = std::env::temp_dir().join(format!("pm installer update app-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let folders = Folders { root: base.join("stick"), work: base.join("work") };
        let source = base.join("downloads");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("Tool 1.0 setup.exe"), b"MZ Nullsoft.NSIS one").unwrap();
        fs::write(source.join("answers.ini"), b"[mine]").unwrap();
        let blank = App { id: "tool".into(), name: "Tool".into(), kind: Kind::Nsis, args: "/S /MINE".into(), silent: true, presets: vec!["Home".into()], listed_as: "Tool 1.0".into(), link: format!("{}/upd/get", web::base()), ..App::default() };
        let app = store(&folders, blank, &source.join("Tool 1.0 setup.exe"), true, None, &mut |_| true).unwrap();
        let on_drive = |app: &App| files::list(&folders.app(&app.id)).unwrap().iter().map(|p| p.display().to_string()).collect::<Vec<_>>();
        let wrong = |app: &App| check(&Book { apps: vec![app.clone()], ..Book::default() }, &folders, &mut |_| {}).iter().map(|p| p.trouble.text()).collect::<Vec<_>>();
        let sound = |app: &App| wrong(app).is_empty();
        let serve = |name: &str, body: &[u8]| {
            web::put("/upd/get", Reply { headers: format!("Location: {}/upd/{name}\r\n", web::base()), ..Reply::new(302, b"") });
            web::put(&format!("/upd/{name}"), Reply::new(200, body));
        };
        let new = |app: &App| match update(&folders, app.clone(), None, &mut |_| true) {
            Ok(Updated::New(app)) => app,
            Ok(_) => panic!("nothing new"),
            Err(t) => panic!("{}", t.text()),
        };

        // The same kind of installer: everything that was set up by hand stays, and so do the
        // other files in the folder.
        serve("Tool.2.0.setup.exe", b"MZ Nullsoft.NSIS two, a bit longer");
        let two = new(&app);
        assert_eq!((two.file.as_str(), two.version.as_str(), two.args.as_str()), ("Tool.2.0.setup.exe", "2.0", "/S /MINE"));
        assert_eq!((&two.presets, &two.listed_as, two.files.len()), (&app.presets, &app.listed_as, 2));
        assert_eq!(on_drive(&two), ["Tool.2.0.setup.exe", "answers.ini"]);
        assert!(sound(&two) && !folders.work.exists());
        // Nothing newer, and nothing is touched.
        assert!(matches!(update(&folders, two.clone(), None, &mut |_| true), Ok(Updated::Same(same)) if same == two));
        // Unless what's stored is damaged.
        fs::write(folders.app("tool").join("Tool.2.0.setup.exe"), b"MZ cut").unwrap();
        let again = new(&two);
        assert!(sound(&again) && again.files.len() == 2);

        // Cancelled, or not an installer: the old one stays as it is.
        serve("Tool.3.0.setup.exe", b"MZ Inno Setup Setup Data (three)");
        assert!(update(&folders, again.clone(), None, &mut |s| !matches!(s, Step::Storing(share) if share > 0.0)).is_err());
        assert_eq!((wrong(&again), on_drive(&again)), (vec![], on_drive(&two)));
        web::put("/upd/Tool.3.0.setup.exe", Reply::new(200, b"<html>Sorry, no more downloads</html>"));
        assert!(update(&folders, again.clone(), None, &mut |_| true).is_err());
        assert_eq!((wrong(&again), on_drive(&again)), (vec![], on_drive(&two)));
        // Another kind of installer needs its own switches.
        web::put("/upd/Tool.3.0.setup.exe", Reply::new(200, b"MZ Inno Setup Setup Data (three)"));
        let three = new(&again);
        assert!(three.kind == Kind::Inno && three.args.contains("/VERYSILENT") && sound(&three));

        // A zip, whose folder inside has the version in its name.
        let zip = |name: &str, all: &[(&str, &[u8])]| {
            zips::tests::make(&source.join(name), all);
            fs::read(source.join(name)).unwrap()
        };
        zip("Kit 1.0.zip", &[("Kit 1.0/run.exe", b"MZ kit one"), ("Kit 1.0/other.exe", b"MZ other one")]);
        let kit = App { id: "kit".into(), name: "Kit".into(), inside: "Kit 1.0\\other.exe".into(), portable: true, link: three.link.clone(), ..App::default() };
        let kit = store(&folders, kit, &source.join("Kit 1.0.zip"), false, Some(b"old icon"), &mut |_| true).unwrap();
        serve("Kit.2.0.zip", &zip("two.zip", &[("Kit 2.0/other.exe", b"MZ other two"), ("Kit 2.0/run.exe", b"MZ kit two")]));
        let kit = new(&kit);
        assert_eq!((kit.inside.as_str(), kit.portable, kit.file.as_str()), ("Kit 2.0\\other.exe", true, "Kit.2.0.zip"));
        assert!(sound(&kit) && zips::programs(&folders.app("kit").join(&kit.file)).unwrap().len() == 2);
        fs::remove_dir_all(&base).unwrap();
    }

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

        let command = Command { id: "c".into(), name: "C".into(), script: "exit 0".into(), sha256: files::hash_text("exit 0"), ..Command::default() };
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
