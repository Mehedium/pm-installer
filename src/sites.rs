//! Websites that every customer gets on the desktop. Each is an ordinary shortcut that opens in the
//! browser the PC uses. The site's own icon is kept on the drive, so it's there without internet.

use crate::{book::Folders, bookmarks, files, icons, net, shop::Places, source, starter, trouble::Trouble};
use egui::ColorImage;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Website {
    /// Its folder inside `websites`.
    pub id: String,
    pub name: String,
    pub address: String,
}

impl Website {
    pub fn blank(&self) -> bool {
        self.name.trim().is_empty() && self.address.trim().is_empty()
    }

    /// Without spaces around it, with a full address, and with a name. An empty row is None.
    pub fn tidy(&self) -> Result<Option<Website>, Trouble> {
        let done = bookmarks::complete(&self.name, &self.address)?;
        Ok(done.map(|(name, address)| Website { id: self.id.clone(), name, address }))
    }

    pub fn ico(&self, folders: &Folders) -> PathBuf {
        folders.website(&self.id).join("icon.ico")
    }

    /// Keeps its icon on the drive.
    pub fn keep(&self, ico: &[u8], folders: &Folders) -> io::Result<()> {
        let file = self.ico(folders);
        fs::create_dir_all(folders.website(&self.id))?;
        let fresh = file.with_extension("part");
        fs::write(&fresh, ico).and_then(|()| fs::rename(&fresh, &file))
    }
}

/// Deletes the icons of websites that aren't on the list any more.
pub fn tidy(list: &[Website], folders: &Folders) {
    let all = folders.root.join("websites");
    for dir in fs::read_dir(&all).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        if !list.iter().any(|w| dir.file_name().is_some_and(|name| name == w.id.as_str())) {
            let _ = files::clear(&dir);
        }
    }
    // Only if nothing's left in it.
    let _ = fs::remove_dir(all);
}

// ───────────────────────────────────────────────────────────── on a PC

/// One with its icon, read while the drive is still plugged in.
#[derive(Clone)]
pub struct Site {
    pub website: Website,
    pub ico: Option<Vec<u8>>,
}

impl Site {
    pub fn load(website: &Website, folders: &Folders) -> Site {
        Site { ico: fs::read(website.ico(folders)).ok(), website: website.clone() }
    }
}

/// The folder with their icons, inside the one with the shop's details.
const PLACE: &str = "websites";

/// Puts them on the desktop, in place of those from an earlier visit.
pub fn leave(sites: &[Site], to: &Places) -> Result<(), Trouble> {
    take_away(&to.placed().sites, to)?;
    let places = places(sites, to);
    to.note_down(|placed| placed.sites.clone_from(&places))?;
    put(sites, &places, to)
}

/// Where the shortcuts to them will be. One that the PC's owner has under the same name stays.
fn places(sites: &[Site], to: &Places) -> Vec<PathBuf> {
    let mut taken: HashSet<String> = HashSet::new();
    let free = |name: String, taken: &mut HashSet<String>| {
        let file = to.desktop().join(format!("{name}.url"));
        (!file.exists() && taken.insert(name.to_lowercase())).then_some(file)
    };
    sites
        .iter()
        .filter_map(|site| {
            let name = files::name(&site.website.name, "Website");
            (1..100).find_map(|n| free(if n == 1 { name.clone() } else { format!("{name} ({n})") }, &mut taken))
        })
        .collect()
}

/// Makes the shortcuts at these `places`.
fn put(sites: &[Site], places: &[PathBuf], to: &Places) -> Result<(), Trouble> {
    const WHAT: &str = "Couldn't put the websites on the desktop";
    let failed = |path: &Path, e: io::Error| Trouble::io(WHAT, &e).path("File", path);
    let dir = to.inside(PLACE);
    files::clear(&dir).map_err(|e| failed(&dir, e))?;
    for (site, link) in sites.iter().zip(places) {
        let mut text = format!("[InternetShortcut]\r\nURL={}\r\n", source::encode(&site.website.address));
        if let Some(ico) = &site.ico {
            // Windows remembers icons by their file, so another icon needs another name.
            let hash = files::hash(&ico[..], None, &mut |_| true).map(|(hash, _)| hash).unwrap_or_default();
            let file = dir.join(format!("{}-{}.ico", site.website.id, hash.get(..8).unwrap_or_default()));
            fs::create_dir_all(&dir).and_then(|()| fs::write(&file, ico)).map_err(|e| failed(&file, e))?;
            text += &format!("IconFile={}\r\nIconIndex=0\r\n", file.display());
        }
        fs::create_dir_all(to.desktop()).and_then(|()| fs::write(link, text)).map_err(|e| failed(link, e))?;
    }
    Ok(())
}

