//! Bookmarks in browsers that were opened before. A profile only gets any while nobody saved one of
//! their own in it, and only while its browser is closed.

use crate::{
    bookmarks::{Bookmark, Browser, Entry, host, tree},
    win,
};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Writes a file beside the old one first, so a browser never finds half of it.
pub fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    let fresh = path.with_added_extension("new");
    path.parent().map_or(Ok(()), fs::create_dir_all)?;
    fs::write(&fresh, data)?;
    fs::rename(&fresh, path)
}

// ───────────────────────────────────────────────────────────── Edge, Chrome and their relatives

/// Bookmarks, and the encrypted copy newer versions read instead. The second pair is what someone
/// has in the account they're signed in with.
const FILES: [(&str, &str); 2] = [("Bookmarks", "EncryptedBookmarks2"), ("AccountBookmarks", "EncryptedAccountBookmarks2")];
const SETTINGS: &str = "Preferences";

/// The profiles in a browser's folder. Older versions of Opera have the only one right in it.
pub fn chromium(data: &Path) -> Vec<PathBuf> {
    let named = |dir: &fs::DirEntry| dir.file_name().to_str().is_some_and(|name| name == "Default" || name.starts_with("Profile "));
    let inside = fs::read_dir(data).into_iter().flatten().flatten().filter(named).map(|dir| dir.path());
    let mut all: Vec<PathBuf> = inside.chain([data.to_owned()]).filter(|dir| [SETTINGS, FILES[0].0].iter().any(|file| dir.join(file).exists())).collect();
    all.sort();
    all
}

/// Every address in a profile, without those its browser came with.
pub fn chromium_saved(profile: &Path) -> io::Result<Vec<String>> {
    fn gather(node: &Value, all: &mut Vec<String>) {
        // Vivaldi marks the ones it's paid for.
        let own = node["meta_info"]["Partner"].as_str().is_none_or(str::is_empty);
        if let Some(address) = node["url"].as_str().filter(|_| own) {
            all.push(address.to_owned());
        }
        node["children"].as_array().into_iter().flatten().for_each(|child| gather(child, all));
    }
    let mut all = Vec::new();
    for (plain, encrypted) in FILES {
        let file = profile.join(plain);
        let size = |path: &Path| fs::metadata(path).map_or(0, |m| m.len());
        // Encrypting adds 31 bytes. With more than that in it, the other file is an old one that the
        // browser is about to delete, and what someone saved since is only in here.
        if size(&profile.join(encrypted)) > size(&file) + if file.exists() { 100 } else { 0 } {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "They're encrypted"));
        }
        if !file.exists() {
            continue;
        }
        let content: Value = serde_json::from_slice(&fs::read(&file)?)?;
        for (name, root) in content["roots"].as_object().into_iter().flatten() {
            if name == "custom_root" {
                // Opera's own folders. Its start page comes filled.
                root.as_object().into_iter().flatten().filter(|(name, _)| !["speedDial", "trash"].contains(&name.as_str())).for_each(|(_, folder)| gather(folder, &mut all));
            } else if name != "trash" {
                gather(root, &mut all);
            }
        }
    }
    Ok(all)
}

/// Puts bookmarks on the bar of a profile, which may be one that doesn't exist yet.
pub fn chromium_add(browser: Browser, profile: &Path, list: &[Bookmark]) -> io::Result<()> {
    fn nodes(level: &[Entry], now: &str) -> Vec<Value> {
        // The browser numbers them itself.
        let node = |entry: &Entry| match entry {
            Entry::Link(b) => json!({"type": "url", "name": b.name, "url": b.address, "date_added": now}),
            Entry::Folder(name, inside) => json!({"type": "folder", "name": name, "children": nodes(inside, now), "date_added": now, "date_modified": now}),
        };
        level.iter().map(node).collect()
    }
    let file = profile.join(FILES[0].0);
    let mut all: Value = if file.exists() {
        serde_json::from_slice(&fs::read(&file)?)?
    } else {
        let empty = |name: &str| json!({"type": "folder", "name": name, "children": []});
        json!({"version": 1, "roots": {"bookmark_bar": empty("Bookmarks bar"), "other": empty("Other bookmarks"), "synced": empty("Mobile bookmarks")}})
    };
    // Browsers count microseconds since 1601.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros() + 11_644_473_600_000_000;
    let odd = || io::Error::new(io::ErrorKind::InvalidData, "The bookmarks have no bar");
    all.pointer_mut("/roots/bookmark_bar/children").and_then(Value::as_array_mut).ok_or_else(odd)?.extend(nodes(&tree(list), &now.to_string()));
    // These two were about what was in it before. The browser makes them again.
    for old in ["checksum", "sync_metadata"] {
        all.as_object_mut().ok_or_else(odd)?.remove(old);
    }
    // The bookmarks go last, since another try takes them for done.
    show_bar(browser, profile)?;
    // Under this name the browser keeps its own spare copy, and never reads it by itself.
    let encrypted = profile.join(FILES[0].1);
    gone(fs::rename(&encrypted, encrypted.with_added_extension("bak")))?;
    replace(&file, &serde_json::to_vec_pretty(&all)?)
}

