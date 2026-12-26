//! Wallpapers: pairs of pictures, one for the desktop and one for the lock screen. Every PC gets one
//! of them by chance, once. Both are set the way someone would do it in Settings, so the PC's owner
//! can change them like any others. No policy is involved, since that would lock them.

use crate::{
    book::{Folders, new_id},
    files::{self, Record},
    shell,
    shop::Places,
    steps::Came,
    trouble::Trouble,
    win,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::hash_map::RandomState,
    fs,
    hash::{BuildHasher, Hasher},
    io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

/// The two places for a picture, in the order they're in everywhere.
pub const PLACES: [&str; 2] = ["Desktop", "Lock screen"];
const STEMS: [&str; 2] = ["desktop", "lock"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wallpaper {
    /// Its folder inside `wallpapers`.
    pub id: String,
    /// What the first picture was called.
    pub name: String,
    /// The pictures inside that folder. One of them can be missing, and then a PC keeps its own.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub desktop: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lock: String,
    pub files: Vec<Record>,
}

impl Wallpaper {
    fn names(&self) -> [&String; 2] {
        [&self.desktop, &self.lock]
    }

    pub fn pair(&self, folders: &Folders) -> Pair {
        Pair { id: self.id.clone(), pictures: self.names().map(|name| (!name.is_empty()).then(|| folders.wallpaper(&self.id).join(name))) }
    }
}

/// One as its page has it. Its pictures are on the drive, or wherever they were picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pair {
    /// Empty for a new one.
    pub id: String,
    pub pictures: [Option<PathBuf>; 2],
}

impl Pair {
    pub fn blank(&self) -> bool {
        self.pictures.iter().all(Option::is_none)
    }
}

/// Copies new pictures to the drive. What they replace stays until the list is saved and `tidy`
/// is called.
pub fn keep(pairs: &[Pair], had: &[Wallpaper], folders: &Folders) -> Result<Vec<Wallpaper>, Trouble> {
    let mut all: Vec<Wallpaper> = Vec::new();
    for pair in pairs.iter().filter(|p| !p.blank()) {
        let old = had.iter().find(|w| w.id == pair.id);
        if let Some(same) = old.filter(|w| w.pair(folders) == *pair) {
            all.push(same.clone());
            continue;
        }
        let first = pair.pictures.iter().flatten().next().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut new = match old {
            Some(old) => Wallpaper { id: old.id.clone(), name: old.name.clone(), ..Wallpaper::default() },
            None => Wallpaper { id: new_id(&first, had.iter().chain(&all).map(|w| w.id.as_str())), name: first, ..Wallpaper::default() },
        };
        let dir = folders.wallpaper(&new.id);
        for (place, from) in pair.pictures.iter().enumerate().filter_map(|(i, p)| Some((i, p.as_ref()?))) {
            let kept = old.and_then(|old| old.files.iter().find(|r| *from == dir.join(&r.path)));
            let record = match kept {
                Some(record) => record.clone(),
                None => {
                    let kind = from.extension().unwrap_or_default().to_string_lossy().to_lowercase();
                    let name = (1..).map(|n| if n == 1 { format!("{}.{kind}", STEMS[place]) } else { format!("{}-{n}.{kind}", STEMS[place]) }).find(|name| !dir.join(name).exists()).unwrap();
                    let to = dir.join(&name);
                    let (sha256, size) = fs::create_dir_all(&dir).and_then(|()| files::copy(from, &to, &mut |_| true)).map_err(|e| {
                        let _ = fs::remove_file(&to);
                        Trouble::io("Couldn't copy a picture to the drive", &e).path("From", from).path("To", &to)
                    })?;
                    Record { path: name, size, sha256 }
                }
            };
            *(if place == 0 { &mut new.desktop } else { &mut new.lock }) = record.path.clone();
            new.files.push(record);
        }
        all.push(new);
    }
    Ok(all)
}

/// Deletes pictures from the drive that aren't on the list.
pub fn tidy(list: &[Wallpaper], folders: &Folders) {
    for dir in fs::read_dir(folders.root.join("wallpapers")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        match list.iter().find(|w| dir.file_name().is_some_and(|name| name == w.id.as_str())) {
            None => _ = files::clear(&dir),
            Some(wall) => {
                let extra = fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| !wall.files.iter().any(|r| e.file_name() == r.path.as_str()));
                extra.for_each(|e| _ = fs::remove_file(e.path()));
            }
        }
    }
    // Only if nothing's left in it.
    let _ = fs::remove_dir(folders.root.join("wallpapers"));
}

