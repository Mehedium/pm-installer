//! An app's folder after someone changed files in it by hand. An install would refuse those, since
//! they no longer have the hash they were saved with. This finds them, and what the app looks like
//! with them. Nothing in the folder or on the list is touched here.

use crate::{
    book::{App, Folders},
    files::{self, Record},
    steps::listed,
    tasks::{self, Picture},
    trouble::Trouble,
    zips,
};
use std::{fs, io, path::Path, time::SystemTime};

#[derive(Clone)]
struct Seen {
    record: Record,
    modified: Option<SystemTime>,
}

/// The folder next to what was saved of it.
#[derive(Clone, Default)]
pub struct Folder {
    /// Every file as it was at this look, so the next one only has to read what's new since.
    seen: Vec<Seen>,
    added: Vec<String>,
    changed: Vec<String>,
    gone: Vec<String>,
    /// The app with what's in there now. None if nothing is different, or it can't be used like this.
    pub now: Option<App>,
    /// What becomes of its icon then.
    pub picture: Picture,
    /// Why it can't be used like this.
    pub trouble: Option<Trouble>,
    /// A file couldn't be read, most likely because it's still being copied.
    pub busy: bool,
}

/// What PM Installer and Windows keep beside the files of an app.
fn aside(path: &str) -> bool {
    let is = |all: &[&str], name: &str| all.iter().any(|a| name.eq_ignore_ascii_case(a));
    is(&["icon.ico", "installer.new", "installer.old"], path) || is(&["desktop.ini", "thumbs.db"], path.rsplit('\\').next().unwrap_or(path))
}

/// Looks at the folder of an app that was saved like this. `last` is what the look before found, or
/// nothing. A file with the size it was saved with is taken as unchanged at the first look, unless
/// there's reason to be `doubtful`, because reading all of them takes a while on a slow drive.
pub fn look(folders: &Folders, saved: &App, last: &Folder, doubtful: bool) -> Folder {
    let dir = folders.app(&saved.id);
    let mut new = Folder::default();
    let list = match files::list(&dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            let trouble = Trouble::io("Couldn't read its folder", &e).path("Folder", &dir);
            return Folder { trouble: Some(trouble), busy: true, seen: last.seen.clone(), gone: last.gone.clone(), ..new };
        }
        list => list.unwrap_or_default(),
    };
    let mut records = saved.files.clone();
    records.retain(|r| {
        let here = list.iter().any(|p| p.to_string_lossy().eq_ignore_ascii_case(&r.path));
        if !here {
            new.gone.push(r.path.clone());
        }
        here
    });
    for path in list {
        let name = path.to_string_lossy().into_owned();
        let was = records.iter_mut().find(|r| r.path.eq_ignore_ascii_case(&name));
        if was.is_none() && aside(&name) {
            continue;
        }
        let file = dir.join(&path);
        let known = last.seen.iter().find(|s| s.record.path == name);
        let read = fs::metadata(&file).and_then(|m| {
            let (size, modified) = (m.len(), m.modified().ok());
            let sha256 = match (known, &was) {
                (Some(k), _) if (k.record.size, k.modified) == (size, modified) => k.record.sha256.clone(),
                (None, Some(r)) if r.size == size && !doubtful && !last.gone.contains(&r.path) => r.sha256.clone(),
                _ => files::hash(files::lock(&file)?, None, &mut |_| true)?.0,
            };
            Ok(Seen { record: Record { path: name.clone(), size, sha256 }, modified })
        });
        match (read, was) {
            (Ok(seen), was) => {
                match was {
                    Some(r) if r.sha256 == seen.record.sha256 => {}
                    Some(r) => {
                        new.changed.push(r.path.clone());
                        (r.size, r.sha256) = (seen.record.size, seen.record.sha256.clone());
                    }
                    None => {
                        new.added.push(name);
                        records.push(seen.record.clone());
                    }
                }
                new.seen.push(seen);
            }
            // Something else made it for a moment, such as an antivirus program.
            (Err(e), None) if e.kind() == io::ErrorKind::NotFound => {}
            (Err(e), _) => {
                new.busy = true;
                new.trouble = Some(Trouble::io(format!("Couldn't read {name}"), &e).path("File", &file));
            }
        }
    }
    if new.trouble.is_none() && !(new.added.is_empty() && new.changed.is_empty() && new.gone.is_empty()) {
        match new.with(App { files: records, ..saved.clone() }, &dir, &folders.work) {
            Ok((app, picture)) => (new.now, new.picture) = (Some(app), picture),
            Err(why) => new.trouble = Some(why),
        }
    }
    new
}

