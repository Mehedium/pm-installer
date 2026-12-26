//! Where an app's installer can be downloaded: a project on GitHub, a plain link to the file, or a
//! web page that links to it.
//!
//! Nothing here touches the apps folder. A download lands on this PC and is checked. Only then does
//! it take the place of the stored installer, in `tasks::update`.

use crate::{
    files,
    net::{self, Answer},
    trouble::Trouble,
    win,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, SystemTime},
};

/// What Windows can install, apart from scripts, which aren't worth trusting a link with.
const RUNS: [&str; 7] = ["exe", "msi", "msix", "appx", "msixbundle", "appxbundle", "zip"];

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// `owner/name` on GitHub, and the file the link was for, if it was for one.
    Project { repo: String, file: String },
    File(String),
}

/// Makes sense of what was typed or pasted.
pub fn read(text: &str) -> Result<Link, Trouble> {
    let text = text.trim();
    let odd = |why: &str| Trouble::new("That isn't a download link", why, "Copy the address of the app's page on GitHub, or right-click the download button on its site and copy the link.").fact("Link", text);
    if cfg!(feature = "dev") && text.starts_with("http://127.0.0.1:") {
        return Ok(Link::File(text.to_owned()));
    }
    let (scheme, rest) = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") => (true, rest),
        Some(_) => return Err(odd("Only links that start with https:// can be downloaded.")),
        None => (false, text),
    };
    let rest = rest.split('#').next().unwrap_or_default();
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let host = host.to_lowercase();
    let word = |w: &str| !w.is_empty() && w != "." && w != ".." && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let parts: Vec<&str> = path.split('?').next().unwrap_or_default().split('/').filter(|p| !p.is_empty()).collect();

    // "ip7z/7zip" on its own.
    if !scheme && !host.contains('.') && word(&host) && parts.len() == 1 && word(parts[0]) {
        return Ok(Link::Project { repo: format!("{}/{}", rest.split('/').next().unwrap_or_default(), parts[0]), file: String::new() });
    }
    if !host.contains('.') || host.contains(|c: char| c.is_whitespace() || "@\\\"<>".contains(c)) {
        return Err(odd("A link looks like github.com/owner/project or https://example.com/setup.exe."));
    }
    if (host == "github.com" || host == "www.github.com") && parts.get(2) != Some(&"raw") {
        let (Some(owner), Some(name)) = (parts.first().filter(|w| word(w)), parts.get(1).map(|n| n.trim_end_matches(".git")).filter(|w| word(w))) else {
            return Err(odd("It leads to GitHub itself, not to one of its projects."));
        };
        let file = parts.get(5).filter(|_| parts[2] == "releases" && parts[3..5].contains(&"download")).map(|f| decode(f)).filter(|f| runs(f)).unwrap_or_default();
        return Ok(Link::Project { repo: format!("{owner}/{name}"), file });
    }
    let path = if path.starts_with('/') { path.to_owned() } else { format!("/{path}") };
    Ok(Link::File(format!("https://{host}{}", encode(&path))))
}

fn runs(name: &str) -> bool {
    ending(name).is_some_and(|e| RUNS.contains(&e.as_str()))
}

fn ending(name: &str) -> Option<String> {
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase())
}

/// What an address can't hold as it is.
pub fn encode(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&b) { out.push(b as char) } else { out += &format!("%{b:02X}") }
    }
    out
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ───────────────────────────────────────────────────────────── file names

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Arch {
    X64,
    Any,
    X86,
    Arm,
}

fn words(lower: &str) -> impl Iterator<Item = &str> {
    lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

/// The kind of processor a file is for, going by its name.
fn arch(name: &str) -> Arch {
    let lower = name.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|part| lower.contains(part));
    // "setup32" and "win64", but not the 32 of a version number.
    let tail = |bits: &str| words(&lower).any(|w| w.strip_suffix(bits).is_some_and(|w| w.ends_with(|c: char| c.is_alphabetic())));
    match () {
        _ if has(&["arm64", "aarch64", "arm32", "armv7"]) || words(&lower).any(|w| w == "arm") => Arch::Arm,
        _ if has(&["x86_64", "x86-64", "64bit", "64-bit", "64_bit"]) || tail("64") => Arch::X64,
        _ if has(&["x86", "i386", "i686", "32bit", "32-bit", "32_bit"]) || tail("32") => Arch::X86,
        _ => Arch::Any,
    }
}

/// A file name without its version, so an app's next one can be recognised.
fn shape(name: &str) -> String {
    let lower: Vec<char> = name.to_lowercase().chars().collect();
    let digit = |i: usize| lower.get(i).is_some_and(char::is_ascii_digit);
    let mut out = format!("{:?} ", arch(name));
    let mut i = 0;
    while i < lower.len() {
        if !digit(i) {
            out.push(lower[i]);
            i += 1;
            continue;
        }
        out.push('#');
        while digit(i) || (matches!(lower.get(i), Some('.' | '_')) && digit(i + 1)) {
            i += 1;
        }
    }
    out
}

/// All numbers in a name, to tell which of two is newer.
fn numbers(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

/// The one of `names` that's `wanted`, or a newer version of it.
pub fn alike<'a>(names: impl Iterator<Item = &'a str> + Clone, wanted: &str) -> Option<&'a str> {
    let same = names.clone().find(|n| n.eq_ignore_ascii_case(wanted));
    same.or_else(|| names.filter(|n| shape(n) == shape(wanted)).max_by_key(|n| numbers(n)))
}

/// The first version number in a text, such as 162.0.2.
fn version_in(text: &str) -> Option<&str> {
    text.split(|c: char| !c.is_ascii_digit() && c != '.').map(|n| n.trim_matches('.')).find(|n| n.contains('.'))
}

/// "v26.06" and "release-5.3.1" as people would say them.
fn version_of(tag: &str) -> String {
    let tag = decode(tag);
    let plain = tag.strip_prefix(['v', 'V']).unwrap_or(&tag);
    let said = if plain.starts_with(|c: char| c.is_ascii_digit()) { plain } else { version_in(&tag).unwrap_or(&tag) };
    said.chars().take(30).collect()
}

/// The version an exe says it is.
fn version_inside(file: &Path) -> Option<String> {
    let text = win::about(file, "ProductVersion")?.replace(", ", ".").replace(',', ".");
    (text.contains(|c: char| ('1'..='9').contains(&c)) && text.len() <= 30).then_some(text)
}

// ───────────────────────────────────────────────────────────── GitHub

/// A file that can be downloaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub name: String,
    pub url: String,
    /// 0 if it isn't known.
    pub size: u64,
    /// Empty if it isn't known.
    pub sha256: String,
    pub version: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
    digest: Option<String>,
}

