//! Apps that came with the PC and that nobody asked for, and antivirus programs.
//!
//! What can be removed is on a list in here. Anything else on a PC doesn't show up at all, so the
//! Store, Windows Defender, drivers with their settings, and what Windows needs can't be removed by
//! mistake.

use crate::{
    installer::{self, Listed},
    shell,
    shop::Places,
    trouble::Trouble,
    win,
};
use std::{
    fs, io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// Packages from the Store and what people call them. A star stands for anything, since some apps
/// have the number of their maker in front.
///
/// Left out on purpose: Get Help, which Windows' own troubleshooters open in, and the parts of Xbox
/// that games need to sign in or that Windows asks for when they're gone. So are small tools that
/// people use, such as Photos, Calculator, Camera, Notepad and Sticky Notes, and the makers' apps
/// for keys, batteries, sound and driver updates.
const KNOWN: [(&str, &str); 84] = [
    ("Clipchamp.Clipchamp", "Clipchamp"),
    ("Microsoft.3DBuilder", "3D Builder"),
    ("Microsoft.549981C3F5F10", "Cortana"),
    ("Microsoft.BingFinance", "Money"),
    ("Microsoft.BingNews", "News"),
    ("Microsoft.BingSports", "Sports"),
    ("Microsoft.BingWeather", "Weather"),
    ("Microsoft.Copilot", "Copilot"),
    ("Microsoft.GamingApp", "Xbox"),
    ("Microsoft.Getstarted", "Tips"),
    ("Microsoft.Messaging", "Messaging"),
    ("Microsoft.Microsoft3DViewer", "3D Viewer"),
    ("Microsoft.MicrosoftJournal", "Journal"),
    ("Microsoft.MicrosoftOfficeHub", "Microsoft 365"),
    ("Microsoft.MicrosoftPowerBIForWindows", "Power BI"),
    ("Microsoft.MicrosoftSolitaireCollection", "Solitaire Collection"),
    ("Microsoft.MixedReality.Portal", "Mixed Reality Portal"),
    // Paint itself is Microsoft.Paint.
    ("Microsoft.MSPaint", "Paint 3D"),
    ("Microsoft.Office.OneNote", "OneNote for Windows 10"),
    ("Microsoft.Office.Sway", "Sway"),
    ("Microsoft.OneConnect", "Mobile Plans"),
    ("Microsoft.OutlookForWindows", "Outlook (new)"),
    ("Microsoft.People", "People"),
    ("Microsoft.PowerAutomateDesktop", "Power Automate"),
    ("Microsoft.Print3D", "Print 3D"),
    ("Microsoft.SkypeApp", "Skype"),
    ("Microsoft.Todos", "To Do"),
    ("Microsoft.Wallet", "Microsoft Pay"),
    ("Microsoft.Windows.DevHome", "Dev Home"),
    ("Microsoft.WindowsCommunicationsApps", "Mail and Calendar"),
    ("Microsoft.WindowsFeedbackHub", "Feedback Hub"),
    ("Microsoft.WindowsMaps", "Maps"),
    ("Microsoft.XboxApp", "Xbox Console Companion"),
    ("Microsoft.YourPhone", "Phone Link"),
    ("Microsoft.ZuneVideo", "Movies & TV"),
    ("MicrosoftCorporationII.MicrosoftFamily", "Family"),
    ("MicrosoftTeams", "Teams"),
    ("MSTeams", "Teams"),
    ("MicrosoftWindows.Client.WebExperience", "Widgets"),
    ("*.AdobeCreativeCloudExpress", "Adobe Express"),
    ("*.AdobePhotoshopExpress", "Photoshop Express"),
    ("*.Asphalt8Airborne", "Asphalt 8"),
    ("*.CaesarsSlotsFreeCasino", "Caesars Slots"),
    ("*.COOKINGFEVER", "Cooking Fever"),
    ("*.DisneyMagicKingdoms", "Disney Magic Kingdoms"),
    ("*.Duolingo-LearnLanguagesforFree", "Duolingo"),
    ("*.FarmVille2CountryEscape", "FarmVille 2"),
    ("*.LinkedInforWindows", "LinkedIn"),
    ("*.MarchofEmpires", "March of Empires"),
    ("*.Netflix", "Netflix"),
    ("*.PicsArt-PhotoStudio", "Picsart"),
    ("*.TuneInRadio", "TuneIn"),
    ("*.Twitter", "X"),
    ("*.WhatsAppDesktop", "WhatsApp"),
    ("*.WinZipUniversal", "WinZip"),
    ("5A894077.McAfeeSecurity", "McAfee Personal Security"),
    ("Amazon.com.Amazon", "Amazon"),
    ("AmazonVideo.PrimeVideo", "Prime Video"),
    ("BytedancePte.Ltd.TikTok", "TikTok"),
    ("C27EB4BA.DropboxOEM", "Dropbox offer"),
    ("Disney.37853FC22B2CE", "Disney+"),
    ("Facebook.317180B0BB486", "Messenger"),
    ("Facebook.Facebook", "Facebook"),
    ("Facebook.Instagram*", "Instagram"),
    ("king.com.BubbleWitch3Saga", "Bubble Witch 3 Saga"),
    ("king.com.CandyCrushFriends", "Candy Crush Friends Saga"),
    ("king.com.CandyCrushSaga", "Candy Crush Saga"),
    ("king.com.CandyCrushSodaSaga", "Candy Crush Soda Saga"),
    ("PandoraMediaInc.*", "Pandora"),
    ("PricelinePartnerNetwork.*", "Booking.com"),
    ("SpotifyAB.SpotifyMusic", "Spotify"),
    ("WildTangentGames.*", "WildTangent Games"),
    ("AcerIncorporated.AcerRegistration", "Acer Registration"),
    ("AD2F1837.HPConnectedMusic", "HP Connected Music"),
    ("AD2F1837.HPConnectedPhotopoweredbySnapfish", "HP Connected Photo"),
    ("AD2F1837.HPJumpStarts", "HP JumpStarts"),
    ("AD2F1837.HPPrivacySettings", "HP Privacy Settings"),
    ("AD2F1837.HPQuickDrop", "HP QuickDrop"),
    ("AD2F1837.HPRegistration", "HP Registration"),
    ("AD2F1837.HPWelcome", "HP Welcome"),
    ("DellInc.DellCustomerConnect", "Dell Customer Connect"),
    ("DellInc.DellDigitalDelivery", "Dell Digital Delivery"),
    ("DellInc.DellMobileConnect", "Dell Mobile Connect"),
    ("DellInc.PartnerPromo", "Dell partner offers"),
];

/// Makers of antivirus programs, as whole words of a program's name.
const SECURITY: [&str; 24] = [
    "mcafee",
    "norton",
    "avast",
    "avg",
    "avira",
    "bitdefender",
    "kaspersky",
    "eset",
    "trend micro",
    "panda dome",
    "panda security",
    "panda free antivirus",
    "webroot",
    "totalav",
    "360 total security",
    "k7",
    "quick heal",
    "sophos",
    "malwarebytes",
    "f secure",
    "bullguard",
    "zonealarm",
    "comodo",
    "reve antivirus",
];

/// What people call a package from the Store, if it's one that can go.
pub fn known(package: &str) -> Option<&'static str> {
    let package = package.to_lowercase();
    let fits = |pattern: &str| {
        let pattern = pattern.to_lowercase();
        match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
            (Some(end), _) => package.ends_with(end),
            (_, Some(start)) => package.starts_with(start),
            _ => package == pattern,
        }
    };
    KNOWN.iter().find(|(pattern, _)| fits(pattern)).map(|(_, name)| *name)
}