impl Folder {
    /// The app with these files, set up for another installer if there is one now.
    fn with(&self, mut app: App, dir: &Path, work: &Path) -> Result<(App, Picture), Trouble> {
        if !app.files.iter().any(|r| r.path == app.file) {
            let mut fits: Vec<&String> = self.added.iter().filter(|p| zips::runs(p) || zips::is_zip(Path::new(p))).collect();
            if fits.iter().any(|p| !p.contains('\\')) {
                fits.retain(|p| !p.contains('\\'));
            }
            let [one] = fits[..] else {
                let what = if app.file.is_empty() { "There's no installer".to_owned() } else { format!("{} is gone", app.file) };
                let why = match (fits.is_empty(), self.added.is_empty()) {
                    (true, true) => "",
                    (true, false) => "Nothing that was added can take its place.",
                    _ => "More than one of the new files could take its place.",
                };
                return Err(Trouble::new(what, why, "Put it back, or press Replace and pick the installer.").path("Folder", dir));
            };
            app.file = one.clone();
        } else if !self.changed.contains(&app.file) && !self.added.contains(&app.file) {
            return Ok((app, Picture::Stays));
        }
        // Nobody knows which one this is.
        (app.version, app.mark) = (String::new(), String::new());
        let file = dir.join(&app.file);
        let picture = tasks::fit(&mut app, &file, &|_| None, work)?;
        Ok((app, picture))
    }

    /// Something in there isn't as it was saved.
    pub fn differs(&self) -> bool {
        self.now.is_some() || self.trouble.is_some()
    }

    /// What's different, or why it can't be used like this.
    pub fn text(&self) -> String {
        if let Some(t) = &self.trouble {
            return [t.what.as_str(), t.why.trim_end_matches('.')].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(". ");
        }
        let some = |did: &str, all: &[String]| {
            let mut names = all.to_vec();
            if names.len() > 4 {
                names.truncate(3);
                names.push(format!("{} more", all.len() - 3));
            }
            (!all.is_empty()).then(|| format!("{did} {}", listed(&names)))
        };
        [some("Added", &self.added), some("Changed", &self.changed), some("Deleted", &self.gone)].into_iter().flatten().collect::<Vec<_>>().join(". ")
    }

