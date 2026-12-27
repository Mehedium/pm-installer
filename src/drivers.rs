//! What doesn't work on this PC for want of a driver, and Windows Update, which may have one.
//!
//! Nothing here knows any brand or model. Every device tells its own numbers, and Windows Update says
//! what it has for them.

use crate::{
    devices::{self, Device, Fault},
    shell, specs,
    trouble::Trouble,
};
use std::{
    collections::{BTreeSet, HashSet},
    io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
#[cfg(feature = "dev")]
use serde::{Deserialize, Serialize};
#[cfg(feature = "dev")]
use std::{fmt::Write as _, fs, time::Duration};

/// This PC, or a folder that stands in for one.
#[derive(Clone, Debug)]
pub struct Here(pub Option<PathBuf>);

impl Here {
    #[cfg(feature = "dev")]
    pub fn pretend(&self) -> Option<Pretend> {
        self.0.as_ref().map(|pc| Pretend::read(pc))
    }

    pub fn devices(&self, gone: bool) -> Vec<Device> {
        #[cfg(feature = "dev")]
        if let Some(pc) = self.pretend() {
            return if gone { pc.devices.into_iter().chain(pc.gone).collect() } else { pc.devices };
        }
        devices::list(gone)
    }

    /// Whether it's connected to a network, and whether its Wi-Fi works.
    pub fn network(&self) -> (bool, bool) {
        #[cfg(feature = "dev")]
        if let Some(pc) = self.pretend() {
            return (pc.connected, pc.wifi);
        }
        devices::network()
    }

    /// Waits for what has shown up because of the last drivers.
    fn settle(&self) {
        if self.0.is_none() {
            devices::wait();
        }
    }
}

/// A device that doesn't work.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub device: Device,
    pub fault: Fault,
}

/// How this PC is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub missing: Vec<Missing>,
    pub connected: bool,
    pub wifi: bool,
}

/// Only looks.
pub fn look(here: &Here) -> Found {
    let (connected, wifi) = here.network();
    let mut missing: Vec<Missing> = here.devices(false).into_iter().filter_map(|device| Some(Missing { fault: device.fault()?, device })).collect();
    // Without a network nothing else can be looked for, so that comes first.
    missing.sort_by_cached_key(|m| (!matches!(m.device.glyph(), specs::Glyph::Network), m.device.glyph() != specs::Glyph::Graphics, m.device.name() == devices::UNKNOWN, m.device.name()));
    Found { missing, connected, wifi }
}

/// How it went.
#[derive(Debug, Default)]
pub struct Came {
    /// How many drivers Windows took.
    pub added: usize,
    pub restart: bool,
    /// What didn't work, by the name of the device.
    pub troubles: Vec<(String, Trouble)>,
    pub stopped: bool,
    /// The devices that Windows Update has nothing for.
    pub without: HashSet<String>,
}

// ───────────────────────────────────────────────────────────── from the internet

/// Asks Windows Update for drivers for the devices with these numbers, and installs them one by
/// one. What it prints is for `heard`.
const ONLINE: &str = r##"
$want = @(IDS)
function Code($e) { while ($e.InnerException) { $e = $e.InnerException }; '0x{0:X8}' -f $e.HResult }
try {
    $session = New-Object -ComObject Microsoft.Update.Session
    $found = $session.CreateUpdateSearcher().Search("IsInstalled=0 and Type='Driver'")
} catch { "#lost|$(Code $_.Exception)"; exit 0 }
$all = @($found.Updates | Where-Object { $want -contains $_.DriverHardwareID })
"#found|$($all.Count)"
foreach ($one in $all) {
    $name = "$($one.DriverModel)" -replace '\|', ' '
    "#get|$($one.DriverHardwareID)|$name"
    # Terms are for a person to read.
    if (-not $one.EulaAccepted) { '#bad|terms'; continue }
    try {
        $list = New-Object -ComObject Microsoft.Update.UpdateColl
        [void]$list.Add($one)
        $load = $session.CreateUpdateDownloader()
        $load.Updates = $list
        $came = $load.Download()
        if ($came.ResultCode -notin 2, 3) { "#bad|$('0x{0:X8}' -f $came.GetUpdateResult(0).HResult)"; continue }
        $put = $session.CreateUpdateInstaller()
        $put.Updates = $list
        $put.ForceQuiet = $true
        $came = $put.Install()
        if ($came.ResultCode -notin 2, 3) { "#bad|$('0x{0:X8}' -f $came.GetUpdateResult(0).HResult)"; continue }
        "#done|$($came.RebootRequired)"
    } catch { "#bad|$(Code $_.Exception)" }
}
"#end"
"##;