// ───────────────────────────────────────────────────────────── on a PC

/// How it was before.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Was {
    pub desktop: Option<Before>,
    pub lock: Option<Before>,
    /// Whether Windows changed the lock screen by itself every day.
    pub spotlight: Option<u32>,
}

/// One of the two places.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
    pub picture: String,
    /// What Windows said the picture is once ours was set. If it says something else now, someone
    /// chose another one.
    pub ours: String,
    /// How the desktop's was laid out: `WallpaperStyle` and `TileWallpaper`.
    pub layout: [String; 2],
}

/// The pictures themselves, by place, with what kind of file each is.
type Pictures = [Option<(Vec<u8>, String)>; 2];

/// One pair for one PC, read from the drive while that's still plugged in.
pub struct Wall {
    wallpaper: Wallpaper,
    folders: Folders,
    read: OnceLock<Result<Pictures, Trouble>>,
}

/// The folder with the pictures, inside the one with the shop's details.
const PLACE: &str = "wallpaper";
const LAYOUT: [(&str, &str); 2] = [("WallpaperStyle", "10"), ("TileWallpaper", "0")];
const DESKTOP: &str = "Control Panel\\Desktop";
/// Where Windows keeps whether the lock screen shows a new picture every day.
const DAILY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager";
const ROTATES: &str = "RotatingLockScreenEnabled";

impl Wall {
    /// Any one of them.
    pub fn any(all: &[Wallpaper], folders: &Folders) -> Option<Arc<Wall>> {
        let chance = RandomState::new().build_hasher().finish() as usize;
        let wallpaper = all.get(chance.checked_rem(all.len())?)?.clone();
        Some(Arc::new(Wall { wallpaper, folders: folders.clone(), read: OnceLock::new() }))
    }

    /// Reads the pictures, unless that's been done.
    pub fn read(&self) -> &Result<Pictures, Trouble> {
        self.read.get_or_init(|| {
            let mut all = Pictures::default();
            for (to, name) in all.iter_mut().zip(self.wallpaper.names()).filter(|(_, name)| !name.is_empty()) {
                let file = self.folders.wallpaper(&self.wallpaper.id).join(name);
                let data = fs::read(&file).map_err(|e| Trouble::io("The wallpaper couldn't be read", &e).path("File", &file))?;
                *to = Some((data, file.extension().unwrap_or_default().to_string_lossy().into_owned()));
            }
            Ok(all)
        })
    }

    /// Sets both, each only once on a PC.
    pub fn put(&self, to: &Places) -> Result<Came, Trouble> {
        if !to.mine() {
            return Ok(Came::left("Another account is signed in, so its desktop stays as it is"));
        }
        let pictures = self.read().as_ref().map_err(Trouble::clone)?;
        let before = to.placed().wall;
        let have = [before.desktop.is_some(), before.lock.is_some()];
        let mut set = Vec::new();
        for (place, (data, kind)) in pictures.iter().enumerate().filter(|(i, _)| !have[*i]).filter_map(|(i, p)| Some((i, p.as_ref()?))) {
            // Windows remembers pictures by their file, so another picture needs another name.
            let hash = files::hash(&data[..], None, &mut |_| true).map(|(hash, _)| hash).unwrap_or_default();
            let file = to.inside(PLACE).join(format!("{}-{}.{kind}", STEMS[place], hash.get(..8).unwrap_or_default()));
            fs::create_dir_all(to.inside(PLACE)).and_then(|()| fs::write(&file, data)).map_err(|e| Trouble::io("The wallpaper couldn't be copied to this PC", &e).path("File", &file))?;
            if place == 0 { set_desktop(&file, to)? } else { set_lock(&file, to)? }
            set.push(["the desktop", "the lock screen"][place]);
        }
        Ok(if set.is_empty() { Came::left("This PC got one before") } else { Came::done(format!("Set for {}", set.join(" and "))) })
    }
}