/// Takes the shortcuts away again, whatever else the note says.
pub fn take_away(links: &[PathBuf], to: &Places) -> Result<(), Trouble> {
    for link in links.iter().filter(|l| l.extension().is_some_and(|e| e == "url") && l.parent() == Some(to.desktop()) && l.exists()) {
        fs::remove_file(link).map_err(|e| Trouble::io("Couldn't remove a shortcut", &e).path("File", link))?;
    }
    Ok(())
}

// ───────────────────────────────────────────────────────────── the icon of a site

/// An address the way it can be asked for. Only encrypted ones are.
fn secure(address: &str) -> Option<String> {
    let address = address.split('#').next()?;
    let (scheme, rest) = address.split_once("://")?;
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let scheme = if cfg!(feature = "dev") && host.starts_with("127.0.0.1:") { scheme } else { "https" };
    let slash = if path.starts_with('/') { "" } else { "/" };
    Some(format!("{scheme}://{host}{slash}{}", source::encode(path)))
}

/// The site's own icon, as an .ico file. None if it has none that Windows can show, or if it can't
/// be reached.
pub fn icon(address: &str, work: &Path) -> Option<Vec<u8>> {
    let address = secure(address)?;
    // Tests don't go online.
    #[cfg(feature = "dev")]
    if !crate::demo::on() && !address.starts_with("http://127.0.0.1:") {
        return None;
    }
    let answer = net::ask(&address, "").ok()?;
    let page = answer.address();
    // A page that refuses may still give its icon.
    let html = if answer.code() == 200 { source::web_page(&answer).ok().flatten() } else { None };
    let mut links = icons_in(&html.unwrap_or_default(), &page);
    links.truncate(4);
    links.extend(source::join(&page, "/favicon.ico"));
    links.iter().find_map(|link| usable(&starter::fetch(link, 2 << 20)?, work))
}

/// Every icon a page names, the largest first. Windows can't show drawings.
fn icons_in(html: &str, page: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut all: Vec<(u32, String)> = Vec::new();
    for (at, _) in lower.match_indices("<link") {
        let tag = html[at + 5..].split('>').next().unwrap_or_default();
        let get = |name: &str| value(tag, name).unwrap_or_default();
        let (rel, sizes, link) = (get("rel").to_ascii_lowercase(), get("sizes").to_ascii_lowercase(), get("href"));
        let touch = rel.contains("apple-touch-icon");
        let file = link.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
        if !(touch || rel.split_whitespace().any(|r| r == "icon")) || get("type").contains("svg") || file.ends_with(".svg") {
            continue;
        }
        let side = sizes.split_whitespace().filter_map(|s| s.split('x').next()?.parse().ok()).max();
        let side = side.unwrap_or(if touch { 180 } else if file.ends_with(".ico") { 48 } else { 32 });
        all.extend(source::join(page, &link).map(|url| (side, url)));
    }
    all.sort_by_key(|(side, _)| std::cmp::Reverse(*side));
    let mut seen = HashSet::new();
    all.into_iter().map(|(_, url)| url).filter(|url| seen.insert(url.clone())).collect()
}

/// What an attribute of a tag says, with either kind of quotes or none.
fn value(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    for (at, _) in lower.match_indices(name) {
        // Not the end of another one, such as `data-href`.
        let own = at > 0 && matches!(lower.as_bytes()[at - 1], b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'');
        let Some(rest) = tag[at + name.len()..].trim_start().strip_prefix('=').filter(|_| own) else { continue };
        let rest = rest.trim_start();
        let found = match rest.chars().next()? {
            quote @ ('"' | '\'') => rest[1..].split(quote).next(),
            _ => rest.split(char::is_whitespace).next(),
        };
        return found.map(|v| bookmarks::unescape(v.trim()));
    }
    None
}

/// Those bytes as an .ico file, if they're a picture.
fn usable(data: &[u8], work: &Path) -> Option<Vec<u8>> {
    if data.starts_with(&[0, 0, 1, 0]) {
        return picture(data, 32, work).map(|_| data.to_vec());
    }
    as_file(data, "png", work, icons::from_picture)
}

/// What an .ico file looks like at this size.
pub fn picture(ico: &[u8], side: usize, work: &Path) -> Option<ColorImage> {
    as_file(ico, "ico", work, |file| icons::read(file, side, work))
}