/// Whether a name is one of an antivirus program, or of its maker.
pub fn security(name: &str) -> bool {
    let plain: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let words = format!(" {} ", plain.split_whitespace().collect::<Vec<_>>().join(" "));
    SECURITY.iter().any(|maker| words.contains(&format!(" {maker} ")))
}

/// Something that can be removed.
#[derive(Clone, Debug, PartialEq)]
pub struct Bloat {
    pub name: String,
    pub how: How,
}

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// By Windows, under these names.
    Packages(Vec<String>),
    /// Through the uninstaller it came with.
    Own(Listed),
}

impl Bloat {
    pub fn is_antivirus(&self) -> bool {
        matches!(self.how, How::Own(_))
    }
}

/// What became of it.
#[derive(Debug, Default)]
pub struct Gone {
    /// The names of what's off the PC.
    pub removed: Vec<String>,
    pub troubles: Vec<(String, Trouble)>,
    pub restart: bool,
    /// Someone pressed Cancel.
    pub stopped: bool,
}

// ───────────────────────────────────────────────────────────── what's there

/// The apps of whoever's desktop this is. With an ordinary user signed in, an administrator's
/// password makes this program run as someone else, whose apps nobody asked about.
const WHO: &str = r#"$who = @{}
if (-not MINE) { $who.User = ([Security.Principal.NTAccount](Get-CimInstance Win32_ComputerSystem).UserName).Translate([Security.Principal.SecurityIdentifier]).Value }
"#;