/// Turns the bookmark bar on in a profile's settings.
fn show_bar(browser: Browser, profile: &Path) -> io::Result<()> {
    let file = profile.join(SETTINGS);
    let mut all: Value = if file.exists() { serde_json::from_slice(&fs::read(&file)?)? } else { json!({}) };
    let odd = || io::Error::new(io::ErrorKind::InvalidData, "The browser's settings make no sense");
    bar_on(browser, &mut all).ok_or_else(odd)?;
    if let Some(how) = all.pointer_mut("/profile/exit_type") {
        // Otherwise one that was ended in the background says that it crashed.
        *how = json!("Normal");
    }
    replace(&file, &serde_json::to_vec(&all)?)
}

/// Sets what old and new versions call a bookmark bar that's always there. None if `all` isn't settings.
pub fn bar_on(browser: Browser, all: &mut Value) -> Option<()> {
    let mut set = |path: &[&str], value: Value| {
        let mut at = &mut *all;
        for part in path {
            at = at.as_object_mut()?.entry(*part).or_insert_with(|| json!({}));
        }
        *at = value;
        Some(())
    };
    set(&["bookmark_bar", "show_on_all_tabs"], json!(true))?;
    set(&["bookmark_bar", "visibility_state"], json!(0))?;
    if browser == Browser::Vivaldi { set(&["vivaldi", "bookmarks", "bar", "visible"], json!(true)) } else { Some(()) }
}

// ───────────────────────────────────────────────────────────── Firefox

const PLACES: &str = "places.sqlite";

/// The profiles someone has opened. Its installer and updater start Firefox too, out of sight and
/// with profiles of their own, which are in the same list under another heading.
pub fn firefox(data: &Path) -> Vec<PathBuf> {
    let list = fs::read_to_string(data.join("profiles.ini")).unwrap_or_default();
    let (mut all, mut someones) = (Vec::new(), false);
    for line in list.lines().map(str::trim) {
        if let Some(heading) = line.strip_prefix('[') {
            someones = heading.starts_with("Profile");
        } else if let Some(path) = line.strip_prefix("Path=").filter(|_| someones) {
            // A full path stays what it is.
            all.push(data.join(path.replace('/', "\\")));
        }
    }
    all.retain(|profile: &PathBuf| profile.join(PLACES).exists());
    all
}

/// Every address in a profile, without the ones about Firefox that it comes with.
pub fn firefox_saved(profile: &Path, work: &Path) -> io::Result<Vec<String>> {
    // Asking the original would write beside it.
    let copy = |end: &str| (profile.join(format!("{PLACES}{end}")), work.join(format!("{PLACES}{end}")));
    let ask = || {
        fs::create_dir_all(work)?;
        for (from, to) in ["", "-wal"].map(copy) {
            if from.exists() {
                fs::copy(from, to)?;
            }
        }
        win::sqlite(&work.join(PLACES), "SELECT p.url FROM moz_bookmarks b JOIN moz_places p ON p.id = b.fk WHERE b.type = 1")
    };
    let all = ask();
    for (_, to) in ["", "-wal", "-shm"].map(copy) {
        let _ = fs::remove_file(to);
    }
    let its_own = |address: &str| address.starts_with("place:") || ["mozilla.org", "firefox.com"].iter().any(|site| host(address) == *site || host(address).ends_with(&format!(".{site}")));
    Ok(all?.into_iter().filter(|address| !its_own(address)).collect())
}