/// What the script has printed.
#[derive(Debug, Default, PartialEq)]
struct Heard {
    /// How many there are, once that's known.
    total: Option<usize>,
    /// The number of the device, the name, and how it went, if that's known: whether the PC has to be
    /// restarted, or the code.
    all: Vec<(String, String, Option<Result<bool, String>>)>,
    /// Why there's no answer at all.
    lost: Option<String>,
    over: bool,
}

fn heard(text: &str) -> Heard {
    let mut heard = Heard::default();
    for line in text.lines().filter_map(|l| l.trim().strip_prefix('#')) {
        let mut parts = line.splitn(3, '|');
        let (what, first, second) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        match what {
            "found" => heard.total = first.parse().ok(),
            "get" => heard.all.push((first.to_uppercase(), second.to_owned(), None)),
            "done" => _ = heard.all.last_mut().map(|a| a.2 = Some(Ok(first == "True"))),
            "bad" => _ = heard.all.last_mut().map(|a| a.2 = Some(Err(first.to_owned()))),
            "lost" => heard.lost = Some(first.to_owned()),
            "end" => heard.over = true,
            _ => {}
        }
    }
    heard
}

/// What Windows Update's codes mean.
fn online_trouble(what: &str, code: &str) -> Trouble {
    let (why, fix) = match code.to_uppercase().trim_start_matches("0X") {
        "8024402C" | "80072EE7" | "80072EFD" | "80072EE2" | "80072F78" | "80072EFE" | "8024401C" | "80244022" | "80072F8F" | "80240438" => ("Windows Update can't be reached.", "Look at the internet connection and at the PC's date and time, then try again."),
        "80070422" | "8024002E" => ("Windows Update is turned off on this PC.", "Turn it on again, then try again."),
        "80240016" | "8024000B" | "8024001E" => ("Windows is busy with other updates.", "Wait until they're done, or restart the PC, and try again."),
        "80070070" | "80240006" => ("The disk is full.", "Free up some space and try again."),
        "TERMS" => ("It comes with terms that someone has to agree to first.", "Get it in Windows' settings, under Windows Update, Optional updates."),
        _ => ("Windows Update couldn't finish it.", "Restart the PC and try again. If it keeps happening, get the driver from the maker of the PC."),
    };
    let t = Trouble::new(what, why, fix);
    if code == "terms" { t } else { t.fact("Code", code) }
}

pub fn not_online() -> Trouble {
    Trouble::new("This PC isn't online", "Windows Update is on the internet.", "Connect it to Wi-Fi, a network cable, or an Android phone.")
}