impl Release {
    fn offer(&self, asset: &Asset) -> Offer {
        let sha256 = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).filter(|d| d.len() == 64).unwrap_or_default().to_lowercase();
        Offer { name: asset.name.clone(), url: asset.browser_download_url.clone(), size: asset.size, sha256, version: version_of(&self.tag_name) }
    }

    /// Everything in it that installs on these PCs, the likeliest first.
    fn offers(&self) -> Vec<Offer> {
        self.fitting().into_iter().map(|a| self.offer(a)).collect()
    }

    fn fitting(&self) -> Vec<&Asset> {
        let other = |lower: &str| {
            ["linux", "darwin", "macos", "osx", "android", "freebsd", "symbols", "appimage"].iter().any(|part| lower.contains(part)) || words(lower).any(|w| ["mac", "source", "sources", "src", "pdb", "pdbs", "debug", "ios"].contains(&w))
        };
        let mut all: Vec<&Asset> = self.assets.iter().filter(|a| runs(&a.name) && arch(&a.name) != Arch::Arm && !other(&a.name.to_lowercase())).collect();
        all.sort_by_cached_key(|a| {
            let lower = a.name.to_lowercase();
            let sort = match ending(&lower).as_deref() {
                Some("exe") if lower.contains("setup") || lower.contains("install") => 0,
                Some("msi") => 1,
                Some("exe") => 2,
                Some("zip") => 4,
                _ => 3,
            };
            // One that downloads the rest later is no use on a PC without internet.
            let whole = ["standalone", "offline", "full"].iter().any(|part| lower.contains(part));
            (sort + if lower.contains("portable") { 3 } else { 0 }, arch(&lower), !whole, lower.len(), lower)
        });
        all
    }

    /// The next version of `wanted`.
    fn next(&self, wanted: &str) -> Option<Offer> {
        let name = alike(self.assets.iter().map(|a| a.name.as_str()), wanted)?;
        self.assets.iter().find(|a| a.name == name).map(|a| self.offer(a))
    }
}

/// Where GitHub's answers come from. In development builds, pretend projects have a server here.
fn bases(repo: &str) -> (String, String) {
    #[cfg(feature = "dev")]
    if repo.starts_with("pm-demo/") {
        let base = crate::demo::web::base();
        return (format!("{base}/api"), format!("{base}/site"));
    }
    let _ = repo;
    ("https://api.github.com".into(), "https://github.com".into())
}

/// Why GitHub's own list of releases can't be had.
enum Refusal {
    /// It isn't there.
    Missing,
    /// Too many questions from this network.
    Limit(Trouble),
    Other(Trouble),
}

fn ask_api<T: for<'a> Deserialize<'a>>(url: &str) -> Result<T, Refusal> {
    let answer = net::ask(url, "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28").map_err(Refusal::Other)?;
    match answer.code() {
        200 => {
            let text = answer.text(32 << 20).map_err(Refusal::Other)?;
            serde_json::from_str(&text).map_err(|e| Refusal::Other(Trouble::new("GitHub's answer makes no sense", "What arrived isn't a list of releases. A sign-in page on public Wi-Fi often answers in place of the real site.", "Open any website in a browser first, then try again.").fact("Address", url).fact("Problem", e)))
        }
        404 => Err(Refusal::Missing),
        403 | 429 => {
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let wait = answer.header("x-ratelimit-reset").parse::<u64>().ok().and_then(|at| at.checked_sub(now)).map_or(60, |s| s.div_ceil(60).clamp(1, 60));
            let fix = format!("Try again in {wait} minute{}, or use another network.", if wait == 1 { "" } else { "s" });
            Err(Refusal::Limit(Trouble::new("GitHub wants a break", "It answers 60 questions an hour for each internet connection, and everyone on this one shares them.", fix).fact("Address", url).fact("Answer", answer.code())))
        }
        _ => Err(Refusal::Other(answer.refused())),
    }
}

/// The newest release as GitHub's web page shows it, which has no hourly limit.
fn from_page(site: &str, repo: &str) -> Result<Option<Release>, Trouble> {
    let answer = net::ask(&format!("{site}/{repo}/releases/latest"), "")?;
    match answer.code() {
        200 => {}
        404 => return Err(no_project(repo)),
        _ => return Err(answer.refused()),
    }
    let address = answer.address();
    let Some((_, tag)) = address.split_once("/releases/tag/") else { return Ok(None) };
    let list = net::ask(&format!("{site}/{repo}/releases/expanded_assets/{tag}"), "")?;
    if list.code() != 200 {
        return Err(list.refused());
    }
    Ok(Some(read_page(&list.text(8 << 20)?, site, tag)))
}

fn read_page(html: &str, site: &str, tag: &str) -> Release {
    let mut assets = Vec::new();
    for part in html.split("href=\"").skip(1) {
        let Some((path, rest)) = part.split_once('"') else { continue };
        if !path.starts_with('/') || !path.contains("/releases/download/") {
            continue;
        }
        let digest = rest.split_once("sha256:").and_then(|(_, d)| d.get(..64)).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit())).map(|d| format!("sha256:{d}"));
        let size = rest.split(['<', '>']).find_map(|text| {
            let (number, unit) = text.trim().split_once(' ')?;
            let unit = ["Bytes", "KB", "MB", "GB"].iter().position(|u| *u == unit)?;
            Some((number.parse::<f64>().ok()? * 1024f64.powi(unit as i32)) as u64)
        });
        let path = path.replace("&amp;", "&");
        assets.push(Asset { name: decode(path.rsplit('/').next().unwrap_or_default()), size: size.unwrap_or(0), browser_download_url: format!("{site}{path}"), digest });
    }
    Release { tag_name: decode(tag), assets, ..Release::default() }
}

fn no_project(repo: &str) -> Trouble {
    Trouble::new("No such project on GitHub", format!("There's no public project called {repo}. The name is misspelled, or it was renamed or made private."), "Open the project's page in a browser and copy its address.")
}

enum Found {
    One(Offer),
    /// Only a person can tell which one it is.
    Several(Vec<Offer>),
}

/// The file to download from a project: the next version of `wanted`, or whatever there is.
fn find(repo: &str, wanted: &str) -> Result<Found, Trouble> {
    let (api, site) = bases(repo);
    let (newest, limited) = match ask_api::<Release>(&format!("{api}/repos/{repo}/releases/latest")) {
        Ok(release) => (Some(release), None),
        Err(Refusal::Missing) => (None, None),
        Err(Refusal::Limit(trouble)) => (from_page(&site, repo).map_err(|t| if t.what == no_project(repo).what { t } else { trouble.clone() })?, Some(trouble)),
        Err(Refusal::Other(trouble)) => return Err(trouble),
    };
    let first = newest.as_ref().map(Release::offers).unwrap_or_default();
    if let Some(offer) = newest.as_ref().filter(|_| !wanted.is_empty()).and_then(|r| r.next(wanted)) {
        return Ok(Found::One(offer));
    }
    let choose = |mut all: Vec<Offer>| if all.len() == 1 && wanted.is_empty() { Found::One(all.remove(0)) } else { Found::Several(all) };
    if wanted.is_empty() && !first.is_empty() {
        return Ok(choose(first));
    }

    // Some projects release several apps in turns, or only test versions.
    let list = match limited {
        Some(trouble) => Err(Refusal::Limit(trouble)),
        None => ask_api::<Vec<Release>>(&format!("{api}/repos/{repo}/releases?per_page=30")),
    };
    let mut list = match list {
        Ok(list) => list,
        Err(_) if !first.is_empty() => return Ok(choose(first)),
        Err(Refusal::Missing) => return Err(no_project(repo)),
        Err(Refusal::Limit(trouble) | Refusal::Other(trouble)) => return Err(trouble),
    };
    list.retain(|r| !r.draft);
    list.sort_by_key(|r| r.prerelease);
    if let Some((release, offer)) = list.iter().filter(|_| !wanted.is_empty()).find_map(|r| Some((r, r.next(wanted)?))) {
        // The same app with its files renamed since, or another app of the project?
        let renamed = !first.is_empty() && newest.as_ref().is_some_and(|n| shape(&n.tag_name) == shape(&release.tag_name));
        return Ok(if renamed { choose(first) } else { Found::One(offer) });
    }
    if let Some(all) = Some(first).into_iter().chain(list.iter().map(Release::offers)).find(|all| !all.is_empty()) {
        return Ok(choose(all));
    }
    const SITE: &str = "Look for a download link on the app's own site and use that.";
    Err(match list.is_empty() && newest.is_none() {
        true => Trouble::new("That project has no releases", format!("{repo} is on GitHub, but there are no files to download there."), SITE),
        false => Trouble::new("Nothing there for Windows", format!("The newest releases of {repo} have no exe, MSI, MSIX or zip for these PCs."), SITE),
    })
}