/// Windows only reads pictures from files.
fn as_file<T>(data: &[u8], kind: &str, work: &Path, read: impl FnOnce(&Path) -> Option<T>) -> Option<T> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // Named after this process, so the end of a run doesn't delete it.
    let file = work.join(format!("site-{}-{}.{kind}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(work).and_then(|()| fs::write(&file, data)).ok()?;
    let found = read(&file);
    let _ = fs::remove_file(&file);
    let _ = fs::remove_dir(work);
    found
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;
    use crate::demo::web;

    #[test]
    fn finds_the_icons_a_page_names() {
        let html = r##"<head><link rel="stylesheet" href="/a.css"><LINK REL='shortcut icon' HREF='/small.ico'>
            <link rel=icon type=image/png sizes=96x96 href=img/96.png?v=1&amp;b=2><link rel="icon" href="/drawn.svg" sizes="any">
            <link data-href="/no.png" rel="apple-touch-icon" href="//cdn.example.com/touch.png"><link rel="mask-icon" href="/mask.png">
            <link rel="icon" href="data:image/png;base64,AAAA"><link rel="icon"
              sizes="16x16 192x192" href="https://cdn.example.com/big.png"></head>"##;
        let expect = ["https://cdn.example.com/big.png", "https://cdn.example.com/touch.png", "https://a.example/shop/img/96.png?v=1&b=2", "https://a.example/small.ico"];
        assert_eq!(icons_in(html, "https://a.example/shop/index.html"), expect);
        assert_eq!(icons_in("<link rel=icon", "https://a.example/"), [] as [String; 0]);
        for (typed, asked) in [("https://a.example", "https://a.example/"), ("http://a.example?x=1#top", "https://a.example/?x=1"), ("https://a.example/দোকান", "https://a.example/%E0%A6%A6%E0%A7%8B%E0%A6%95%E0%A6%BE%E0%A6%A8")] {
            assert_eq!(secure(typed).unwrap(), asked);
        }
    }

    #[test]
    fn sites_are_put_on_the_desktop_and_taken_away() {
        let base = std::env::temp_dir().join(format!("pm installer sites on pc-{}", std::process::id()));
        let folders = Folders { root: base.join("drive"), work: base.join("work") };
        let to = Places::pretend(&base.join("pc"), "Software\\PM Installer Test sites");
        let site = |id: &str, name: &str, address: &str| Website { id: id.into(), name: name.into(), address: address.into() };
        let shop = site("shop", "My: shop", "https://a.example/দোকান?x=1%202");
        shop.keep(b"icon", &folders).unwrap();
        let load = |all: &[Website]| all.iter().map(|w| Site::load(w, &folders)).collect::<Vec<_>>();
        fs::create_dir_all(to.desktop()).unwrap();
        fs::write(to.desktop().join("News.url"), "the owner's").unwrap();
        leave(&load(&[shop.clone(), site("news", "News", "https://b.example/"), site("news-2", "news", "https://c.example/")]), &to).unwrap();
        let read = |name: &str| fs::read_to_string(to.desktop().join(name)).unwrap_or_default();
        let link = read("My shop.url");
        let icon = link.split("IconFile=").nth(1).and_then(|l| l.lines().next()).unwrap();
        assert!(link.starts_with("[InternetShortcut]\r\nURL=https://a.example/%E0%A6%A6%E0%A7%8B%E0%A6%95%E0%A6%BE%E0%A6%A8?x=1%202\r\n") && fs::read(icon).unwrap() == b"icon", "{link}");
        assert_eq!((read("News.url").as_str(), read("News (2).url").as_str()), ("the owner's", "[InternetShortcut]\r\nURL=https://b.example/\r\n"));
        assert!(read("news (3).url").contains("https://c.example/"));

        // Another visit after the list has changed.
        leave(&load(&[site("news", "News", "https://b.example/")]), &to).unwrap();
        let there = || fs::read_dir(to.desktop()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<HashSet<_>>();
        assert_eq!(there(), ["News.url", "News (2).url"].map(str::to_owned).into());
        assert!(!Path::new(icon).exists());
        to.clear().unwrap();
        assert!(there() == ["News.url".to_owned()].into() && !to.used());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_site_gives_its_icon() {
        let work = std::env::temp_dir().join(format!("pm installer sites-{}", std::process::id()));
        let branding = Path::new(env!("CARGO_MANIFEST_DIR")).join("branding");
        let (png, ico) = (fs::read(branding.join("web\\icon-192.png")).unwrap(), fs::read(branding.join("web\\favicon.ico")).unwrap());
        let page = |path: &str, html: &str| web::put(path, web::Reply { headers: "Content-Type: text/html\r\n".into(), ..web::Reply::new(200, html.as_bytes()) });
        page("/sites/png/", "<html><link rel=icon sizes=512x512 href=gone.png><link rel=icon sizes=192x192 href=icon.png></html>");
        page("/sites/text/", "<html><link rel=icon href=text.png></html>");
        web::put("/sites/png/icon.png", web::Reply::new(200, &png));
        web::put("/sites/text/text.png", web::Reply::new(200, b"not a picture"));
        let at = |path: &str| icon(&format!("{}{path}", web::base()), &work);
        let made = at("/sites/png/").unwrap();
        assert!(made.starts_with(&[0, 0, 1, 0, 4, 0]), "a picture is made into an icon");
        assert_eq!((at("/sites/text/"), at("/sites/none")), (None, None));
        // The one every browser looks for, also when the page itself refuses.
        web::put("/favicon.ico", web::Reply::new(200, &ico));
        assert_eq!((at("/sites/text/"), at("/sites/none")), (Some(ico.clone()), Some(ico)));
        assert_eq!(icon("https://example.com/", &work), None, "tests don't go online");
        assert!(!work.exists());
    }
}