/// Gets drivers from Windows Update for the devices that are `wanted`.
pub fn online(here: &Here, wanted: impl Fn(&Device) -> bool, work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Result<Came, Trouble> {
    const WHAT: &str = "Couldn't look for drivers";
    if !here.network().0 {
        return Err(not_online());
    }
    let mut came = Came::default();
    let mut asked: HashSet<String> = HashSet::new();
    // A new device can turn up once another one works.
    for _ in 0..3 {
        let ask: Vec<Device> = here.devices(false).into_iter().filter(|d| wanted(d) && !asked.contains(&d.id)).collect();
        if ask.is_empty() {
            break;
        }
        asked.extend(ask.iter().map(|d| d.id.clone()));
        tell("Asking Windows Update", None);
        let ids: BTreeSet<&str> = ask.iter().flat_map(|d| d.ids.iter().map(String::as_str)).collect();
        let script = ONLINE.replace("IDS", &ids.iter().map(shell::quote).collect::<Vec<_>>().join(", "));
        let mut follow = |text: &str| {
            let now = heard(text);
            if let (Some(total), Some((_, name, _))) = (now.total, now.all.last()) {
                tell(&format!("Installing {name}"), Some((now.all.len() - 1) as f32 / total.max(1) as f32));
            }
        };
        let text = here.ask(&script, &ask, work, stop, &mut follow).map_err(|e| Trouble::io(WHAT, &e))?;
        let now = heard(&text);
        if let Some(code) = now.lost {
            return Err(online_trouble(WHAT, &code));
        }
        for (id, name, how) in &now.all {
            match how {
                Some(Ok(restart)) => {
                    came.added += 1;
                    came.restart |= restart;
                }
                Some(Err(code)) => came.troubles.push((name.clone(), online_trouble(&format!("{name} couldn't be installed"), code).fact("Device", id))),
                None => {}
            }
        }
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            came.stopped = true;
            return Ok(came);
        }
        if !now.over {
            return Err(Trouble::new(WHAT, "Windows Update didn't answer as it should.", "Restart the PC and try again.").fact("Windows says", text));
        }
        came.without.extend(ask.iter().filter(|d| !now.all.iter().any(|(id, ..)| d.ids.contains(id))).map(|d| d.id.clone()));
        if now.all.is_empty() {
            break;
        }
        here.settle();
    }
    Ok(came)
}

impl Here {
    /// Runs the script, and hands on what it prints.
    fn ask(&self, script: &str, wanted: &[Device], work: &Path, stop: &AtomicBool, follow: &mut dyn FnMut(&str)) -> io::Result<String> {
        #[cfg(feature = "dev")]
        {
            let _ = (script, work);
            let pc = self.0.as_ref().ok_or(io::Error::other("Not in a development build"))?;
            Ok(Pretend::ask(pc, wanted, stop, follow))
        }
        #[cfg(not(feature = "dev"))]
        {
            let _ = wanted;
            let out = shell::command(script, false, None, work, stop, &mut |news| {
                if let shell::News::Printed(text) = news {
                    follow(&text);
                }
            })?;
            Ok(out.text)
        }
    }
}

// ───────────────────────────────────────────────────────────── in plain words

impl Missing {
    /// `asked` says that Windows Update has nothing for it.
    pub fn trouble(&self, asked: bool) -> Trouble {
        let (name, maker, code) = (self.device.name(), self.device.maker(), self.device.problem);
        const LAST: &str = "Look for this PC's model on the site of its maker. If it isn't there either, look up the number below.";
        let (what, why, fix) = match self.fault {
            Fault::NoDriver | Fault::Basic if asked => (format!("There's no driver to find for {}", if name == devices::UNKNOWN { "this device" } else { &name }), "Windows Update has none.", LAST),
            Fault::NoDriver => (format!("{name} has no driver"), "It didn't come with Windows.", "Press Find online."),
            Fault::Basic => (format!("{name} has no driver of its own"), "It runs on the one Windows has for every PC, so it's slow, and the brightness and the resolution may be stuck.", "Press Find online."),
            Fault::Driver if asked => (format!("The driver of {name} doesn't start"), "Windows Update has no other one.", LAST),
            Fault::Driver => (format!("The driver of {name} doesn't start"), "It's damaged, or it doesn't go with this Windows.", "Restart the PC. If that doesn't help, press Find online."),
            Fault::Restart => (format!("{name} needs a restart"), "Its driver is ready.", "Restart the PC."),
            Fault::Waiting => (format!("{name} waits for another device"), "It can't start before that one does.", "Get the others working first, then restart the PC."),
            Fault::Off if code == 29 => (format!("{name} is turned off"), "It's turned off in the BIOS.", "Turn it on there."),
            Fault::Off => (format!("{name} is turned off"), "Someone turned it off in Device Manager.", "Turn it on there: right-click it, then Enable device."),
            Fault::Broken => (format!("{name} may be broken"), "It has a driver, but it doesn't answer as it should.", "Shut the PC down, take it off the power for a minute and start it again. If that and a driver from the maker don't help, it's most likely the part itself."),
        };
        Trouble::new(what, why, fix).fact("Maker", maker).fact("Number", self.device.number()).fact("Code in Device Manager", if code == 0 { String::new() } else { code.to_string() })
    }
}