// ───────────────────────────────────────────────────────────── web pages

/// All of an answer, if it's a web page. A few servers call every file one, so what it starts with
/// counts too.
pub fn web_page(answer: &Answer) -> Result<Option<String>, Trouble> {
    if !answer.header("Content-Type").contains("text/html") {
        return Ok(None);
    }
    let (mut text, mut other) = (Vec::new(), false);
    let result = answer.read(&mut |piece| {
        text.extend_from_slice(piece);
        other |= text.len() >= 16 && !is_page(&text[..text.len().min(64)]);
        if other || text.len() > 8 << 20 { Err(stopped()) } else { Ok(()) }
    });
    if other { Ok(None) } else { result.map(|()| Some(String::from_utf8_lossy(&text).into_owned())) }
}

fn is_page(head: &[u8]) -> bool {
    String::from_utf8_lossy(head).trim_start_matches(['\u{feff}', ' ', '\r', '\n', '\t']).starts_with('<')
}

/// Every address a page links to.
fn links(html: &str, page: &str) -> Vec<String> {
    // The same length as the original, so places in one are places in the other.
    let lower = html.to_ascii_lowercase();
    let mut all: Vec<String> = Vec::new();
    for (at, _) in lower.match_indices("href=") {
        let rest = &html[at + 5..];
        let link = match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => rest[1..].split(quote).next(),
            _ => rest.split(|c: char| c.is_whitespace() || c == '>').next(),
        };
        if let Some(url) = link.and_then(|l| join(page, &l.trim().replace("&amp;", "&")))
            && !all.contains(&url)
        {
            all.push(url);
        }
    }
    all
}

/// The full address of a link on a page. Only encrypted ones count.
pub fn join(page: &str, link: &str) -> Option<String> {
    let link = link.split('#').next().filter(|l| !l.is_empty())?;
    let (scheme, rest) = page.split_once("://")?;
    let rest = rest.split(['?', '#']).next()?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let before_path = link.split(['/', '?']).next().unwrap_or_default();
    let (host, path) = if let Some(rest) = link.strip_prefix("//") {
        rest.split_at(rest.find('/')?)
    } else if let Some((other, rest)) = link.split_once("://").filter(|_| before_path.ends_with(':')) {
        if !other.eq_ignore_ascii_case("https") && !other.eq_ignore_ascii_case("http") {
            return None;
        }
        rest.split_at(rest.find('/')?)
    } else if before_path.contains(':') {
        return None;
    } else if link.starts_with('/') {
        (host, link)
    } else {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let (link, query) = link.split_at(link.find('?').unwrap_or(link.len()));
        let mut parts: Vec<&str> = folder.split('/').collect();
        for part in link.split('/') {
            match part {
                "." => {}
                ".." => _ = (parts.len() > 1).then(|| parts.pop()),
                part => parts.push(part),
            }
        }
        return Some(format!("{scheme}://{host}{}{}", encode(&parts.join("/")), encode(query)));
    };
    Some(format!("{scheme}://{host}{}", encode(path)))
}

/// The file at the end of an address.
fn end_of(url: &str) -> String {
    decode(url.split(['?', '#']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default())
}

/// The installer behind a web page: the next version of `wanted`, or whatever there is. None if it
/// links to no installer.
fn find_on_page(html: &str, page: &str, wanted: &str) -> Result<Option<Found>, Trouble> {
    let links = links(html, page);
    let mut assets: Vec<Asset> = Vec::new();
    for url in &links {
        let name = end_of(url);
        if runs(&name) && !assets.iter().any(|a| a.name == name) {
            assets.push(Asset { name, browser_download_url: url.clone(), ..Asset::default() });
        }
    }
    let release = Release { assets, ..Release::default() };
    // The version is in the file's name, if anywhere.
    let offer = |asset: &Asset| Offer { name: asset.name.clone(), url: asset.browser_download_url.clone(), version: version_in(&asset.name).unwrap_or_default().to_owned(), ..Offer::default() };
    let fitting = release.fitting();
    let next = alike(release.assets.iter().map(|a| a.name.as_str()), wanted).filter(|_| !wanted.is_empty()).and_then(|name| release.assets.iter().find(|a| a.name == name));
    let one = next.or(fitting.first().copied().filter(|_| wanted.is_empty() && fitting.len() == 1));
    let Some(one) = one else {
        return Ok((!fitting.is_empty()).then(|| Found::Several(fitting.into_iter().map(offer).collect())));
    };
    let mut one = offer(one);
    // Mirrors all over the world may serve the file itself, so its hash has to come from here.
    if let Some(sum) = links.iter().find(|l| **l == format!("{}.sha256", one.url)) {
        let answer = net::ask(sum, "")?;
        if answer.code() == 200 {
            one.sha256 = answer.text(1 << 16)?.get(..64).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or_default().to_lowercase();
        }
    }
    Ok(Some(Found::One(one)))
}

// ───────────────────────────────────────────────────────────── downloading

/// A folder for one download, gone once nobody needs it.
#[derive(Debug)]
struct Scratch(PathBuf);

const SCRATCH: &str = "download-";

impl Scratch {
    fn new(work: &Path) -> std::io::Result<Scratch> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = work.join(format!("{SCRATCH}{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&dir)?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = files::clear(&self.0);
        // Goes too if this was all it held.
        let _ = self.0.parent().map(fs::remove_dir);
    }
}

/// Removes downloads that a crash or a power cut left behind.
pub fn tidy(work: &Path) {
    for entry in fs::read_dir(work).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > Duration::from_secs(24 * 3600)));
        if old && entry.file_name().to_string_lossy().starts_with(SCRATCH) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// How far an update is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Looking,
    /// Bytes so far, and of how many, 0 if that isn't known.
    Loading(u64, u64),
    /// The share that's copied to the drive.
    Storing(f32),
}

/// What's stored now, to notice when there's nothing newer.
#[derive(Clone, Debug, Default)]
pub struct Have {
    pub file: String,
    pub sha256: String,
    pub mark: String,
}

/// A file that was downloaded and checked.
#[derive(Clone, Debug)]
pub struct Got {
    pub file: PathBuf,
    pub version: String,
    /// What the server calls this version of the file.
    pub mark: String,
    /// The link it came from.
    pub link: String,
    /// What to call an app that doesn't say its name.
    pub title: Option<String>,
    _hold: Arc<Scratch>,
}