fn pretend(to: &Places, name: &str) -> Option<PathBuf> {
    to.pretend.as_ref().map(|pc| pc.join(name))
}

fn desktop(to: &Places) -> String {
    match pretend(to, "wallpaper.txt") {
        Some(file) => fs::read_to_string(file).unwrap_or_else(|_| "C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg".into()),
        None => win::wallpaper(),
    }
}

fn show_desktop(picture: &str, to: &Places) -> io::Result<()> {
    match pretend(to, "wallpaper.txt") {
        Some(file) => fs::write(file, picture),
        None => win::set_wallpaper(picture),
    }
}

fn set_desktop(file: &Path, to: &Places) -> Result<(), Trouble> {
    let failed = |e: io::Error| Trouble::io("The wallpaper couldn't be set", &e).path("File", file);
    let key = to.personal(DESKTOP).map_err(failed)?;
    let layout = LAYOUT.map(|(name, _)| key.get_value::<String, _>(name).unwrap_or_default());
    let ours = file.display().to_string();
    let was = Before { picture: desktop(to), ours: ours.clone(), layout };
    // So that it fills any screen without being stretched.
    LAYOUT.iter().try_for_each(|(name, value)| key.set_value(name, value)).map_err(failed)?;
    show_desktop(&ours, to).map_err(failed)?;
    to.note_down(|placed| placed.wall.desktop = Some(was))
}