/// Prints the packages of this user, and those every new user gets.
const LOOK: &str = r##"Get-AppxPackage @who | Where-Object { -not $_.IsFramework -and -not $_.NonRemovable -and "$($_.SignatureKind)" -ne 'System' } | ForEach-Object { "#app|$($_.Name)" }
Get-AppxProvisionedPackage -Online | ForEach-Object { "#app|$($_.DisplayName)" }
'#end'"##;

/// For new users first. Otherwise a package that stays there could come back.
const REMOVE: &str = r##"$new = @(Get-AppxProvisionedPackage -Online)
foreach ($name in NAMES) {
    if (Test-Path -LiteralPath STOP) { break }
    "#get|$name"
    try {
        $new | Where-Object { $_.DisplayName -eq $name } | ForEach-Object { [void](Remove-AppxProvisionedPackage -Online -PackageName $_.PackageName) }
        Get-AppxPackage -Name $name @who | ForEach-Object { Remove-AppxPackage -Package $_.PackageFullName @who }
        '#done'
    } catch {
        "#bad|$(($_.Exception.Message -replace '\s+', ' ').Trim())"
    }
}
'#end'"##;

fn script(body: &str, to: &Places) -> String {
    WHO.replace("MINE", if to.mine() { "$true" } else { "$false" }) + body
}

/// The packages that are there and on the list, each app once. None if Windows didn't get to the
/// end.
fn among(text: &str) -> Option<Vec<Bloat>> {
    let mut all: Vec<Bloat> = Vec::new();
    for package in text.lines().filter_map(|l| l.trim().strip_prefix("#app|")) {
        let Some(name) = known(package) else { continue };
        match all.iter_mut().find(|b| b.name == name) {
            Some(Bloat { how: How::Packages(names), .. }) if !names.iter().any(|n| n.eq_ignore_ascii_case(package)) => names.push(package.to_owned()),
            Some(_) => {}
            None => all.push(Bloat { name: name.to_owned(), how: How::Packages(vec![package.to_owned()]) }),
        }
    }
    all.sort_by_key(|b| b.name.to_lowercase());
    text.lines().any(|l| l.trim() == "#end").then_some(all)
}

fn antivirus(to: &Places) -> Vec<Bloat> {
    let mut all: Vec<Bloat> = installer::removable(to.pretend.is_some().then_some(to.list.as_str())).into_iter().filter(|p| security(&p.name)).map(|p| Bloat { name: p.name.clone(), how: How::Own(p) }).collect();
    all.sort_by_key(|b| b.name.to_lowercase());
    all.dedup_by(|a, b| a.name == b.name);
    all
}

/// Everything on this PC that can go, antivirus programs first. If Windows doesn't say which apps
/// there are, the rest is still worth showing.
pub fn look(to: &Places, work: &Path) -> (Vec<Bloat>, Option<Trouble>) {
    const WHAT: &str = "Couldn't look for preinstalled apps";
    let mut all = antivirus(to);
    let said = ask(to, LOOK, work, &mut |_| {});
    let trouble = match said {
        Ok(text) => match among(&text) {
            Some(apps) => {
                all.extend(apps);
                None
            }
            None => Some(Trouble::new(WHAT, "Windows didn't answer as it should.", "Restart the PC and try again.").fact("Windows says", text)),
        },
        Err(e) => Some(Trouble::io(WHAT, &e)),
    };
    (all, trouble)
}

// ───────────────────────────────────────────────────────────── removing it

/// What the script has printed so far: each package, and how it went once that's known.
fn heard(text: &str) -> Vec<(String, Option<Result<(), String>>)> {
    let mut all: Vec<(String, Option<Result<(), String>>)> = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix("#get|") {
            all.push((name.to_owned(), None));
        } else if let Some(last) = all.last_mut() {
            match line.strip_prefix("#bad|") {
                Some(why) => last.1 = Some(Err(why.to_owned())),
                None if line == "#done" => last.1 = Some(Ok(())),
                None => {}
            }
        }
    }
    all
}

fn refused(name: &str, said: &str) -> Trouble {
    let has = |codes: &[&str]| codes.iter().any(|c| said.to_uppercase().contains(c));
    let (why, fix) = if has(&["80073D02"]) {
        ("It's open right now.", "Close it and try again.")
    } else if has(&["80070032", "80073CFA"]) {
        ("Windows treats it as a part of itself on this PC.", "Restart the PC and try again. If it still can't be removed, it has to stay.")
    } else {
        ("Windows refused to remove it.", "Restart the PC and try again.")
    };
    Trouble::new(format!("{name} couldn't be removed"), why, fix).fact("Windows says", said)
}

