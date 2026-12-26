//! The shop's own details, left on every PC it sets up: a contact card that opens from the
//! desktop and the Start menu, and the support lines in Windows' Settings, System, About.
//!
//! Nothing here runs in the background. It's one folder, two shortcuts and four registry values.
//! The folder also has a note of everything else that was changed on the PC, so all of it can be
//! taken away again at once.

use crate::{book::Folders, files, setup, shell, sites, speed, trouble::Trouble, walls, win};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use winreg::{RegKey, enums::*};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shop {
    pub name: String,
    pub phone: String,
    pub website: String,
    pub email: String,
    pub address: String,
    pub hours: String,
    /// Filled in, but not left on PCs for now.
    pub paused: bool,
}

impl Shop {
    pub fn trimmed(mut self) -> Shop {
        for text in [&mut self.name, &mut self.phone, &mut self.website, &mut self.email, &mut self.address, &mut self.hours] {
            *text = text.trim().to_owned();
        }
        self
    }

    pub fn is_empty(&self) -> bool {
        self.name.trim().is_empty()
    }

    /// Whether there's something for a card, but no name to put on it.
    pub fn nameless(&self) -> bool {
        self.is_empty() && Shop { paused: false, ..self.clone().trimmed() } != Shop::default()
    }

    /// The website as a full address, whichever way it was typed.
    fn link(&self) -> String {
        let site = self.website.trim();
        let lower = site.to_lowercase();
        if site.is_empty() || lower.starts_with("https://") || lower.starts_with("http://") { site.to_owned() } else { format!("https://{site}") }
    }
}

/// A logo in the two forms Windows and browsers want.
#[derive(Clone, Debug, PartialEq)]
pub struct Logo {
    pub ico: Vec<u8>,
    pub png: Vec<u8>,
}

/// Where the logo is kept on the drive.
pub fn logo_file(folders: &Folders) -> PathBuf {
    folders.root.join("shop\\logo.ico")
}

impl Logo {
    fn load(folders: &Folders) -> Option<Logo> {
        let ico = logo_file(folders);
        Some(Logo { png: fs::read(ico.with_extension("png")).ok()?, ico: fs::read(ico).ok()? })
    }

    pub fn save(&self, folders: &Folders) -> Result<(), Trouble> {
        let ico = logo_file(folders);
        let failed = |e: io::Error| Trouble::io("Couldn't save the logo", &e).path("File", &ico);
        fs::create_dir_all(ico.parent().unwrap()).map_err(failed)?;
        fs::write(&ico, &self.ico).map_err(failed)?;
        fs::write(ico.with_extension("png"), &self.png).map_err(failed)
    }

    /// Reads any picture Windows can open.
    pub fn from_picture(picture: &Path, work: &Path) -> Result<Logo, Trouble> {
        const SIDES: [u32; 4] = [256, 48, 32, 16];
        let dir = work.join(format!("logo-{}", std::process::id()));
        let failed = |e: io::Error| Trouble::io("Couldn't prepare the logo", &e).path("Folder", &dir);
        fs::create_dir_all(&dir).map_err(failed)?;
        let script = format!(
            r#"Add-Type -AssemblyName System.Drawing
$from = [Drawing.Image]::FromFile({})
foreach ($side in 256, 48, 32, 16) {{
    $to = New-Object Drawing.Bitmap $side, $side
    $g = [Drawing.Graphics]::FromImage($to)
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.PixelOffsetMode = 'HighQuality'
    $fit = [Math]::Min($side / $from.Width, $side / $from.Height)
    $w = $from.Width * $fit
    $h = $from.Height * $fit
    $g.DrawImage($from, [Drawing.RectangleF]::new(($side - $w) / 2, ($side - $h) / 2, $w, $h))
    $g.Dispose()
    $to.Save((Join-Path {} "$side.png"), [Drawing.Imaging.ImageFormat]::Png)
    $to.Dispose()
}}
$from.Dispose()"#,
            shell::quote(picture.display()),
            shell::quote(dir.display())
        );
        let result = shell::run(&script, work, &AtomicBool::new(false)).map_err(|e| Trouble::io("PowerShell didn't start", &e)).and_then(|out| {
            let pictures: Vec<Vec<u8>> = SIDES.iter().filter_map(|s| fs::read(dir.join(format!("{s}.png"))).ok()).collect();
            if out.code != 0 || pictures.len() != SIDES.len() {
                return Err(unusable(picture).fact("Windows says", out.text));
            }
            Ok(Logo { ico: ico(&SIDES, &pictures), png: pictures[0].clone() })
        });
        let _ = files::clear(&dir);
        result
    }
}