// ───────────────────────────────────────────────────────────── a pretend PC

/// What's in `devices.toml` of a folder that stands in for a PC.
#[cfg(feature = "dev")]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pretend {
    pub connected: bool,
    pub wifi: bool,
    /// How many milliseconds each driver takes, and each fix.
    pub slow: u64,
    /// The first part of the number of each device that Windows Update has a driver for, its name,
    /// and the code it fails with.
    pub online: Vec<[String; 3]>,
    /// What Diagnostics finds wrong with it.
    #[serde(rename = "ill")]
    pub ills: Vec<Ill>,
    #[serde(rename = "battery")]
    pub power: Option<crate::power::Cell>,
    #[serde(rename = "device")]
    pub devices: Vec<Device>,
    /// They were there once.
    pub gone: Vec<Device>,
}

/// A part of a pretend PC that has a problem, until the right step puts it right.
#[cfg(feature = "dev")]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ill {
    pub part: String,
    /// What the test finds, what it means and what to do, with `|` between them.
    pub said: String,
    /// The name of the step that helps. Empty if none does.
    pub cure: String,
}

#[cfg(feature = "dev")]
impl Pretend {
    pub fn read(pc: &Path) -> Pretend {
        fs::read_to_string(pc.join("devices.toml")).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn write(&self, pc: &Path) -> io::Result<()> {
        fs::create_dir_all(pc)?;
        fs::write(pc.join("devices.toml"), toml::to_string(self).map_err(io::Error::other)?)
    }

    fn ask(pc: &Path, wanted: &[Device], stop: &AtomicBool, follow: &mut dyn FnMut(&str)) -> String {
        let mut now = Pretend::read(pc);
        std::thread::sleep(Duration::from_millis(now.slow));
        let has: Vec<(String, [String; 3])> = wanted.iter().filter_map(|d| Some((d.id.clone(), now.online.iter().find(|o| d.id.starts_with(&o[0]))?.clone()))).collect();
        let mut text = format!("#found|{}\n", has.len());
        for (id, [_, name, code]) in &has {
            let Some(device) = now.devices.iter_mut().find(|d| d.id == *id) else { continue };
            let _ = writeln!(text, "#get|{}|{name}", device.ids[0].to_lowercase());
            follow(&text);
            std::thread::sleep(Duration::from_millis(now.slow * 3));
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return text;
            }
            if code.is_empty() {
                (device.said, device.problem, device.service, device.inf) = (name.clone(), 0, String::new(), "oem90.inf".into());
                text += "#done|False\n";
            } else {
                let _ = writeln!(text, "#bad|{code}");
            }
        }
        let _ = now.write(pc);
        text + "#end"
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::devices::tests::bare;

    const WIFI: [&str; 3] = ["PCI\\VEN_8086&DEV_A0F0&SUBSYS_00748086", "PCI\\VEN_8086&DEV_A0F0", "PCI\\VEN_8086&DEV_A0F0&CC_0280"];
    const GRAPHICS: [&str; 3] = ["PCI\\VEN_1002&DEV_164C&SUBSYS_380117AA", "PCI\\VEN_1002&DEV_164C", "PCI\\VEN_1002&DEV_164C&CC_0300"];
    const SOUND: [&str; 2] = ["HDAUDIO\\FUNC_01&VEN_10EC&DEV_0257&SUBSYS_17AA3801", "HDAUDIO\\FUNC_01&VEN_10EC&DEV_0257"];

    fn device(ids: &[&str]) -> Device {
        bare(ids[0], ids, "")
    }

    #[test]
    fn gets_the_rest_from_windows_update() {
        let base = std::env::temp_dir().join(format!("pm installer drivers online-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (at, work) = (base.join("pc"), base.join("work"));
        Pretend { connected: true, devices: vec![device(&WIFI), device(&SOUND), device(&GRAPHICS)], ..Pretend::default() }.write(&at).unwrap();
        let here = Here(Some(at.clone()));
        let change = |f: &dyn Fn(&mut Pretend)| {
            let mut now = Pretend::read(&at);
            f(&mut now);
            now.write(&at).unwrap();
        };
        let working = || here.devices(false).iter().map(|d| d.fault().is_none()).collect::<Vec<_>>();
        let faulty = |d: &Device| d.fault().is_some_and(Fault::needs_driver);
        let go = |wanted: &dyn Fn(&Device) -> bool| online(&here, wanted, &work, &AtomicBool::new(false), &mut |_, _| {});
        change(&|p| p.connected = false);
        assert_eq!(go(&faulty).unwrap_err(), not_online());
        change(&|p| {
            p.connected = true;
            p.online = vec![["PCI\\VEN_8086".into(), "Intel Wi-Fi 6 AX201".into(), "".into()], ["HDAUDIO".into(), "Realtek Audio".into(), "0x80240016".into()]];
        });
        let first = look(&here);
        assert_eq!((first.connected, first.missing.iter().map(|m| m.device.name()).collect::<Vec<_>>()), (true, ["Wi-Fi adapter", "Graphics", "Sound"].map(String::from).to_vec()));
        // Only what was asked for.
        let one = go(&|d| d.name() == "Graphics").unwrap();
        assert_eq!((one.added, one.without, working()), (0, HashSet::from([device(&GRAPHICS).id]), vec![false; 3]));
        let came = go(&faulty).unwrap();
        assert_eq!((came.added, came.troubles.len(), working()), (1, 1, vec![true, false, false]));
        assert!(came.troubles[0].1.what == "Realtek Audio couldn't be installed" && came.troubles[0].1.why.contains("busy"));
        assert_eq!(came.without, HashSet::from([device(&GRAPHICS).id]));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn follows_what_the_script_prints() {
        assert_eq!(heard("#lost|0x80072EE7").lost.as_deref(), Some("0x80072EE7"));
        let now = heard("Some warning\n#found|2\n#get|pci\\ven_8086&dev_a0f0|Intel | Wi-Fi\n#done|True\n#get|usb\\vid_1&pid_2|Camera\n#bad|0x80240016\n#end\n");
        assert_eq!((now.total, now.over, now.all), (Some(2), true, vec![("PCI\\VEN_8086&DEV_A0F0".into(), "Intel | Wi-Fi".into(), Some(Ok(true))), ("USB\\VID_1&PID_2".into(), "Camera".into(), Some(Err("0x80240016".into())))]));
        assert!(!heard("#found|1\n#get|a|b").over);
        assert!(online_trouble("X", "0x80072ee7").why.contains("reached") && online_trouble("X", "terms").detail.is_empty());
    }

    #[test]
    fn says_plainly_what_a_device_needs() {
        let with = |problem: u32| Missing { device: Device { problem, ..device(&WIFI) }, fault: Device { problem, ..device(&WIFI) }.fault().unwrap() };
        let what = |problem: u32, asked: bool| with(problem).trouble(asked).what;
        assert_eq!(what(28, false), "Wi-Fi adapter has no driver");
        assert_eq!(what(28, true), "There's no driver to find for Wi-Fi adapter");
        assert_eq!(what(43, true), "Wi-Fi adapter may be broken");
        assert_eq!(what(22, false), "Wi-Fi adapter is turned off");
        assert_eq!(what(51, true), "Wi-Fi adapter waits for another device");
        assert_eq!(with(28).trouble(false).detail, "Maker: Intel\nNumber: PCI\\VEN_8086&DEV_A0F0&SUBSYS_00748086\nCode in Device Manager: 28");
    }
}