/// Removes these, one after another. A failed one doesn't keep the others from going. After Cancel
/// the one it's at is finished first, since half an app is worse than a whole one.
pub fn remove(to: &Places, what: &[Bloat], work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Gone {
    let mut gone = Gone::default();
    let packages: Vec<(&str, &str)> = what.iter().flat_map(|b| if let How::Packages(names) = &b.how { names.iter().map(|n| (b.name.as_str(), n.as_str())).collect() } else { Vec::new() }).collect();
    let own: Vec<(&str, &Listed)> = what.iter().filter_map(|b| if let How::Own(listed) = &b.how { Some((b.name.as_str(), listed)) } else { None }).collect();
    let all = (packages.len() + own.len()).max(1) as f32;
    if !packages.is_empty() {
        remove_packages(to, &packages, work, stop, &mut |name, n| tell(&format!("Removing {name}"), Some(n as f32 / all)), &mut gone);
    }
    for (i, (name, listed)) in own.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        tell(&format!("Follow the uninstaller of {name}"), Some((packages.len() + i) as f32 / all));
        match uninstall(to, name, listed, work, stop) {
            Ok(Some(restart)) => {
                gone.restart |= restart;
                gone.removed.push((*name).to_owned());
            }
            Ok(None) => {}
            Err(why) => gone.troubles.push(((*name).to_owned(), why)),
        }
    }
    gone.stopped = stop.load(Ordering::Relaxed);
    gone
}