pub enum Fetched {
    Same { version: String, mark: String },
    New(Got),
    Several(Vec<Offer>),
}

pub fn stopped() -> Trouble {
    Trouble::new("Stopped", "The download was cancelled.", "")
}

/// Downloads the newest installer behind `link`, unless that's the stored one. `chosen` is the file
/// someone picked out of several. `tell` returns false to stop.
pub fn fetch(link: &str, chosen: Option<Offer>, have: &Have, work: &Path, tell: &mut dyn FnMut(Step) -> bool) -> Result<Fetched, Trouble> {
    tell(Step::Looking);
    let (mut offer, title, mut url) = match (read(link)?, chosen) {
        (Link::Project { repo, .. }, Some(offer)) => (Some(offer), repo.split('/').next_back().map(str::to_owned), String::new()),
        (Link::Project { repo, file }, None) => {
            let offer = match find(&repo, if file.is_empty() { &have.file } else { &file })? {
                Found::One(offer) => offer,
                Found::Several(all) => return Ok(Fetched::Several(all)),
            };
            (Some(offer), repo.split('/').next_back().map(str::to_owned), String::new())
        }
        (Link::File(url), chosen) => (chosen, None, url),
    };
    if !tell(Step::Looking) {
        return Err(stopped());
    }
    let mut asked = None;
    if offer.is_none() {
        let question = match have.sha256.is_empty() {
            false if have.mark.starts_with('"') || have.mark.starts_with("W/") => format!("If-None-Match: {}", have.mark),
            // For a file found on a page, it's the file's address.
            false if !have.mark.is_empty() && !have.mark.contains("://") => format!("If-Modified-Since: {}", have.mark),
            _ => String::new(),
        };
        let answer = net::ask(&url, &question)?;
        match answer.code() {
            200 if !question.is_empty() && mark_of(&answer) == have.mark => return Ok(Fetched::Same { version: String::new(), mark: have.mark.clone() }),
            200 => {}
            304 if !question.is_empty() => return Ok(Fetched::Same { version: String::new(), mark: have.mark.clone() }),
            _ => return Err(answer.refused()),
        }
        let kind = answer.header("Content-Type");
        match web_page(&answer)? {
            Some(html) => match find_on_page(&html, &answer.address(), &have.file)? {
                Some(Found::One(found)) => offer = Some(found),
                Some(Found::Several(all)) => return Ok(Fetched::Several(all)),
                None => return Err(no_installer(b"<", &kind, &url)),
            },
            None if kind.contains("text/html") => asked = Some(net::ask(&url, "")?),
            None => asked = Some(answer),
        }
    }
    // One of a project or a page is known by its hash, or by its address when the version is in it.
    if let Some(offer) = &offer {
        if !have.sha256.is_empty() && (offer.sha256 == have.sha256 || offer.sha256.is_empty() && !offer.version.is_empty() && offer.url == have.mark) {
            return Ok(Fetched::Same { version: offer.version.clone(), mark: offer.url.clone() });
        }
        url = offer.url.clone();
    }
    let answer = match asked {
        Some(answer) => answer,
        None => {
            let mut answer = net::ask(&url, "")?;
            // Sites with many mirrors now and then pick one that isn't encrypted. Another try
            // gets another mirror.
            for _ in 0..3 {
                if !(300..400).contains(&answer.code()) {
                    break;
                }
                answer = net::ask(&url, "")?;
            }
            answer
        }
    };
    if answer.code() != 200 {
        return Err(answer.refused());
    }
    let mark = offer.as_ref().map_or_else(|| mark_of(&answer), |o| o.url.clone());
    let address = answer.address();

    let hold = Scratch::new(work).map_err(|e| Trouble::io("Couldn't save the download", &e).path("Folder", work))?;
    let part = hold.0.join("download");
    let failed = |e: &std::io::Error| Trouble::io("Couldn't save the download", e).path("File", &part);
    let total = Some(answer.size()).filter(|s| *s > 0).unwrap_or(offer.as_ref().map_or(0, |o| o.size));
    let mut file = File::create(&part).map_err(|e| failed(&e))?;
    let (mut sha, mut got, mut head) = (Sha256::new(), 0u64, Vec::new());
    answer.read(&mut |piece| {
        // What it is shows in the first few bytes, before the rest is waited for.
        if head.len() < 16 {
            head.extend_from_slice(&piece[..piece.len().min(512)]);
            if head.len() >= 16 && endings(&head).is_empty() {
                return Err(no_installer(&head, &answer.header("Content-Type"), &url));
            }
        }
        sha.update(piece);
        got += piece.len() as u64;
        file.write_all(piece).map_err(|e| failed(&e))?;
        if tell(Step::Loading(got, total)) { Ok(()) } else { Err(stopped()) }
    })?;
    file.sync_all().map_err(|e| failed(&e))?;
    drop(file);
    let endings = endings(&head);
    if endings.is_empty() {
        return Err(no_installer(&head, &answer.header("Content-Type"), &url));
    }
    let sha256 = files::hex(&sha.finalize());
    if let Some(offer) = offer.as_ref().filter(|o| !o.sha256.is_empty() && o.sha256 != sha256) {
        return Err(Trouble::new("The download is damaged", "It isn't the file its maker published, so it was thrown away.", "Try again. If it keeps happening, something on this network changes downloads.")
            .fact("Address", &url)
            .fact("SHA-256", &sha256)
            .fact("Should be", &offer.sha256));
    }

    let name = match &offer {
        Some(offer) => offer.name.clone(),
        None => file_name(&answer.header("Content-Disposition"), &address).or_else(|| file_name("", &url)).unwrap_or_default(),
    };
    let name = safe_name(&name, endings);
    let place = hold.0.join(&name);
    files::rename(&part, &place).map_err(|e| failed(&e))?;
    let version = match &offer {
        Some(offer) if !offer.version.is_empty() => offer.version.clone(),
        _ => version_in(&name).map(str::to_owned).or_else(|| version_inside(&place)).or_else(|| version_in(address.split_once("://")?.1.split_once('/')?.1.split('?').next()?).map(str::to_owned)).unwrap_or_default(),
    };
    if sha256 == have.sha256 {
        return Ok(Fetched::Same { version, mark });
    }
    Ok(Fetched::New(Got { file: place, version, mark, link: link.trim().to_owned(), title, _hold: Arc::new(hold) }))
}

/// What the server calls this version of a file.
fn mark_of(answer: &Answer) -> String {
    Some(answer.header("ETag")).filter(|t| !t.is_empty()).unwrap_or_else(|| answer.header("Last-Modified"))
}

/// What a file that starts like this can be called.
fn endings(head: &[u8]) -> &'static [&'static str] {
    match head {
        [b'M', b'Z', ..] => &["exe"],
        [0xd0, 0xcf, 0x11, 0xe0, ..] => &["msi"],
        [b'P', b'K', 3, 4, ..] => &["zip", "msix", "appx", "msixbundle", "appxbundle"],
        _ => &[],
    }
}

fn no_installer(head: &[u8], kind: &str, url: &str) -> Trouble {
    let trouble = if kind.contains("text/html") || is_page(head) {
        Trouble::new("That link opens a web page", "It leads to a page to read, and none of the links on it is an installer.", "On that page, right-click the download button, copy its link and use that. If the site only starts downloads in a browser, download it there and pick the file.")
    } else {
        Trouble::new("That link isn't an installer", "The file is neither an exe, an MSI, an MSIX nor a zip.", "Look for a Windows download on the app's site.")
    };
    trouble.fact("Address", url).fact("Type", kind)
}