/// What the lock screen shows now, and what it showed before `picture` was set, if there's one.
fn lock(picture: Option<&Path>, to: &Places) -> Result<[String; 2], Trouble> {
    const WHAT: &str = "The lock screen picture couldn't be set";
    if let Some(file) = pretend(to, "lock screen.txt") {
        let was = fs::read_to_string(&file).unwrap_or_else(|_| "C:\\Windows\\Web\\Screen\\img100.jpg".into());
        let Some(picture) = picture else { return Ok([was.clone(), was]) };
        let now = picture.display().to_string();
        let refused = file.with_extension("refused").exists();
        let done = if refused { Err(io::ErrorKind::PermissionDenied.into()) } else { fs::write(&file, &now) };
        return done.map(|()| [now, was]).map_err(|e| Trouble::io(WHAT, &e));
    }
    let change = picture.map_or(String::new(), |picture| {
        format!(
            "$file = $open.Invoke($null, @([Windows.Storage.StorageFile]::GetFileFromPathAsync({}))).GetAwaiter().GetResult()\n$null = $set.Invoke($null, @($lock::SetImageFileAsync($file))).GetAwaiter().GetResult()",
            shell::quote(picture.display())
        )
    });
    let script = format!(
        r#"Add-Type -AssemblyName System.Runtime.WindowsRuntime
$lock = [Windows.System.UserProfile.LockScreen, Windows.System.UserProfile, ContentType = WindowsRuntime]
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
$ways = [WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 }}
$open = @($ways | Where-Object {{ $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0].MakeGenericMethod([Windows.Storage.StorageFile])
$set = @($ways | Where-Object {{ $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction' }})[0]
"was=$($lock::OriginalImageFile.LocalPath)"
{change}
"now=$($lock::OriginalImageFile.LocalPath)""#
    );
    let out = shell::run_within(&script, &to.inside("work"), Duration::from_secs(60)).map_err(|e| Trouble::io("PowerShell didn't start", &e))?;
    let _ = fs::remove_dir(to.inside("work"));
    let said = |name: &str| out.text.lines().find_map(|l| l.strip_prefix(name)).unwrap_or_default().trim().to_owned();
    if out.code == 0 && !out.stopped {
        return Ok([said("now="), said("was=")]);
    }
    let why = if out.stopped { "Windows gave no reply in a minute." } else { "Windows didn't take it. That can happen on a Windows that isn't activated, or where someone else manages the PC." };
    Err(Trouble::new(WHAT, why, "Set it in Settings, Personalization, Lock screen. The picture is in the folder below.").path("Picture", picture.unwrap_or(Path::new(""))).fact("Windows build", win::build()).fact("Windows says", out.text))
}

fn set_lock(file: &Path, to: &Places) -> Result<(), Trouble> {
    let [ours, picture] = lock(Some(file), to)?;
    // Otherwise Windows puts its own picture of the day over it.
    let key = to.personal(DAILY);
    let daily = key.as_ref().ok().map(|key| key.get_value::<u32, _>(ROTATES).unwrap_or(1)).filter(|on| *on != 0);
    if let (Ok(key), Some(_)) = (&key, daily) {
        let _ = key.set_value(ROTATES, &0u32);
    }
    to.note_down(|placed| {
        placed.wall.lock = Some(Before { picture, ours, ..Before::default() });
        placed.wall.spotlight = daily;
    })
}

/// Puts back what was there, unless someone chose another picture since.
pub fn undo(was: &Was, to: &Places) -> Result<(), Trouble> {
    if !to.mine() {
        return Ok(());
    }
    if let Some(before) = was.desktop.as_ref().filter(|b| desktop(to).eq_ignore_ascii_case(&b.ours)) {
        let failed = |e: io::Error| Trouble::io("The wallpaper couldn't be put back", &e).path("Picture", Path::new(&before.picture));
        let key = to.personal(DESKTOP).map_err(failed)?;
        for ((name, _), value) in LAYOUT.iter().zip(&before.layout) {
            let _ = if value.is_empty() { key.delete_value(name) } else { key.set_value(name, value) };
        }
        show_desktop(&before.picture, to).map_err(failed)?;
    }
    let Some(before) = &was.lock else { return Ok(()) };
    let [now, _] = lock(None, to)?;
    if !now.eq_ignore_ascii_case(&before.ours) {
        return Ok(());
    }
    let old = Path::new(&before.picture);
    if to.pretend.is_some() || old.is_file() {
        lock(Some(old), to)?;
    }
    if let (Some(on), Ok(key)) = (was.spotlight, to.personal(DAILY)) {
        let _ = key.set_value(ROTATES, &on);
    }
    Ok(())
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;
    use crate::queue::tests::{Clean, pretend_pc};

    #[test]
    fn pairs_are_kept_on_the_drive() {
        let root = std::env::temp_dir().join(format!("pm installer walls-{}", std::process::id()));
        let _clean = Clean(root.clone(), "Software\\PM Installer Test walls".into());
        let folders = Folders { root: root.join("drive"), work: root.join("work") };
        let picture = |name: &str| {
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join(name), name).unwrap();
            Some(root.join(name))
        };
        let on_drive = || {
            let mut all: Vec<String> = files::list(&folders.root).unwrap().iter().map(|p| p.display().to_string()).collect();
            all.sort();
            all
        };
        let pairs = [Pair { pictures: [picture("Blue Hills.JPG"), picture("night.png")], ..Pair::default() }, Pair::default(), Pair { pictures: [None, picture("Lake.jpg")], ..Pair::default() }];
        let first = keep(&pairs, &[], &folders).unwrap();
        tidy(&first, &folders);
        assert_eq!(first.iter().map(|w| (w.id.as_str(), w.name.as_str(), w.desktop.as_str(), w.lock.as_str())).collect::<Vec<_>>(), [("blue-hills", "Blue Hills", "desktop.jpg", "lock.png"), ("lake", "Lake", "", "lock.jpg")]);
        assert_eq!(on_drive(), ["wallpapers\\blue-hills\\desktop.jpg", "wallpapers\\blue-hills\\lock.png", "wallpapers\\lake\\lock.jpg"]);

        // One picture is replaced, the other pair goes. Until it's saved, nothing old is touched.
        let mut pair = first[0].pair(&folders);
        pair.pictures[0] = picture("Sea.jpg");
        let second = keep(&[pair], &first, &folders).unwrap();
        assert_eq!(on_drive().len(), 4);
        tidy(&second, &folders);
        assert_eq!((second[0].desktop.as_str(), second[0].files.len(), &second[0].files[1]), ("desktop-2.jpg", 2, &first[0].files[1]));
        assert_eq!(on_drive(), ["wallpapers\\blue-hills\\desktop-2.jpg", "wallpapers\\blue-hills\\lock.png"]);
        assert_eq!(keep(&[second[0].pair(&folders)], &second, &folders).unwrap(), second);
        let gone = Pair { pictures: [Some(root.join("gone.jpg")), None], ..Pair::default() };
        assert_eq!(keep(&[gone], &second, &folders).unwrap_err().what, "Couldn't copy a picture to the drive");
        tidy(&[], &folders);
        assert!(!folders.root.join("wallpapers").exists());
    }

    #[test]
    fn a_pc_gets_one_pair_and_its_own_back() {
        let root = std::env::temp_dir().join(format!("pm installer wall-{}", std::process::id()));
        let key = format!("Software\\PM Installer Test wall-{}", std::process::id());
        let _clean = Clean(root.clone(), key.clone());
        let folders = Folders { root: root.join("drive"), work: root.join("work") };
        let (to, pc) = (pretend_pc(&root, &key), root.join("this pc"));
        fs::create_dir_all(&pc).unwrap();
        let file = |name: &str| {
            fs::write(root.join(name), name).unwrap();
            Some(root.join(name))
        };
        let all = keep(&[Pair { pictures: [file("a.jpg"), file("b.jpg")], ..Pair::default() }], &[], &folders).unwrap();
        assert!(Wall::any(&[], &folders).is_none());
        let wall = Wall::any(&all, &folders).unwrap();
        assert!(wall.read().is_ok());
        // The drive is gone by the time they're needed.
        fs::remove_dir_all(&folders.root).unwrap();
        let read = |name: &str| fs::read_to_string(pc.join(name)).unwrap_or_default();
        let layout = |name: &str| to.personal(DESKTOP).unwrap().get_value::<String, _>(name).ok();
        to.personal(DESKTOP).unwrap().set_value(LAYOUT[0].0, &"2").unwrap();

        // The lock screen is refused at first. Another try does only that.
        fs::write(pc.join("lock screen.refused"), "").unwrap();
        assert_eq!(wall.put(&to).unwrap_err().what, "The lock screen picture couldn't be set");
        assert!(read("wallpaper.txt").contains("Shop details\\wallpaper\\desktop-") && layout("WallpaperStyle").as_deref() == Some("10"));
        fs::remove_file(pc.join("lock screen.refused")).unwrap();
        assert_eq!(wall.put(&to).unwrap().said, "Set for the lock screen");
        let shown = read("lock screen.txt");
        assert_eq!(fs::read_to_string(&shown).unwrap(), "b.jpg");
        let again = wall.put(&to).unwrap();
        assert!(!again.done && again.said == "This PC got one before");

        to.clear().unwrap();
        assert_eq!((read("wallpaper.txt").as_str(), read("lock screen.txt").as_str()), ("C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg", "C:\\Windows\\Web\\Screen\\img100.jpg"));
        assert_eq!((layout("WallpaperStyle").as_deref(), layout("TileWallpaper"), to.used()), (Some("2"), None, false));
        assert_eq!(to.personal(DAILY).unwrap().get_value::<u32, _>(ROTATES).ok(), Some(1));

        // What the owner chose since stays.
        assert_eq!(wall.put(&to).unwrap().said, "Set for the desktop and the lock screen");
        fs::write(pc.join("wallpaper.txt"), "C:\\own.jpg").unwrap();
        fs::write(pc.join("lock screen.txt"), "C:\\own lock.jpg").unwrap();
        to.clear().unwrap();
        assert_eq!((read("wallpaper.txt").as_str(), read("lock screen.txt").as_str()), ("C:\\own.jpg", "C:\\own lock.jpg"));

        fs::write(pc.join("another account"), "").unwrap();
        assert!(!wall.put(&to).unwrap().done && !to.used());
    }
}