fn remove_packages(to: &Places, packages: &[(&str, &str)], work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, usize), gone: &mut Gone) {
    let called = |package: &str| packages.iter().find(|(_, p)| p.eq_ignore_ascii_case(package)).map_or("", |(name, _)| *name);
    // The script looks for this file between two apps. Ending it in the middle of one could leave
    // that one half removed.
    let sign = work.join(format!("stop removing {}", std::process::id()));
    let _ = fs::remove_file(&sign);
    let names = packages.iter().map(|(_, p)| shell::quote(p)).collect::<Vec<_>>().join(", ");
    let body = REMOVE.replace("NAMES", &names).replace("STOP", &shell::quote(sign.display()));
    let over = AtomicBool::new(false);
    let said = thread::scope(|s| {
        s.spawn(|| {
            while !over.load(Ordering::Relaxed) {
                if stop.load(Ordering::Relaxed) {
                    let _ = fs::create_dir_all(work).and_then(|()| fs::write(&sign, ""));
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        let mut follow = |text: &str| {
            let now = heard(text);
            if let Some((package, _)) = now.last() {
                tell(called(package), now.len() - 1);
            }
        };
        let said = ask(to, &body, work, &mut follow);
        over.store(true, Ordering::Relaxed);
        said
    });
    let _ = fs::remove_file(&sign);
    let text = match said {
        Ok(text) => text,
        Err(e) => return gone.troubles.push(("Preinstalled apps".into(), Trouble::io("The apps couldn't be removed", &e))),
    };
    let how = heard(&text);
    if how.is_empty() && !stop.load(Ordering::Relaxed) {
        return gone.troubles.push(("Preinstalled apps".into(), refused("The apps", &text)));
    }
    let mut names: Vec<&str> = packages.iter().map(|(name, _)| *name).collect();
    names.dedup();
    for name in names {
        // One app can be several packages, and is only gone without any of them.
        let parts: Vec<_> = packages.iter().filter(|(n, _)| *n == name).map(|(_, p)| how.iter().find(|(h, _)| h.eq_ignore_ascii_case(p)).map(|(_, r)| r)).collect();
        if let Some(why) = parts.iter().find_map(|p| if let Some(Some(Err(why))) = p { Some(why) } else { None }) {
            gone.troubles.push((name.to_owned(), refused(name, why)));
        } else if parts.iter().all(|p| matches!(p, Some(Some(Ok(()))))) {
            gone.removed.push(name.to_owned());
        } else if parts.iter().any(|p| matches!(p, Some(None))) {
            gone.troubles.push((name.to_owned(), refused(name, &text)));
        }
    }
}

/// How Windows' settings would start an uninstaller. Many give their path without quotation marks,
/// and Windows Installer is told to repair an app rather than to remove it.
fn command(line: &str) -> String {
    let line = win::expand(line.trim());
    if line.to_lowercase().contains("msiexec")
        && let (Some(from), Some(to)) = (line.find('{'), line.find('}'))
        && from < to
    {
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        return format!("\"{system}\\System32\\msiexec.exe\" /x {} /passive /norestart", &line[from..=to]);
    }
    match installer::file_in(&line) {
        Some(file) if !line.starts_with('"') => format!("\"{file}\"{}", &line[file.len()..]),
        _ => line,
    }
}

/// Starts an antivirus program's own uninstaller and waits for whoever sits in front of it. Returns
/// whether the PC has to be restarted, or nothing if nobody wanted to wait any longer. It stays open
/// then.
fn uninstall(to: &Places, name: &str, listed: &Listed, work: &Path, stop: &AtomicBool) -> Result<Option<bool>, Trouble> {
    let what = || format!("{name} is still on this PC");
    let line = command(&listed.line);
    // A development build only ever starts the ones it made itself.
    if cfg!(feature = "dev") && !to.pretend.as_ref().is_some_and(|pc| installer::file_in(&line).is_some_and(|f| Path::new(f).starts_with(pc))) {
        return Err(Trouble::io(what(), &io::Error::other("Not in a development build")));
    }
    let failed = |e: io::Error| Trouble::io(format!("The uninstaller of {name} didn't start"), &e).fact("Command", &line);
    fs::create_dir_all(work).map_err(failed)?;
    let program = win::Program::start(&line, work, Some(&work.join(format!("uninstaller {}.txt", std::process::id())))).map_err(failed)?;
    // It may hand over to another program, and Windows' list can be a moment behind.
    const GRACE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
    let mut idle: Option<Instant> = None;
    loop {
        let code = program.wait(200);
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let Some(code) = code else { continue };
        if matches!(code, 3010 | 1641) {
            return Ok(Some(true));
        }
        if !listed.there() {
            return Ok(Some(false));
        }
        if program.busy() {
            idle = None;
        } else if idle.get_or_insert_with(Instant::now).elapsed() > GRACE {
            return Err(Trouble::new(what(), "Its uninstaller ended without removing it.", "If it asked for a restart, restart the PC. If its window is still open, follow it to the end. Otherwise look for the removal tool on the site of its maker.").fact("Exit code", code).fact("Command", &line));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Runs a script and hands on what it prints. In a development build a pretend PC answers.
fn ask(to: &Places, body: &str, work: &Path, follow: &mut dyn FnMut(&str)) -> io::Result<String> {
    #[cfg(feature = "dev")]
    {
        let _ = work;
        let pc = to.pretend.as_ref().ok_or(io::Error::other("Not in a development build"))?;
        Ok(Pretend::ask(pc, &script(body, to), follow))
    }
    #[cfg(not(feature = "dev"))]
    {
        let out = shell::command(&script(body, to), false, None, work, &AtomicBool::new(false), &mut |news| {
            if let shell::News::Printed(text) = news {
                follow(&text);
            }
        })?;
        Ok(out.text)
    }
}

// ───────────────────────────────────────────────────────────── a pretend PC

/// What's in `bloat.toml` of a folder that stands in for a PC.
#[cfg(feature = "dev")]
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Pretend {
    /// How many milliseconds each app takes.
    pub slow: u64,
    /// The packages of this user, and those that new ones get.
    pub user: Vec<String>,
    pub new: Vec<String>,
    /// The ones that can't be removed, and what Windows says about it.
    pub stuck: Vec<[String; 2]>,
}

#[cfg(feature = "dev")]
impl Pretend {
    pub fn read(pc: &Path) -> Pretend {
        fs::read_to_string(pc.join("bloat.toml")).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn write(&self, pc: &Path) -> io::Result<()> {
        fs::create_dir_all(pc)?;
        fs::write(pc.join("bloat.toml"), toml::to_string(self).map_err(io::Error::other)?)
    }

    /// Does what PowerShell would do with the script.
    fn ask(pc: &Path, script: &str, follow: &mut dyn FnMut(&str)) -> String {
        let mut now = Pretend::read(pc);
        thread::sleep(Duration::from_millis(now.slow));
        let quoted = |text: &str| -> Vec<String> { text.split('\'').skip(1).step_by(2).map(str::to_owned).collect() };
        let line = |start: &str| script.lines().find_map(|l| l.trim().strip_prefix(start)).map(quoted).unwrap_or_default();
        let (names, sign) = (line("foreach ($name in "), line("if (Test-Path "));
        if names.is_empty() {
            return now.user.iter().chain(&now.new).map(|n| format!("#app|{n}\n")).collect::<String>() + "#end";
        }
        let mut text = String::new();
        for name in names {
            if sign.first().is_some_and(|s| Path::new(s).exists()) {
                break;
            }
            text += &format!("#get|{name}\n");
            follow(&text);
            thread::sleep(Duration::from_millis(now.slow));
            if let Some([_, why]) = now.stuck.iter().find(|[n, _]| *n == name) {
                text += &format!("#bad|{why}\n");
                continue;
            }
            now.user.retain(|n| *n != name);
            now.new.retain(|n| *n != name);
            let _ = now.write(pc);
            text += "#done\n";
        }
        text + "#end"
    }
}

/// One that went and two that didn't, for pictures.
#[cfg(feature = "dev")]
pub fn sample() -> Gone {
    let troubles = [("Cortana", "Deployment failed with HRESULT: 0x80073CFA, Removal failed."), ("Skype", "Deployment failed with HRESULT: 0x80073D02, The package is in use.")];
    Gone { removed: vec!["Candy Crush Saga".into()], troubles: troubles.map(|(name, said)| (name.to_owned(), refused(name, said))).into(), ..Gone::default() }
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;
    use crate::queue::tests::{Clean, pretend_pc};
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    #[test]
    fn only_offers_what_can_go() {
        // The packages of a real Windows 10 and 11 that have to stay.
        const STAYS: [&str; 34] = [
            "Microsoft.WindowsStore",
            "Microsoft.StorePurchaseApp",
            "Microsoft.DesktopAppInstaller",
            "Microsoft.SecHealthUI",
            "Microsoft.Windows.SecHealthUI",
            "Microsoft.MicrosoftEdge.Stable",
            "Microsoft.VCLibs.140.00",
            "Microsoft.UI.Xaml.2.8",
            "Microsoft.NET.Native.Runtime.2.2",
            "Microsoft.WindowsAppRuntime.1.6",
            "Microsoft.Services.Store.Engagement",
            "Microsoft.HEIFImageExtension",
            "Microsoft.VP9VideoExtensions",
            "Microsoft.WebMediaExtensions",
            "Microsoft.LanguageExperiencePackbn-BD",
            "Microsoft.GetHelp",
            "Microsoft.Windows.Photos",
            "Microsoft.WindowsCalculator",
            "Microsoft.WindowsCamera",
            "Microsoft.WindowsNotepad",
            "Microsoft.Paint",
            "Microsoft.ScreenSketch",
            "Microsoft.MicrosoftStickyNotes",
            "Microsoft.WindowsTerminal",
            "Microsoft.XboxIdentityProvider",
            "Microsoft.Xbox.TCUI",
            "Microsoft.XboxGamingOverlay",
            "Microsoft.Windows.ShellExperienceHost",
            "Microsoft.Windows.StartMenuExperienceHost",
            "RealtekSemiconductorCorp.RealtekAudioControl",
            "NVIDIACorp.NVIDIAControlPanel",
            "AppUp.IntelGraphicsExperience",
            "AdvancedMicroDevicesInc-2.AMDRadeonSoftware",
            "DolbyLaboratories.DolbyAudio",
        ];
        assert_eq!(STAYS.iter().filter(|p| known(p).is_some()).collect::<Vec<_>>(), Vec::<&&str>::new());
        for (package, name) in [("microsoft.windowscommunicationsapps", "Mail and Calendar"), ("4DF9E0F8.Netflix", "Netflix"), ("Facebook.InstagramBeta", "Instagram"), ("MSTeams", "Teams"), ("7EE7776C.LinkedInforWindows", "LinkedIn")] {
            assert_eq!(known(package), Some(name));
        }
        // Nothing on the list is so short that it fits half of Windows.
        assert!(KNOWN.iter().all(|(p, name)| p.trim_matches('*').len() >= 7 && !name.is_empty() && p.matches('*').count() <= 1));

        for name in ["McAfee LiveSafe", "WebAdvisor by McAfee", "Norton 360", "AVG AntiVirus FREE", "ESET Security", "Kaspersky", "REVE Antivirus", "F-Secure SAFE"] {
            assert!(security(name), "{name}");
        }
        for name in ["Windows Defender", "Microsoft Defender", "Panda3D", "K7zip", "Resetter", "Avgas calculator", "Nortons", ""] {
            assert!(!security(name), "{name}");
        }
    }

    #[test]
    fn reads_what_windows_says() {
        let text = "#app|MicrosoftTeams\n#app|Microsoft.WindowsStore\n#app|Microsoft.BingNews\r\n#app|MSTeams\n#app|MicrosoftTeams\n#app|Microsoft.BingNews\n";
        assert!(among(text).is_none(), "it stopped in the middle");
        let all = among(&format!("{text}#end")).unwrap();
        let names = |b: &Bloat| if let How::Packages(p) = &b.how { p.join(" ") } else { String::new() };
        assert_eq!(all.iter().map(|b| (b.name.as_str(), names(b))).collect::<Vec<_>>(), [("News", "Microsoft.BingNews".to_owned()), ("Teams", "MicrosoftTeams MSTeams".to_owned())]);

        let how = heard("#get|A\n#done\n#get|B\r\n#bad|It said no\n#get|C\n");
        assert_eq!(how, [("A".to_owned(), Some(Ok(()))), ("B".to_owned(), Some(Err("It said no".to_owned()))), ("C".to_owned(), None)]);
    }

    #[test]
    fn starts_uninstallers_as_windows_would() {
        assert_eq!(command("C:\\Program Files\\Avast Software\\Avast\\setup\\Instup.exe /control_panel"), "\"C:\\Program Files\\Avast Software\\Avast\\setup\\Instup.exe\" /control_panel");
        assert_eq!(command(" \"C:\\Program Files\\McAfee\\MSC\\mcuihost.exe\" /id:uninstall "), "\"C:\\Program Files\\McAfee\\MSC\\mcuihost.exe\" /id:uninstall");
        assert!(command("MsiExec.exe /I{0A1B2C3D-0000-1111-2222-333344445555}").ends_with("\\System32\\msiexec.exe\" /x {0A1B2C3D-0000-1111-2222-333344445555} /passive /norestart"));
    }

    #[test]
    fn removes_what_was_picked_and_nothing_else() {
        let root = std::env::temp_dir().join(format!("pm installer bloat-{}", std::process::id()));
        let key = format!("Software\\PM Installer Test bloat-{}", std::process::id());
        let _clean = Clean(root.clone(), key.clone());
        // Another test points the usual list somewhere else.
        let mut to = pretend_pc(&root, &key);
        to.list = format!("{key}\\list");
        let (pc, work) = (root.join("this pc"), root.join("work"));
        let packages = |all: &[&str]| all.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
        let stuck = [["Microsoft.People", "Deployment failed with HRESULT: 0x80073CFA, Removal failed."]].map(|s| s.map(str::to_owned)).to_vec();
        Pretend { slow: 0, user: packages(&["MSTeams", "Microsoft.WindowsStore", "Microsoft.People", "Microsoft.BingNews"]), new: packages(&["MicrosoftTeams", "Microsoft.WindowsStore", "Microsoft.YourPhone"]), stuck }.write(&pc).unwrap();
        // One uninstaller works, one gives up, and the third isn't one of ours.
        let list = |name: &str, line: &str| {
            let (one, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!("{key}\\list\\{name}")).unwrap();
            one.set_value("DisplayName", &name).unwrap();
            one.set_value("UninstallString", &line).unwrap();
        };
        let batch = |file: &str, text: &str| {
            let file = pc.join(file);
            fs::write(&file, format!("@echo off\r\n{text}\r\n")).unwrap();
            format!("\"{}\"", file.display())
        };
        list("Avast Free Antivirus", &batch("take away.cmd", &format!("reg delete \"HKCU\\{key}\\list\\Avast Free Antivirus\" /f >nul")));
        list("Norton 360", &batch("give up.cmd", "exit /b 5"));
        list("McAfee LiveSafe", "\"C:\\Windows\\System32\\whoami.exe\"");
        list("VLC media player", "\"C:\\Windows\\System32\\whoami.exe\"");

        let names = |all: &[Bloat]| all.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
        let (all, trouble) = look(&to, &work);
        assert!(trouble.is_none());
        assert_eq!(names(&all), ["Avast Free Antivirus", "McAfee LiveSafe", "Norton 360", "News", "People", "Phone Link", "Teams"]);

        let picked: Vec<Bloat> = all.iter().filter(|b| b.name != "News").cloned().collect();
        let mut said = Vec::new();
        let gone = remove(&to, &picked, &work, &AtomicBool::new(false), &mut |now, share| said.push((now.to_owned(), share.unwrap())));
        assert_eq!(gone.removed, ["Phone Link", "Teams", "Avast Free Antivirus"]);
        assert_eq!(gone.troubles.iter().map(|(name, t)| (name.as_str(), t.what.as_str())).collect::<Vec<_>>(), [("People", "People couldn't be removed"), ("McAfee LiveSafe", "McAfee LiveSafe is still on this PC"), ("Norton 360", "Norton 360 is still on this PC")]);
        assert!(gone.troubles[2].1.detail.contains("Exit code: 5") && !gone.restart && !gone.stopped, "{:?}", gone.troubles);
        assert!(said.windows(2).all(|w| w[0].1 <= w[1].1) && said[0].0 == "Removing People" && said.last().unwrap().0 == "Follow the uninstaller of Norton 360", "{said:?}");
        assert_eq!(names(&look(&to, &work).0), ["McAfee LiveSafe", "Norton 360", "News", "People"]);
        let left = Pretend::read(&pc);
        assert_eq!((left.user, left.new), (packages(&["Microsoft.WindowsStore", "Microsoft.People", "Microsoft.BingNews"]), packages(&["Microsoft.WindowsStore"])));
    }

    #[test]
    fn cancel_finishes_the_one_it_is_at() {
        let root = std::env::temp_dir().join(format!("pm installer bloat stop-{}", std::process::id()));
        let key = format!("Software\\PM Installer Test bloat stop-{}", std::process::id());
        let _clean = Clean(root.clone(), key.clone());
        let mut to = pretend_pc(&root, &key);
        to.list = format!("{key}\\list");
        let (pc, work) = (root.join("this pc"), root.join("work"));
        let user: Vec<String> = ["Microsoft.BingNews", "Microsoft.BingSports", "Microsoft.BingWeather"].map(str::to_owned).to_vec();
        Pretend { slow: 400, user, ..Pretend::default() }.write(&pc).unwrap();
        let all = look(&to, &work).0;
        let stop = AtomicBool::new(false);
        let gone = remove(&to, &all, &work, &stop, &mut |_, _| stop.store(true, Ordering::Relaxed));
        assert!(gone.stopped && gone.troubles.is_empty());
        assert_eq!(gone.removed, ["News"]);
        assert_eq!(Pretend::read(&pc).user.len(), 2);
    }

    /// The scripts themselves, with stand-ins for Windows' own commands, so nothing here changes.
    #[test]
    fn the_scripts_say_what_the_app_listens_for() {
        const STAND_INS: &str = r#"function Get-AppxPackage($Name, $User) {
    $all = @(@{ Name = 'Microsoft.BingNews' }, @{ Name = 'Microsoft.People' }, @{ Name = 'Microsoft.WindowsStore' }, @{ Name = 'Microsoft.SkypeApp'; NonRemovable = $true })
    $all | Where-Object { -not $Name -or $_.Name -eq $Name } | ForEach-Object { [pscustomobject]@{ Name = $_.Name; PackageFullName = "$($_.Name)_1"; IsFramework = $false; NonRemovable = [bool]$_.NonRemovable; SignatureKind = 'Store' } }
}
function Get-AppxProvisionedPackage([switch]$Online) { [pscustomobject]@{ DisplayName = 'Microsoft.BingNews'; PackageName = 'news for new ones' } }
function Remove-AppxProvisionedPackage([switch]$Online, $PackageName) { [IO.File]::AppendAllText($log, "new: $PackageName`n") }
function Remove-AppxPackage($Package, $User) {
    if ($Package -like '*People*') { throw "Deployment failed`nwith HRESULT: 0x80073CFA" }
    [IO.File]::AppendAllText($log, "user: $Package`n")
}
"#;
        let root = std::env::temp_dir().join(format!("pm installer bloat script-{}", std::process::id()));
        let _clean = Clean(root.clone(), format!("Software\\PM Installer Test bloat script-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let (log, sign) = (root.join("log.txt"), root.join("stop"));
        let run = |body: &str| {
            let start = format!("$log = {}\n{STAND_INS}{}", shell::quote(log.display()), WHO.replace("MINE", "$true"));
            shell::run(&(start + body), &root, &AtomicBool::new(false)).unwrap().text
        };
        assert_eq!(among(&run(LOOK)).unwrap().iter().map(|b| b.name.clone()).collect::<Vec<_>>(), ["News", "People"]);

        let names = ["Microsoft.BingNews", "Microsoft.People", "Microsoft.Todos"].map(shell::quote).join(", ");
        let body = REMOVE.replace("NAMES", &names).replace("STOP", &shell::quote(sign.display()));
        let how = heard(&run(&body));
        assert!(matches!(&how[..], [(a, Some(Ok(()))), (b, Some(Err(why))), (c, Some(Ok(())))] if a == "Microsoft.BingNews" && b == "Microsoft.People" && why == "Deployment failed with HRESULT: 0x80073CFA" && c == "Microsoft.Todos"), "{how:?}");
        assert_eq!(fs::read_to_string(&log).unwrap(), "new: news for new ones\nuser: Microsoft.BingNews_1\n", "new accounts come first");
        fs::write(&sign, "").unwrap();
        assert!(heard(&run(&body)).is_empty());
    }

    /// What this PC would be offered. It only reads.
    #[test]
    #[ignore = "asks this PC"]
    fn what_this_pc_has() {
        let work = std::env::temp_dir().join("pm installer bloat read");
        for who in ["$true", "$false"] {
            let text = shell::run(&(WHO.replace("MINE", who) + &LOOK.replace("Get-AppxProvisionedPackage -Online", "@()")), &work, &AtomicBool::new(false)).unwrap().text;
            println!("{who}: {:?}", among(&text).map(|all| all.into_iter().map(|b| b.name).collect::<Vec<_>>()).ok_or(text));
        }
        println!("{:?}", installer::removable(None).into_iter().filter(|p| security(&p.name)).map(|p| (p.name.clone(), command(&p.line))).collect::<Vec<_>>());
    }
}