    /// The list has what's in there by now, from an update. What was read doesn't have to be again.
    pub fn taken_in(&mut self) {
        *self = Folder { seen: std::mem::take(&mut self.seen), gone: std::mem::take(&mut self.gone), ..Folder::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{book::Book, installer::Kind};
    use std::time::Duration;

    #[test]
    fn finds_what_was_changed_by_hand() {
        let base = std::env::temp_dir().join(format!("pm installer folder-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let folders = Folders { root: base.join("stick"), work: base.join("work") };
        let source = base.join("downloads");
        fs::create_dir_all(source.join("data")).unwrap();
        fs::write(source.join("setup.exe"), b"MZ Nullsoft.NSIS one").unwrap();
        fs::write(source.join("data\\config.xml"), b"<a/>").unwrap();
        let blank = App { id: "tool".into(), name: "Tool".into(), kind: Kind::Nsis, args: "/S /MINE".into(), silent: true, version: "1.0".into(), ..App::default() };
        let app = tasks::store(&folders, blank, &source.join("setup.exe"), true, Some(b"icon"), &mut |_| true).unwrap();
        let dir = folders.app("tool");
        let sound = |app: &App| tasks::check(&Book { apps: vec![app.clone()], ..Book::default() }, &folders, &mut |_| {}).is_empty();
        let first = look(&folders, &app, &Folder::default(), false);
        assert!(!first.differs() && first.text().is_empty() && !first.busy);

        // Other files than the installer: how it's installed stays as it was.
        fs::write(dir.join("data\\config.xml"), b"<longer/>").unwrap();
        fs::write(dir.join("extra.txt"), b"new").unwrap();
        fs::write(dir.join("Thumbs.db"), b"Windows' own").unwrap();
        let two = look(&folders, &app, &first, false);
        assert_eq!(two.text(), "Added extra.txt. Changed data\\config.xml");
        let now = two.now.clone().unwrap();
        assert!(sound(&now) && !sound(&app) && now.files.len() == 3);
        assert_eq!((now.args.as_str(), now.version.as_str(), &two.picture), ("/S /MINE", "1.0", &Picture::Stays));
        assert!(!look(&folders, &now, &two, false).differs(), "once it's saved there's nothing to say");

        // The same size with other contents shows by its time, or when there's reason to look closely.
        fs::write(dir.join("setup.exe"), b"MZ Nullsoft.NSIS two").unwrap();
        let later = SystemTime::now() + Duration::from_secs(60);
        fs::File::options().write(true).open(dir.join("setup.exe")).unwrap().set_modified(later).unwrap();
        assert!(!look(&folders, &now, &Folder::default(), false).differs());
        for (last, doubtful) in [(&two, false), (&Folder::default(), true)] {
            let three = look(&folders, &now, last, doubtful);
            assert_eq!(three.text(), "Changed setup.exe");
            let app = three.now.unwrap();
            assert!(sound(&app) && app.version.is_empty() && app.args == "/S /MINE", "the same kind of installer");
        }

        // Another installer in its place, of another kind.
        fs::remove_file(dir.join("setup.exe")).unwrap();
        let gone = look(&folders, &now, &two, false);
        assert!(gone.now.is_none() && !gone.busy && gone.text() == "setup.exe is gone", "{}", gone.text());
        fs::write(dir.join("notes.txt"), b"no installer").unwrap();
        assert_eq!(look(&folders, &now, &gone, false).text(), "setup.exe is gone. Nothing that was added can take its place");
        fs::remove_file(dir.join("notes.txt")).unwrap();
        fs::write(dir.join("Tool 2.exe"), b"MZ Inno Setup Setup Data (two)").unwrap();
        let swapped = look(&folders, &now, &gone, false);
        assert_eq!(swapped.text(), "Added Tool 2.exe. Deleted setup.exe");
        let tool = swapped.now.clone().unwrap();
        assert!(sound(&tool) && tool.file == "Tool 2.exe" && tool.kind == Kind::Inno && tool.args.contains("/VERYSILENT"));
        fs::write(dir.join("Tool 3.msi"), b"three").unwrap();
        let several = look(&folders, &now, &swapped, false);
        assert!(several.now.is_none() && several.text().ends_with("More than one of the new files could take its place"), "{}", several.text());
        // One that's put back is read again, since it could be any file by that name.
        fs::remove_file(dir.join("Tool 3.msi")).unwrap();
        fs::remove_file(dir.join("Tool 2.exe")).unwrap();
        fs::write(dir.join("setup.exe"), b"MZ Nullsoft.NSIS 111").unwrap();
        assert_eq!(look(&folders, &now, &several, false).text(), "Changed setup.exe");
        fs::write(dir.join("setup.exe"), b"MZ Nullsoft.NSIS one").unwrap();
        assert!(!look(&folders, &now, &several, false).differs());

        // One that's still being copied.
        let mut open = fs::File::create(dir.join("large.bin")).unwrap();
        io::Write::write_all(&mut open, b"half").unwrap();
        let busy = look(&folders, &now, &two, false);
        assert!(busy.busy && busy.now.is_none() && busy.text().starts_with("Couldn't read large.bin. "), "{}", busy.text());
        drop(open);
        assert_eq!(look(&folders, &now, &busy, false).text(), "Added large.bin");
        for i in 0..5 {
            fs::write(dir.join(format!("part {i}")), b"x").unwrap();
        }
        assert_eq!(look(&folders, &now, &busy, false).text(), "Added large.bin, part 0, part 1 and 3 more");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_newer_zip_still_runs_the_same_file() {
        let base = std::env::temp_dir().join(format!("pm installer folder zip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let folders = Folders { root: base.join("stick"), work: base.join("work") };
        let zip = |to: &Path, version: &str| zips::tests::make(to, &[(&format!("Kit {version}/run.exe"), format!("MZ kit {version}").as_bytes()), (&format!("Kit {version}/other.exe"), format!("MZ other {version}").as_bytes())]);
        zip(&base.join("downloads\\Kit.zip"), "1.0");
        let kit = App { id: "kit".into(), name: "Kit".into(), inside: "Kit 1.0\\other.exe".into(), portable: true, ..App::default() };
        let kit = tasks::store(&folders, kit, &base.join("downloads\\Kit.zip"), false, None, &mut |_| true).unwrap();
        zip(&folders.app("kit").join("Kit.zip"), "2.0.1");
        let now = look(&folders, &kit, &Folder::default(), false).now.unwrap();
        assert_eq!((now.inside.as_str(), now.portable, now.files.len()), ("Kit 2.0.1\\other.exe", true, 1));
        fs::write(folders.app("kit").join("Kit.zip"), b"PK broken").unwrap();
        let broken = look(&folders, &kit, &Folder::default(), false);
        assert!(broken.now.is_none() && !broken.busy && broken.trouble.is_some());
        fs::remove_dir_all(&base).unwrap();
    }
}