/// Makes Firefox look for a file with bookmarks again. It remembers that there was none for as long
/// as this folder is there, which it fills anew whenever it's missing.
pub fn firefox_forget(home: &Path, profile: &Path) -> io::Result<()> {
    let local = profile.strip_prefix(home.join("Roaming")).ok().map(|rest| home.join("Local").join(rest));
    for place in [Some(profile.to_owned()), local].into_iter().flatten() {
        gone(fs::remove_dir_all(place.join("startupCache")))?;
    }
    Ok(())
}

/// Something that wasn't there to begin with is as good as removed.
fn gone(removed: io::Result<()>) -> io::Result<()> {
    removed.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A Firefox profile with these bookmarks, as far as they matter here.
    pub fn make_firefox(profile: &Path, addresses: &[&str]) {
        fs::create_dir_all(profile).unwrap();
        let file = profile.join(PLACES);
        win::sqlite(&file, "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT)").unwrap();
        win::sqlite(&file, "CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER)").unwrap();
        win::sqlite(&file, "INSERT INTO moz_bookmarks (type) VALUES (2)").unwrap();
        for address in addresses {
            win::sqlite(&file, &format!("INSERT INTO moz_places (url) VALUES ('{address}')")).unwrap();
            win::sqlite(&file, "INSERT INTO moz_bookmarks (type, fk) SELECT 1, MAX(id) FROM moz_places").unwrap();
        }
        // One that was visited, not saved.
        win::sqlite(&file, "INSERT INTO moz_places (url) VALUES ('https://visited.example/')").unwrap();
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pm installer {name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn list() -> Vec<Bookmark> {
        let mark = |name: &str, address: &str, folder: &str| Bookmark { name: name.into(), address: address.into(), folder: folder.into() };
        vec![mark("ব্যাংক", "https://bank.example/", ""), mark("Tax", "https://tax.example/", "Money")]
    }

    #[test]
    fn adds_to_a_profile_and_keeps_the_rest() {
        let dir = folder("profile");
        let profile = dir.join("Default");
        fs::create_dir_all(&profile).unwrap();
        fs::create_dir_all(dir.join("Profile 2")).unwrap();
        fs::create_dir_all(dir.join("System Profile")).unwrap();
        for of in ["Default", "Profile 2", "System Profile"] {
            fs::write(dir.join(of).join("Preferences"), r#"{"bookmark_bar": {"show_on_all_tabs": false, "show_apps_shortcut": true}, "profile": {"exit_type": "Crashed", "name": "R"}, "big": 13405000000000000}"#).unwrap();
        }
        assert_eq!(chromium(&dir), [profile.clone(), dir.join("Profile 2")]);
        assert!(chromium_saved(&profile).unwrap().is_empty());

        // What Opera and Vivaldi come with doesn't count, and it stays.
        let before = json!({"version": 1, "checksum": "x", "sync_metadata": "y", "roots": {
            "bookmark_bar": {"type": "folder", "children": [{"type": "url", "name": "Shop", "url": "https://partner.example/", "meta_info": {"Partner": "b"}}]},
            "other": {"type": "folder", "children": []}, "synced": {"type": "folder", "children": []},
            "custom_root": {"speedDial": {"type": "folder", "children": [{"type": "url", "url": "https://dial.example/"}]}, "userRoot": {"type": "folder", "children": []}}}});
        fs::write(profile.join("Bookmarks"), before.to_string()).unwrap();
        fs::write(profile.join("EncryptedBookmarks2"), "?").unwrap();
        assert!(chromium_saved(&profile).unwrap().is_empty());
        chromium_add(Browser::Edge, &profile, &list()).unwrap();
        assert_eq!(chromium_saved(&profile).unwrap(), ["https://bank.example/", "https://tax.example/"]);
        assert!(!profile.join("EncryptedBookmarks2").exists(), "the browser would read that one instead");
        assert_eq!(fs::read(profile.join("EncryptedBookmarks2.bak")).unwrap(), b"?", "but nothing is thrown away");
        let read = |file: &str| serde_json::from_slice::<Value>(&fs::read(profile.join(file)).unwrap()).unwrap();
        let (marks, settings) = (read("Bookmarks"), read("Preferences"));
        println!("{marks:#}");
        let bar = &marks["roots"]["bookmark_bar"]["children"];
        assert_eq!((&bar[0]["name"], &bar[1]["name"], &bar[2]["name"], &bar[2]["children"][0]["name"]), (&json!("Shop"), &json!("ব্যাংক"), &json!("Money"), &json!("Tax")));
        assert!(marks.get("checksum").is_none() && marks.get("sync_metadata").is_none() && marks["roots"]["custom_root"] == before["roots"]["custom_root"]);
        assert_eq!(settings["bookmark_bar"], json!({"show_on_all_tabs": true, "visibility_state": 0, "show_apps_shortcut": true}));
        assert_eq!((&settings["profile"], &settings["big"]), (&json!({"exit_type": "Normal", "name": "R"}), &json!(13405000000000000u64)));

        // One that doesn't exist yet, and ones that can't be read.
        let new = dir.join("New\\Default");
        chromium_add(Browser::Vivaldi, &new, &list()).unwrap();
        assert!(fs::read_to_string(new.join("Preferences")).unwrap().contains(r#""vivaldi":{"bookmarks":{"bar":{"visible":true}}}"#));
        assert_eq!((chromium_saved(&new).unwrap().len(), chromium(&dir.join("New"))), (2, vec![new.clone()]));
        fs::write(new.join("EncryptedAccountBookmarks2"), "?").unwrap();
        assert!(chromium_saved(&new).is_err());
        fs::remove_file(new.join("EncryptedAccountBookmarks2")).unwrap();
        let size = fs::metadata(new.join("Bookmarks")).unwrap().len() as usize;
        fs::write(new.join("EncryptedBookmarks2"), vec![7; size + 31]).unwrap();
        assert_eq!(chromium_saved(&new).unwrap().len(), 2, "both say the same");
        fs::write(new.join("EncryptedBookmarks2"), vec![7; size + 31 + 180]).unwrap();
        assert!(chromium_saved(&new).is_err(), "there's more in the encrypted one");
        fs::write(profile.join("Bookmarks"), "{").unwrap();
        assert!(chromium_saved(&profile).is_err() && chromium_add(Browser::Edge, &profile, &list()).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tells_a_person_from_firefoxs_own_tasks() {
        let home = folder("firefox home");
        let data = home.join("Roaming\\Mozilla\\Firefox");
        fs::create_dir_all(&data).unwrap();
        // What the installer leaves behind before anyone opened it.
        fs::write(data.join("profiles.ini"), "[BackgroundTasksProfiles]\r\nMozillaBackgroundTask-308046B0AF4A39CB-defaultagent=ab.MozillaBackgroundTask\r\n\r\n[General]\r\nStartWithLastProfile=1\r\n").unwrap();
        assert!(firefox(&data).is_empty());
        let elsewhere = home.join("Elsewhere");
        let list = format!("[Install308046B0AF4A39CB]\nDefault=Profiles/a.default\n\n[Profile1]\nName=x\nIsRelative=0\nPath={}\n\n[Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/a.default\n", elsewhere.display());
        fs::write(data.join("profiles.ini"), list).unwrap();
        assert!(firefox(&data).is_empty(), "nothing was opened yet");

        let (first, work) = (data.join("Profiles\\a.default"), home.join("work"));
        make_firefox(&first, &["https://support.mozilla.org/products/firefox", "https://www.mozilla.org/about/", "place:sort=8"]);
        make_firefox(&elsewhere, &["https://www.firefox.com/", "https://notmozilla.org/"]);
        assert_eq!(firefox(&data), [elsewhere.clone(), first.clone()]);
        assert!(firefox_saved(&first, &work).unwrap().is_empty());
        assert_eq!(firefox_saved(&elsewhere, &work).unwrap(), ["https://notmozilla.org/"]);
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0, "copies are deleted");
        fs::write(first.join(PLACES), "This isn't a database, only something that is long enough to look like one at first.").unwrap();
        assert!(firefox_saved(&first, &work).is_err());

        let cache = home.join("Local\\Mozilla\\Firefox\\Profiles\\a.default\\startupCache");
        fs::create_dir_all(&cache).unwrap();
        firefox_forget(&home, &first).unwrap();
        firefox_forget(&home, &elsewhere).unwrap();
        assert!(!cache.exists() && cache.parent().unwrap().exists() && first.exists());
        fs::remove_dir_all(&home).unwrap();
    }
}