/// What to say about a picture that Windows can't open.
pub fn unusable(picture: &Path) -> Trouble {
    Trouble::new("That picture can't be used", "Windows couldn't open it. It may be damaged, or a different kind of file than its name says.", "Open it in Paint, save it as PNG and choose that file.").path("File", picture)
}

/// An .ico file is a short table followed by the pictures, which may be PNGs.
pub fn ico(sides: &[u32], pictures: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0, pictures.len() as u8, 0];
    let mut at = 6 + 16 * pictures.len() as u32;
    for (side, picture) in sides.iter().zip(pictures) {
        // 256 is written as 0.
        out.extend([*side as u8, *side as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((picture.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        at += picture.len() as u32;
    }
    pictures.iter().for_each(|p| out.extend(p));
    out
}

/// Where the details go on a PC.
#[derive(Clone)]
pub struct Places {
    /// The card's own folder.
    folder: PathBuf,
    /// Folders that get a shortcut to it.
    shortcuts: [PathBuf; 2],
    /// Portable apps get a folder each in here.
    pub programs: PathBuf,
    /// What removes them again, where only administrators can change it.
    pub removers: PathBuf,
    /// Windows' list of installed apps, in the registry.
    pub list: String,
    /// The registry keys are the whole PC's, not one user's.
    pub machine: bool,
    key: String,
    /// The folder that stands in for this PC, in a development build.
    pub pretend: Option<PathBuf>,
}

impl Places {
    /// This PC, for all its users. A development build only ever gets a pretend one.
    pub fn here() -> Places {
        #[cfg(feature = "dev")]
        {
            let pc = std::env::var_os("PM_INSTALLER_PC").map_or_else(|| std::env::temp_dir().join("pm installer pretend pc"), PathBuf::from);
            Places::pretend(&pc, "Software\\PM Installer demo PC")
        }
        #[cfg(not(feature = "dev"))]
        {
            let folder = |name: &str, usual: &str| std::env::var_os(name).map_or_else(|| PathBuf::from(usual), PathBuf::from);
            let data = folder("ProgramData", "C:\\ProgramData");
            Places {
                folder: data.join("Shop details"),
                shortcuts: [folder("PUBLIC", "C:\\Users\\Public").join("Desktop"), data.join("Microsoft\\Windows\\Start Menu\\Programs")],
                // Any user can write to a folder here, so the apps can keep their settings.
                programs: PathBuf::from(std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\").join("Portable apps"),
                removers: folder("ProgramFiles", "C:\\Program Files").join("Portable apps"),
                list: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall".into(),
                machine: true,
                key: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\OEMInformation".into(),
                pretend: None,
            }
        }
    }

    #[cfg(feature = "dev")]
    pub fn pretend(pc: &Path, key: &str) -> Places {
        let list = std::env::var("PM_INSTALLER_UNINSTALL_KEY").unwrap_or_else(|_| format!("{key}\\list"));
        Places { folder: pc.join("Shop details"), shortcuts: [pc.join("Desktop"), pc.join("Start menu")], programs: pc.join("Portable apps"), removers: pc.join("Program Files\\Portable apps"), list, machine: false, key: key.into(), pretend: Some(pc.to_owned()) }
    }

    /// Where the shortcuts called `name` go.
    pub fn links(&self, name: &str) -> Vec<PathBuf> {
        self.shortcuts.iter().map(|dir| dir.join(format!("{name}.lnk"))).collect()
    }

    /// Folders that programs put shortcuts to themselves in, the Start menu first, and whether to
    /// look in the folders inside too. The folder above `Programs` is left out on purpose: Windows'
    /// own list and search pass over what's there, which is where SumatraPDF 3.6.1 puts its shortcut.
    pub fn link_folders(&self) -> Vec<(PathBuf, bool)> {
        let [desktop, start] = self.shortcuts.clone();
        if self.pretend.is_some() {
            return vec![(start, true), (desktop, false)];
        }
        let own = |name: &str, rest: &str| std::env::var_os(name).map(|dir| PathBuf::from(dir).join(rest));
        let all = [(Some(start), true), (own("APPDATA", "Microsoft\\Windows\\Start Menu\\Programs"), true), (Some(desktop), false), (own("USERPROFILE", "Desktop"), false)];
        all.into_iter().filter_map(|(dir, inside)| Some((dir?, inside))).collect()
    }

    /// The folder in the Start menu whose contents start with Windows.
    pub fn startup_folder(&self, shared: bool) -> Option<PathBuf> {
        match &self.pretend {
            _ if shared => Some(self.shortcuts[1].join("Startup")),
            Some(pc) => Some(pc.join("My Startup")),
            None => std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup")),
        }
    }

    pub fn card(&self) -> PathBuf {
        self.folder.join("contact.html")
    }

    /// A folder for what belongs to it.
    pub fn inside(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// The desktop that all users of the PC share.
    pub fn desktop(&self) -> &Path {
        &self.shortcuts[0]
    }

    fn note(&self) -> PathBuf {
        self.folder.join("placed.toml")
    }

    pub fn placed(&self) -> Placed {
        fs::read_to_string(self.note()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    /// Adds something to the note.
    pub fn note_down(&self, change: impl FnOnce(&mut Placed)) -> Result<(), Trouble> {
        let mut placed = self.placed();
        change(&mut placed);
        let note = self.note();
        let write = || {
            let text = toml::to_string(&placed).map_err(io::Error::other)?;
            if toml::to_string(&Placed::default()).is_ok_and(|nothing| nothing == text) {
                // Everything is back as it was, so there's nothing to know any more.
                let _ = fs::remove_file(&note);
                let _ = fs::remove_dir(&self.folder);
                return Ok(());
            }
            fs::create_dir_all(&self.folder)?;
            fs::write(&note, text)
        };
        write().map_err(|e| Trouble::io("Couldn't write down what was changed on this PC", &e).path("File", &note))
    }

    /// Whether anything on this PC was put there or changed.
    pub fn used(&self) -> bool {
        self.note().exists()
    }

    fn support(&self, access: u32) -> io::Result<RegKey> {
        self.open(&self.key, access)
    }

    /// A registry key to write to.
    pub fn key(&self, path: &str) -> io::Result<RegKey> {
        self.open(path, KEY_READ | KEY_WRITE)
    }

    /// One of the user's own settings.
    pub fn personal(&self, path: &str) -> io::Result<RegKey> {
        let path = if self.pretend.is_some() { format!("{}\\personal\\{path}", self.key) } else { path.to_owned() };
        RegKey::predef(HKEY_CURRENT_USER).create_subkey(path).map(|(k, _)| k)
    }

    /// One of the settings that all users of this PC share.
    pub fn shared(&self, path: &str) -> io::Result<RegKey> {
        if self.pretend.is_some() { self.key(&format!("{}\\shared\\{path}", self.key)) } else { self.key(path) }
    }

    /// Either of them, only to read it. None if there's no such key.
    pub fn look(&self, shared: bool, path: &str) -> Option<RegKey> {
        let root = if shared && self.machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        let path = if self.pretend.is_some() { format!("{}\\{}\\{path}", self.key, if shared { "shared" } else { "personal" }) } else { path.to_owned() };
        RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY).ok()
    }

    /// Whether the desktop on the screen belongs to the account this runs as.
    pub fn mine(&self) -> bool {
        self.pretend.as_ref().map_or_else(win::desktop_is_mine, |pc| !pc.join("another account").exists())
    }

    fn open(&self, path: &str, access: u32) -> io::Result<RegKey> {
        let root = if self.machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        RegKey::predef(root).create_subkey_with_flags(path, access | KEY_WOW64_64KEY).map(|(k, _)| k)
    }

    /// Takes back everything that's in the note, and nothing else.
    pub fn clear(&self) -> Result<(), Trouble> {
        let placed = self.placed();
        self.clear_shortcuts(&placed)?;
        sites::take_away(&placed.sites, self)?;
        setup::undo(&placed, self)?;
        walls::undo(&placed.wall, self)?;
        speed::undo(&placed, self)?;
        if !placed.support.is_empty()
            && let Ok(key) = self.support(KEY_READ | KEY_WRITE)
            && key.get_value::<String, _>("Manufacturer").is_ok_and(|m| m == placed.support)
        {
            for value in ["Manufacturer", "SupportPhone", "SupportHours", "SupportURL"] {
                let _ = key.delete_value(value);
            }
        }
        if self.folder.exists() {
            files::clear(&self.folder).map_err(|e| Trouble::io("Couldn't delete the folder with the shop details", &e).path("Folder", &self.folder))?;
        }
        Ok(())
    }

    fn clear_shortcuts(&self, placed: &Placed) -> Result<(), Trouble> {
        for file in &placed.shortcuts {
            // Only ever a shortcut in one of the two places, whatever the note says.
            let ours = file.extension().is_some_and(|e| e == "lnk") && self.shortcuts.iter().any(|dir| file.parent() == Some(dir));
            if ours && file.exists() {
                fs::remove_file(file).map_err(|e| Trouble::io("Couldn't remove a shortcut", &e).path("File", file))?;
            }
        }
        Ok(())
    }
}

/// What was put on a PC, so that it can be replaced or taken away later.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Placed {
    shortcuts: Vec<PathBuf>,
    /// The name written into Windows' support lines, if they were free.
    support: String,
    /// Shortcuts to websites.
    pub sites: Vec<PathBuf>,
    /// The time zone before it was changed. Empty if it wasn't.
    pub zone: String,
    /// Icons on the desktop that were hidden.
    pub icons: Vec<Icon>,
    pub wall: walls::Was,
    /// What started with Windows and doesn't any more, or the other way round.
    pub startup: Vec<speed::Before>,
    /// Windows' effects before they were turned off.
    pub effects: Vec<speed::Was>,
    /// The settings of its monthly clean-up.
    pub clean_up: Vec<speed::Was>,
    /// The kind of hibernation file there was, 1 for a small one and 2 for a full one. 0 if that
    /// wasn't changed.
    pub hibernation: u32,
}

/// One of Windows' own icons, and what its value was. None if it had none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Icon {
    pub id: String,
    pub was: Option<u32>,
}

/// The details with their logo, read while the drive is still plugged in.
#[derive(Clone)]
pub struct Card {
    shop: Shop,
    logo: Option<Logo>,
}

impl Card {
    pub fn new(shop: &Shop, folders: &Folders) -> Card {
        Card { shop: shop.clone().trimmed(), logo: Logo::load(folders) }
    }

    /// The same with a logo that hasn't been saved yet.
    pub fn with(mut self, logo: Option<Logo>) -> Card {
        self.logo = logo.or(self.logo);
        self
    }

    /// Puts everything on a PC, in place of what an earlier visit left.
    pub fn put(&self, to: &Places) -> Result<(), Trouble> {
        const WHAT: &str = "Couldn't leave the shop details on this PC";
        let failed = |path: &Path, e: io::Error| Trouble::io(WHAT, &e).path("File", path);
        let before = to.placed();
        to.clear_shortcuts(&before)?;

        fs::create_dir_all(&to.folder).map_err(|e| failed(&to.folder, e))?;
        let (card, ico, png) = (to.card(), to.folder.join("logo.ico"), to.folder.join("logo.png"));
        fs::write(&card, self.html()).map_err(|e| failed(&card, e))?;
        for (file, data) in [(&ico, self.logo.as_ref().map(|l| &l.ico)), (&png, self.logo.as_ref().map(|l| &l.png))] {
            match data {
                Some(data) => fs::write(file, data).map_err(|e| failed(file, e))?,
                None => _ = fs::remove_file(file),
            }
        }

        let icon = if self.logo.is_some() { (ico.display().to_string(), 0) } else { ("%SystemRoot%\\System32\\shell32.dll".into(), -24) };
        let shortcuts = to.links(&files::name(&self.shop.name, "Shop details"));
        win::shortcuts(&card, (&icon.0, icon.1), &shortcuts).map_err(|t| Trouble { what: WHAT.into(), ..t })?;

        // A laptop's maker fills these in for its own warranty. Those stay.
        let support = to.support(KEY_READ | KEY_WRITE).and_then(|key| {
            let now: String = key.get_value("Manufacturer").unwrap_or_default();
            if !now.trim().is_empty() && now != before.support && now != self.shop.name {
                return Ok(false);
            }
            let link = self.shop.link();
            for (value, text) in [("Manufacturer", &self.shop.name), ("SupportPhone", &self.shop.phone), ("SupportHours", &self.shop.hours), ("SupportURL", &link)] {
                if text.is_empty() { _ = key.delete_value(value) } else { key.set_value(value, text)? }
            }
            Ok(true)
        });
        to.note_down(|placed| {
            placed.shortcuts = shortcuts;
            placed.support = if matches!(support, Ok(true)) { self.shop.name.clone() } else { String::new() };
        })?;
        support.map(drop).map_err(|e| Trouble::io("Couldn't fill in Windows' support lines", &e).fact("Registry key", &to.key))
    }

    pub fn html(&self) -> String {
        let s = &self.shop;
        let name = escape(&s.name);
        let picture = if self.logo.is_some() { "<img src=\"logo.png\" alt=\"\">\n" } else { "" };
        let link = s.link();
        let shown = link.split_once("://").map_or("", |(_, rest)| rest.trim_end_matches('/'));
        let rows = [
            ("Phone", escape(&s.phone)),
            ("Website", if link.is_empty() { String::new() } else { format!("<a href=\"{}\">{}</a>", escape(&link), escape(shown)) }),
            ("Email", if s.email.is_empty() { String::new() } else { format!("<a href=\"mailto:{0}\">{0}</a>", escape(&s.email)) }),
            ("Address", escape(&s.address)),
            ("Opening hours", escape(&s.hours)),
        ];
        let rows: String = rows.iter().filter(|(_, value)| !value.is_empty()).map(|(what, value)| format!("<dt>{what}</dt><dd>{value}</dd>\n")).collect();
        format!(
            r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>{name}</title>
<link rel="icon" href="logo.ico">
<style>
body {{ margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center; font: 17px/1.5 "Segoe UI", sans-serif; background: #f2f4f7; color: #17202a; }}
main {{ box-sizing: border-box; width: 460px; max-width: 100%; padding: 40px; background: #fff; border-radius: 16px; }}
img {{ display: block; width: 96px; height: 96px; margin-bottom: 20px; }}
h1 {{ margin: 0 0 24px; font-size: 28px; line-height: 1.25; }}
dl {{ margin: 0; }}
dt {{ font-size: 14px; color: #5f6b78; }}
dd {{ margin: 0 0 14px; overflow-wrap: anywhere; }}
a {{ color: #0067b8; }}
@media (prefers-color-scheme: dark) {{
body {{ background: #0d1016; color: #e8f6fc; }}
main {{ background: #181c24; }}
dt {{ color: #93a4b2; }}
a {{ color: #47c6ff; }}
}}
</style>
</head>
<body>
<main>
{picture}<h1>{name}</h1>
<dl>
{rows}</dl>
</main>
</body>
</html>
"#
        )
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;

    struct Clean(PathBuf, String);

    impl Drop for Clean {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.1);
        }
    }

    #[test]
    fn leaves_a_card_and_takes_it_away() {
        let base = std::env::temp_dir().join(format!("pm installer shop-{}", std::process::id()));
        let key = format!("Software\\PM Installer Test shop-{}", std::process::id());
        let _clean = Clean(base.clone(), key.clone());
        let folders = Folders { root: base.join("drive"), work: base.join("work") };
        let pc = Places::pretend(&base.join("pc"), &key);
        let read = |value: &str| pc.support(KEY_READ).unwrap().get_value::<String, _>(value).unwrap_or_default();

        // A picture, and a file that only claims to be one.
        let logo = Logo::from_picture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("branding\\png\\pm-installer-app-1024.png"), &folders.work).unwrap();
        logo.save(&folders).unwrap();
        assert!(crate::icons::read(&logo_file(&folders), 48, &folders.work).is_some(), "Windows can read the icon");
        let text = base.join("not a picture.png");
        fs::write(&text, "hello").unwrap();
        assert_eq!(Logo::from_picture(&text, &folders.work).unwrap_err().what, "That picture can't be used");

        let shop = Shop { name: "Rahim & Sons: \"PC\" দোকান".into(), phone: " 01700-000000 ".into(), website: "example.com/shop".into(), hours: "10 to 8".into(), ..Shop::default() };
        Card::new(&shop, &folders).put(&pc).unwrap();
        let link = pc.shortcuts[0].join("Rahim & Sons PC দোকান.lnk");
        assert!(link.exists() && pc.shortcuts[1].join(link.file_name().unwrap()).exists());
        let inside = fs::read(&link).unwrap();
        for part in ["Shop details\\contact.html", "Shop details\\logo.ico"] {
            assert!(inside.windows(part.len()).any(|w| w == part.as_bytes()), "the shortcut opens the card and shows the logo");
        }
        let page = fs::read_to_string(pc.card()).unwrap();
        assert!(page.contains("Rahim &amp; Sons: &quot;PC&quot; দোকান") && page.contains("href=\"https://example.com/shop\"") && page.contains("logo.png"));
        assert!(!page.contains("Email") && !page.contains("Address"), "what isn't filled in isn't shown");
        assert_eq!((read("SupportPhone").as_str(), read("SupportURL").as_str()), ("01700-000000", "https://example.com/shop"));

        // Putting it there again under a new name leaves nothing of the old one.
        fs::write(pc.shortcuts[0].join("The customer's own.lnk"), "").unwrap();
        let renamed = Shop { name: "New name".into(), ..Shop::default() };
        Card::new(&renamed, &folders).put(&pc).unwrap();
        assert!(!link.exists() && pc.shortcuts[0].join("New name.lnk").exists());
        assert_eq!((read("Manufacturer").as_str(), read("SupportPhone").as_str()), ("New name", ""));

        // The maker of the PC got there first.
        pc.support(KEY_WRITE).unwrap().set_value("Manufacturer", &"Dell").unwrap();
        Card::new(&shop, &folders).put(&pc).unwrap();
        assert_eq!(read("Manufacturer"), "Dell");

        pc.clear().unwrap();
        assert!(!pc.used() && !link.exists() && !pc.folder.exists());
        assert_eq!(read("Manufacturer"), "Dell");
        assert!(pc.shortcuts[0].join("The customer's own.lnk").exists());
    }

    #[test]
    fn names_make_safe_files() {
        assert_eq!(files::name("A/B: C?", "x"), "A B C");
        assert_eq!(files::name("...", "Shop details"), "Shop details");
        assert_eq!(Shop { website: "HTTP://x.y".into(), ..Shop::default() }.link(), "HTTP://x.y");
        assert_eq!(Shop::default().link(), "");
        assert!(!Shop { paused: true, ..Shop::default() }.nameless() && Shop { phone: "1".into(), ..Shop::default() }.nameless());
    }
}