/// What the server calls the file, or the end of its address.
fn file_name(disposition: &str, address: &str) -> Option<String> {
    let value = |key: &str| disposition.split(';').map(str::trim).find_map(|p| p.get(..key.len()).filter(|k| k.eq_ignore_ascii_case(key)).map(|_| p[key.len()..].trim_matches('"')));
    let coded = value("filename*=").and_then(|v| v.split("''").nth(1)).map(decode);
    let path = address.split_once("://").map_or(address, |(_, rest)| rest).split(['?', '#']).next().unwrap_or_default();
    let end = path.split_once('/').and_then(|(_, p)| p.rsplit('/').next()).map(decode);
    coded.or_else(|| value("filename=").map(decode)).or(end).filter(|n| !n.trim().is_empty())
}

/// A name Windows allows, with an ending that fits the contents. Never a path.
fn safe_name(name: &str, endings: &[&str]) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let fits = ending(last).is_some_and(|e| endings.contains(&e.as_str()));
    let (stem, end) = match last.rsplit_once('.') {
        Some((stem, end)) if fits => (stem, end.to_owned()),
        _ => (last, endings.first().unwrap_or(&"exe").to_string()),
    };
    format!("{}.{end}", files::name_within(stem, "setup", 120))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::web::{self, Reply};

    #[test]
    fn makes_sense_of_links() {
        let project = |repo: &str, file: &str| Ok(Link::Project { repo: repo.into(), file: file.into() });
        for text in ["github.com/ip7z/7zip", "https://github.com/ip7z/7zip", " http://www.github.com/ip7z/7zip/ ", "ip7z/7zip", "https://github.com/ip7z/7zip.git", "https://github.com/ip7z/7zip/releases/tag/26.06", "https://github.com/ip7z/7zip/tree/main?tab=readme#readme"] {
            assert_eq!(read(text), project("ip7z/7zip", ""), "{text}");
        }
        assert_eq!(read("https://github.com/ip7z/7zip/releases/download/26.06/7z2606-x64.msi"), project("ip7z/7zip", "7z2606-x64.msi"));
        assert_eq!(read("https://github.com/a/b/releases/latest/download/My%20App.exe"), project("a/b", "My App.exe"));
        assert_eq!(read("https://github.com/a/b/releases/download/1/notes.txt"), project("a/b", ""));
        let file = |url: &str| Ok(Link::File(url.into()));
        assert_eq!(read("http://Example.com/a b/ছ.exe?x=1#top"), file("https://example.com/a%20b/%E0%A6%9B.exe?x=1"));
        assert_eq!(read("download.example.org?product=one"), file("https://download.example.org/?product=one"));
        assert_eq!(read("https://github.com/a/b/raw/main/setup.exe"), file("https://github.com/a/b/raw/main/setup.exe"));
        for bad in ["", "setup", "ftp://example.com/a.exe", "https://github.com", "github.com/ip7z", "C:\\setup.exe", "https://me@example.com/a.exe", "a/b/c", "javascript://x"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn recognises_the_next_version() {
        // Real names, from projects a shop would use.
        for (old, new) in [
            ("7z2408-x64.exe", "7z2606-x64.exe"),
            ("npp.8.6.Installer.x64.exe", "npp.8.9.9.1.Installer.x64.exe"),
            ("rufus-4.5.exe", "rufus-4.16.exe"),
            ("OBS-Studio-30.0-Windows-x64-Installer.exe", "OBS-Studio-33.0.3-Windows-x64-Installer.exe"),
            ("audacity-win-3.7.1-x86_64.msi", "audacity-win-4.0.2-x86_64.msi"),
            ("BraveBrowserStandaloneSetup.exe", "BraveBrowserStandaloneSetup.exe"),
            ("Git-2.47.0-64-bit.exe", "Git-2.56.1.2-64-bit.exe"),
        ] {
            assert_eq!(shape(old), shape(new));
        }
        for (one, other) in [
            ("7z2606-x64.exe", "7z2606-x86.exe"),
            ("7z2606-x64.exe", "7z2606.exe"),
            ("7z2606-x64.exe", "7z2606-x64.msi"),
            ("rufus-4.16.exe", "rufus-4.16p.exe"),
            ("rustdesk-1.5.5-x86_64.exe", "rustdesk-1.5.5-x86-sciter.exe"),
            ("Git-2.56.1.2-64-bit.exe", "Git-2.56.1.2-32-bit.exe"),
            ("BraveBrowserStandaloneSetup.exe", "BraveBrowserStandaloneSetup32.exe"),
            ("qbittorrent_5.3.1_x64_setup.exe", "qbittorrent_5.3.1_lt12_x64_setup.exe"),
        ] {
            assert_ne!(shape(one), shape(other));
        }
        assert_eq!(alike(["app-9.exe", "app-10.exe", "tool.exe"].into_iter(), "app-8.exe"), Some("app-10.exe"));
        assert_eq!(alike(["Rufus 4.16\\rufus.exe", "Rufus 4.16\\extra.exe"].into_iter(), "Rufus 4.5\\rufus.exe"), Some("Rufus 4.16\\rufus.exe"));
        assert_eq!([arch("app-1.32.exe"), arch("win32-x64.zip"), arch("app-win32-ia32.zip"), arch("charm-1.0.exe"), arch("tool-arm.exe"), arch("SetupArm64.exe")], [Arch::Any, Arch::X64, Arch::X86, Arch::Any, Arch::Arm, Arch::Arm]);
    }

    #[test]
    fn offers_what_fits_these_pcs() {
        let names = |all: &[&str]| {
            let release = Release { assets: all.iter().map(|n| Asset { name: n.to_string(), ..Asset::default() }).collect(), ..Release::default() };
            release.offers().into_iter().map(|o| o.name).collect::<Vec<_>>()
        };
        assert_eq!(names(&["7z2606-arm.exe", "7z2606-arm64.exe", "7z2606-x64.exe", "7z2606-x64.msi", "7z2606.exe", "7z2606-linux-x64.tar.xz", "7z2606-src.7z"]), ["7z2606-x64.msi", "7z2606-x64.exe", "7z2606.exe"]);
        assert_eq!(names(&["ShareX-22.5.0-portable-x64.zip", "ShareX-22.5.0-setup-x64.exe"]), ["ShareX-22.5.0-setup-x64.exe", "ShareX-22.5.0-portable-x64.zip"]);
        assert_eq!(names(&["brave-v1.101.68-darwin-x64.zip", "brave-v1.101.68-win32-x64-symbols.zip", "BraveBrowserSetup.exe", "BraveBrowserStandaloneSetup.exe"]), ["BraveBrowserStandaloneSetup.exe", "BraveBrowserSetup.exe"]);
        assert_eq!(names(&["OBS-Studio-33.0.3-Windows-x64-PDBs.zip", "Git-2.56.1.2-arm64.exe", "app.deb", "app.dmg"]), Vec::<String>::new());
    }

    #[test]
    fn reads_versions() {
        for (tag, version) in [("v26.06", "26.06"), ("26.06", "26.06"), ("release-5.3.1", "5.3.1"), ("Audacity-4.0.2", "4.0.2"), ("v2.56.1.windows.2", "2.56.1.windows.2"), ("nightly", "nightly"), ("cli-v9", "cli-v9"), ("desktop%2Fv1.2", "1.2")] {
            assert_eq!(version_of(tag), version);
        }
        assert_eq!(version_in("Firefox Setup 162.0.2.exe"), Some("162.0.2"));
        assert_eq!(version_in("prod/7.3.0.55624/x64/ছবি"), Some("7.3.0.55624"));
        assert_eq!(version_in("setup64.exe ছ 7."), None);
    }

    #[test]
    fn names_files_safely() {
        let name = |disposition: &str, address: &str, head: &[u8]| safe_name(&file_name(disposition, address).unwrap_or_default(), endings(head));
        assert_eq!(name("attachment; filename=\"My App.exe\"", "https://e.com/x", b"MZ"), "My App.exe");
        assert_eq!(name("attachment; filename=a.exe; filename*=UTF-8''%E0%A6%9B.exe", "https://e.com/x", b"MZ"), "ছ.exe");
        assert_eq!(name("attachment", "https://e.com/Firefox%20Setup%20162.0.2.exe?x=/a.msi", b"MZ"), "Firefox Setup 162.0.2.exe");
        assert_eq!(name("attachment; filename=\"..\\..\\evil.exe\"", "https://e.com/x", b"MZ"), "evil.exe");
        assert_eq!(name("", "https://e.com/get/%2e%2e%2fevil", b"PK\x03\x04"), "evil.zip");
        assert_eq!(name("", "https://e.com/latest", &[0xd0, 0xcf, 0x11, 0xe0]), "latest.msi");
        assert_eq!(name("", "https://e.com/", b"MZ"), "setup.exe");
        assert_eq!(name("", "https://e.com/App.msixbundle", b"PK\x03\x04"), "App.msixbundle");
    }

    #[test]
    fn reads_the_release_page() {
        let sha = "50a38e90c7b92bda0c15c3af32d5f85e0e5c2762ce5d5518b3c0e3ca321c2510";
        let html = format!(
            r#"<a href="/ip7z/7zip/releases/download/26.06/7z2606-x64.exe" rel="nofollow"> <span>7z2606-x64.exe</span></a><span>sha256:{sha}</span><span class="x">1.59 MB</span>
            <a href="/ip7z/7zip/releases/download/26.06/My%20App.zip"><span>My App.zip</span></a><span>512 Bytes</span>
            <a href="/ip7z/7zip/archive/refs/tags/26.06.zip"><span>Source code</span> (zip)</a>"#
        );
        let release = read_page(&html, "https://github.com", "26.06");
        let offers = release.offers();
        assert_eq!(offers.iter().map(|o| (o.name.as_str(), o.size, o.sha256.as_str())).collect::<Vec<_>>(), [("7z2606-x64.exe", 1_667_235, sha), ("My App.zip", 512, "")]);
        assert_eq!(offers[0].url, "https://github.com/ip7z/7zip/releases/download/26.06/7z2606-x64.exe");
    }

    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("pm installer source {name}-{}", std::process::id()))
    }

    /// Release information the way GitHub gives it.
    fn release(tag: &str, prerelease: bool, assets: &[(&str, &[u8])], repo: &str) -> String {
        let base = web::base();
        let assets: Vec<String> = assets
            .iter()
            .map(|(name, body)| {
                web::put(&format!("/files/{repo}/{tag}/{name}"), Reply::new(200, body));
                format!(r#"{{"name":"{name}","size":{},"digest":"sha256:{}","browser_download_url":"{base}/files/{repo}/{tag}/{name}"}}"#, body.len(), files::hex(&Sha256::digest(body)))
            })
            .collect();
        format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":{prerelease},"assets":[{}],"body":null}}"#, assets.join(","))
    }

    fn go(link: &str, have: &Have, work: &Path) -> Result<Fetched, Trouble> {
        fetch(link, None, have, work, &mut |_| true)
    }

    fn new(result: Result<Fetched, Trouble>) -> Got {
        match result {
            Ok(Fetched::New(got)) => got,
            Ok(Fetched::Same { version, .. }) => panic!("nothing newer than {version}"),
            Ok(Fetched::Several(all)) => panic!("several: {all:?}"),
            Err(t) => panic!("{}", t.text()),
        }
    }

    #[test]
    fn follows_a_project() {
        let work = scratch("project");
        let api = |repo: &str, path: &str, code: u32, text: &str| web::put(&format!("/api/repos/{repo}/releases{path}"), Reply::new(code, text.as_bytes()));
        let repo = "pm-demo/follow";
        let files: [(&str, &[u8]); 3] = [("tool-2.0-x64-setup.exe", b"MZ the new one, sixty-four"), ("tool-2.0-x86-setup.exe", b"MZ the new one, thirty-two"), ("tool-2.0-arm64-setup.exe", b"MZ arm")];
        api(repo, "/latest", 200, &release("v2.0", false, &files, repo));

        // A new app has to be told which one, and then keeps to it.
        let link = "github.com/pm-demo/follow";
        let Ok(Fetched::Several(all)) = go(link, &Have::default(), &work) else { panic!("it should have asked") };
        assert_eq!(all.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["tool-2.0-x64-setup.exe", "tool-2.0-x86-setup.exe"]);
        let Ok(Fetched::New(got)) = fetch(link, Some(all[1].clone()), &Have::default(), &work, &mut |_| true) else { panic!() };
        assert_eq!((got.version.as_str(), got.title.as_deref()), ("2.0", Some("follow")));
        assert_eq!(fs::read(&got.file).unwrap(), b"MZ the new one, thirty-two");
        drop(got);
        let old = Have { file: "tool-1.9-x64-setup.exe".into(), sha256: "old".into(), mark: String::new() };
        let mut steps = Vec::new();
        let Ok(Fetched::New(got)) = fetch(link, None, &old, &work, &mut |s| { steps.push(s); true }) else { panic!() };
        assert_eq!(got.file.file_name().unwrap(), "tool-2.0-x64-setup.exe");
        assert_eq!(steps.last(), Some(&Step::Loading(26, 26)));
        // A run that ends before it's saved leaves it alone.
        files::clear_work(&work);
        assert!(got.file.exists());
        // The stored one is the newest already.
        let have = Have { file: "tool-2.0-x64-setup.exe".into(), sha256: all[0].sha256.clone(), mark: String::new() };
        assert!(matches!(go(link, &have, &work), Ok(Fetched::Same { version, .. }) if version == "2.0"));
        // Nothing is left once it isn't needed, and stopping leaves nothing either.
        drop(got);
        assert_eq!(fetch(link, None, &old, &work, &mut |s| !matches!(s, Step::Loading(..))).err().map(|t| t.what), Some("Stopped".into()));
        assert!(!work.exists());

        // Something on the way changed the file.
        web::put("/files/pm-demo/follow/v2.0/tool-2.0-x64-setup.exe", Reply::new(200, b"MZ something else entirely"));
        assert_eq!(go(link, &old, &work).err().map(|t| t.what), Some("The download is damaged".into()));

        // The newest release is another of the project's apps.
        let repo = "pm-demo/many";
        api(repo, "/latest", 200, &release("cli-v9", false, &[("cli-9.zip", b"PK\x03\x04 cli")], repo));
        let test = release("desktop-v3-beta", true, &[("desktop-3.exe", b"MZ desktop test version")], repo);
        let list = [test, release("cli-v9", false, &[], repo), release("desktop-v2", false, &[("desktop-2.exe", b"MZ desktop two, the right one")], repo)].join(",");
        api(repo, "?per_page=30", 200, &format!("[{list}]"));
        let have = Have { file: "desktop-1.exe".into(), sha256: "old".into(), mark: String::new() };
        assert_eq!(new(go("pm-demo/many", &have, &work)).version, "desktop-v2");
        // Its files have other names now, so an old release isn't the answer.
        let repo = "pm-demo/renamed";
        let newest = release("v3", false, &[("brand-new-name.exe", b"MZ renamed renamed")], repo);
        api(repo, "/latest", 200, &newest);
        api(repo, "?per_page=30", 200, &format!("[{newest},{}]", release("v2", false, &[("desktop-2.exe", b"MZ old name, old one")], repo)));
        assert!(matches!(go("pm-demo/renamed", &have, &work), Ok(Fetched::Several(all)) if all.len() == 1 && all[0].version == "3"));

        let what = |link: &str| go(link, &Have::default(), &work).err().map(|t| t.what).unwrap_or_default();
        assert_eq!(what("pm-demo/nobody"), "No such project on GitHub");
        api("pm-demo/empty", "?per_page=30", 200, "[]");
        assert_eq!(what("pm-demo/empty"), "That project has no releases");
        api("pm-demo/linux", "/latest", 200, &release("v1", false, &[("app-linux.zip", b"PK\x03\x04")], "pm-demo/linux"));
        api("pm-demo/linux", "?per_page=30", 200, "[]");
        assert_eq!(what("pm-demo/linux"), "Nothing there for Windows");
        api("pm-demo/wifi", "/latest", 200, "<html>Sign in</html>");
        assert_eq!(what("pm-demo/wifi"), "GitHub's answer makes no sense");
        let _ = fs::remove_dir_all(work);
    }

    #[test]
    fn gets_by_without_the_api() {
        let work = scratch("limit");
        let limit = || Reply { headers: "x-ratelimit-reset: 1\r\n".into(), ..Reply::new(403, b"{\"message\":\"API rate limit exceeded\"}") };
        web::put("/api/repos/pm-demo/busy/releases/latest", limit());
        web::put("/site/pm-demo/busy/releases/latest", Reply { headers: format!("Location: {}/site/pm-demo/busy/releases/tag/v5.1\r\n", web::base()), ..Reply::new(302, b"") });
        web::put("/site/pm-demo/busy/releases/tag/v5.1", Reply::new(200, b"<html>"));
        web::put("/site/pm-demo/busy/releases/expanded_assets/v5.1", Reply::new(200, br#"<a href="/pm-demo/busy/releases/download/v5.1/busy-5.1-setup.exe">"#));
        web::put("/site/pm-demo/busy/releases/download/v5.1/busy-5.1-setup.exe", Reply::new(200, b"MZ from the page, not the api"));
        let got = new(go("pm-demo/busy", &Have::default(), &work));
        assert_eq!((got.version.as_str(), got.file.file_name().unwrap().to_str()), ("5.1", Some("busy-5.1-setup.exe")));
        // With no hash to go by, the address says it's the same one.
        let have = Have { file: "busy-5.1-setup.exe".into(), sha256: "ours".into(), mark: got.mark.clone() };
        assert!(matches!(go("pm-demo/busy", &have, &work), Ok(Fetched::Same { .. })));

        web::put("/api/repos/pm-demo/blocked/releases/latest", limit());
        web::put("/site/pm-demo/blocked/releases/latest", Reply::new(500, b""));
        let why = go("pm-demo/blocked", &Have::default(), &work).err().unwrap();
        assert!(why.what == "GitHub wants a break" && why.fix.contains("minute"), "{}", why.text());
        drop(got);
        let _ = fs::remove_dir_all(work);
    }

    /// `cargo test --features dev real_sites -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the internet"]
    fn real_sites() {
        let work = scratch("real");
        let say = |link: &str, have: &Have| match go(link, have, &work) {
            Ok(Fetched::New(got)) => {
                println!("{link}\n    new: {}, version {}, mark {}, {} bytes", got.file.file_name().unwrap().display(), got.version, got.mark, fs::metadata(&got.file).unwrap().len());
                Some(got.mark)
            }
            Ok(Fetched::Same { version, mark }) => {
                println!("{link}\n    same: version {version}, mark {mark}");
                Some(mark)
            }
            Ok(Fetched::Several(all)) => {
                println!("{link}\n    several: {}", all.iter().map(|o| format!("{} ({})", o.name, files::size_text(o.size))).collect::<Vec<_>>().join(", "));
                None
            }
            Err(t) => {
                println!("{link}\n    {}", t.text().replace('\n', "\n    "));
                None
            }
        };
        let old = |file: &str| Have { file: file.into(), sha256: "old".into(), mark: String::new() };
        say("ip7z/7zip", &Have::default());
        say("https://github.com/ip7z/7zip", &old("7z2408-x64.exe"));
        say("github.com/pbatard/rufus", &old("rufus-4.5.exe"));
        say("github.com/videolan/vlc", &Have::default());
        say("github.com/ip7z/no-such-project", &Have::default());
        for link in ["https://download.anydesk.com/AnyDesk.exe", "https://the.earth.li/~sgtatham/putty/latest/w64/putty-64bit-installer.msi", "https://sourceforge.net/projects/keepass/files/latest/download"] {
            if let Some(mark) = say(link, &Have::default()) {
                say(link, &Have { file: "a.exe".into(), sha256: "ours".into(), mark });
            }
        }
        // Pages with a new link for every version.
        for (link, file) in [("https://www.7-zip.org/download.html", "7z2408-x64.exe"), ("https://www.voidtools.com/downloads/", "Everything-1.4.1.1026.x64-Setup.exe"), ("https://www.sumatrapdfreader.org/download-free-pdf-viewer", "SumatraPDF-3.5.2-64-install.exe"), ("https://download.videolan.org/pub/videolan/vlc/last/win64/", "vlc-3.0.20-win64.exe")] {
            if let Some(mark) = say(link, &old(file)) {
                say(link, &Have { file: file.into(), sha256: "ours".into(), mark });
            }
        }
        say("https://no-such-site.example/setup.exe", &Have::default());
    }

    #[test]
    fn joins_the_links_of_a_page() {
        let page = "https://e.com/pub/last/?C=N";
        for (link, url) in [
            ("App-1.exe", "https://e.com/pub/last/App-1.exe"),
            ("./My App.exe?a=1&b=/x", "https://e.com/pub/last/My%20App.exe?a=1&b=/x"),
            ("../old/App-0.exe#top", "https://e.com/pub/old/App-0.exe"),
            ("../../../App.exe", "https://e.com/App.exe"),
            ("/dl/App.exe", "https://e.com/dl/App.exe"),
            ("//get.e.com/App.exe", "https://get.e.com/App.exe"),
            ("http://get.e.com/App.exe", "https://get.e.com/App.exe"),
            ("HTTPS://get.e.com/App.exe?to=http://x", "https://get.e.com/App.exe?to=http://x"),
        ] {
            assert_eq!(join(page, link).as_deref(), Some(url), "{link}");
        }
        for link in ["", "#top", "mailto:a@e.com", "javascript:go('/a.exe')", "ftp://e.com/a.exe", "//e.com"] {
            assert_eq!(join(page, link), None, "{link}");
        }
        assert_eq!(join("https://e.com", "a.exe").as_deref(), Some("https://e.com/a.exe"));
        let html = "<a HREF='a.exe'>ছ</a><a href=b.exe>B</a><a href=\"a.exe\">again</a><a href=\"c.exe?x=1&amp;y=2\"";
        assert_eq!(links(html, "https://e.com/"), ["https://e.com/a.exe", "https://e.com/b.exe", "https://e.com/c.exe?x=1&y=2"]);
    }

    #[test]
    fn finds_the_newest_file_on_a_page() {
        let work = scratch("page");
        let page = |html: &str| web::put("/site/downloads/", Reply { headers: "Content-Type: text/html; charset=utf-8\r\n".into(), ..Reply::new(200, html.as_bytes()) });
        let link = format!("{}/site/downloads/", web::base());
        let body = b"MZ version two of the tool";
        let sha = files::hex(&Sha256::digest(body));
        web::put("/site/Tool-2.0.x64-Setup.exe", Reply::new(200, body));
        web::put("/site/downloads/Tool-2.0.x86-Setup.exe", Reply::new(200, b"MZ version two for old PCs"));
        web::put("/site/Tool-2.0.x64-Setup.exe.sha256", Reply::new(200, format!("{sha} *Tool-2.0.x64-Setup.exe").as_bytes()));
        page("<!DOCTYPE html><a href=\"../Tool-2.0.x64-Setup.exe\">64</a><a href=\"/site/Tool-2.0.x64-Setup.exe.sha256\">hash</a><a href=\"Tool-2.0.x86-Setup.exe\">32</a><a href=\"Tool-2.1.0b.x64-Setup.exe\">beta</a><a href=\"/a.zip.html\">more</a><a href=\"Tool-2.0.arm64-Setup.exe\">");
        let old = Have { file: "Tool-1.9.1.x64-Setup.exe".into(), sha256: "old".into(), mark: String::new() };
        let got = new(go(&link, &old, &work));
        assert_eq!((got.file.file_name().unwrap().to_str(), got.version.as_str(), got.title.as_deref()), (Some("Tool-2.0.x64-Setup.exe"), "2.0", None));
        // The same file is known by its hash, or by its address with the version in it.
        let same = |have: &Have| matches!(go(&link, have, &work), Ok(Fetched::Same { version, .. }) if version == "2.0");
        let known = Have { mark: got.mark.clone(), ..old.clone() };
        assert!(same(&Have { sha256: sha.clone(), ..old.clone() }) && !same(&known), "its hash says it's another one");
        web::put("/site/Tool-2.0.x64-Setup.exe.sha256", Reply::new(404, b""));
        assert!(same(&known));
        web::put("/site/Tool-2.0.x64-Setup.exe.sha256", Reply::new(200, format!("{sha} *Tool-2.0.x64-Setup.exe").as_bytes()));
        drop(got);

        // A new app has to be told which one, and gets just that.
        let Ok(Fetched::Several(all)) = go(&link, &Have::default(), &work) else { panic!("it should have asked") };
        assert_eq!(all.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["Tool-2.0.x64-Setup.exe", "Tool-2.1.0b.x64-Setup.exe", "Tool-2.0.x86-Setup.exe"]);
        let Ok(Fetched::New(got)) = fetch(&link, Some(all[2].clone()), &Have::default(), &work, &mut |_| true) else { panic!() };
        assert_eq!(fs::read(&got.file).unwrap(), b"MZ version two for old PCs");
        drop(got);

        // A mirror with something else in it, and a page with nothing.
        web::put("/site/Tool-2.0.x64-Setup.exe", Reply::new(200, b"MZ not what it should be"));
        assert_eq!(go(&link, &old, &work).err().map(|t| t.what), Some("The download is damaged".into()));
        page("<html><a href=\"/about\">About</a>");
        assert_eq!(go(&link, &old, &work).err().map(|t| t.what), Some("That link opens a web page".into()));
        // An installer the server calls a web page is still one.
        web::put("/site/odd", Reply { headers: "Content-Type: text/html\r\n".into(), ..Reply::new(200, b"MZ called a page by its server") });
        assert_eq!(new(go(&format!("{}/site/odd", web::base()), &Have::default(), &work)).file.file_name().unwrap(), "odd.exe");
        assert!(!work.exists());
    }

    #[test]
    fn follows_a_plain_link() {
        let work = scratch("link");
        let link = |path: &str| format!("{}/plain/{path}", web::base());
        web::put("/plain/Tool%203.1%20setup.exe", Reply { headers: "ETag: \"one\"\r\n".into(), ..Reply::new(200, b"MZ version three point one") });
        web::put("/plain/latest", Reply { headers: format!("Location: {}\r\n", link("Tool%203.1%20setup.exe")), ..Reply::new(302, b"") });
        let got = new(go(&link("latest"), &Have::default(), &work));
        assert_eq!((got.file.file_name().unwrap().to_str(), got.version.as_str(), got.mark.as_str()), (Some("Tool 3.1 setup.exe"), "3.1", "\"one\""));
        // The server says nothing changed, and then that something did.
        let have = Have { file: "Tool 3.1 setup.exe".into(), sha256: "ours".into(), mark: got.mark.clone() };
        assert!(matches!(go(&link("latest"), &have, &work), Ok(Fetched::Same { .. })));
        web::put("/plain/Tool%203.1%20setup.exe", Reply { headers: "ETag: \"two\"\r\n".into(), ..Reply::new(200, b"MZ version three point one, again") });
        assert_eq!(new(go(&link("latest"), &have, &work)).mark, "\"two\"");
        // One that never says so is compared after the download.
        web::put("/plain/quiet.msi", Reply::new(200, b"\xd0\xcf\x11\xe0 a quiet msi file"));
        let have = Have { file: "quiet.msi".into(), sha256: files::hex(&Sha256::digest(b"\xd0\xcf\x11\xe0 a quiet msi file")), mark: String::new() };
        assert!(matches!(go(&link("quiet.msi"), &have, &work), Ok(Fetched::Same { .. })));

        let what = |path: &str| go(&link(path), &Have::default(), &work).err().map(|t| t.what).unwrap_or_default();
        web::put("/plain/page", Reply::new(200, b"\r\n<!DOCTYPE html><title>Download</title>"));
        web::put("/plain/picture.exe", Reply::new(200, b"\x89PNG\r\n\x1a\n and more of it"));
        web::put("/plain/short.exe", Reply::new(200, b"nope"));
        web::put("/plain/private", Reply::new(403, b""));
        assert_eq!(what("page"), "That link opens a web page");
        assert_eq!(what("picture.exe"), "That link isn't an installer");
        assert_eq!(what("short.exe"), "That link isn't an installer");
        assert_eq!(what("nothing"), "There's nothing at that link");
        assert_eq!(what("private"), "127.0.0.1 refused");
        drop(got);
        assert!(!work.exists(), "every download cleans up after itself");
    }
}
