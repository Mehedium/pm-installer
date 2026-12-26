//! What can be done about a part that doesn't work: the gentlest step first. A development build
//! changes nothing here, it only pretends to.

use super::{Part, Part::*, Script, plug, sound};
use crate::{
    devices::{Device, Fault},
    drivers::{self, Here},
    specs,
    trouble::Trouble,
    win::{self, Library},
};
use std::{ffi::c_void, io, mem, path::Path, ptr, sync::atomic::AtomicBool, thread, time::Duration};
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::*,
    UI::{
        Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput},
        WindowsAndMessaging::{SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SystemParametersInfoW},
    },
};

/// How a step does what it does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Script(&'static str),
    /// Turns on the sound, or with `true` the microphone.
    Hear(bool),
    Pick,
    /// Windows' privacy switch for this.
    Allow(&'static str),
    /// Turns the devices of the part off and on again.
    Device,
    Driver,
    /// Sticky keys, filter keys and the like.
    Keys,
    Graphics,
    Disk,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub name: &'static str,
    act: Act,
    /// What to ask before it, with what gets lost. Empty for one that costs nothing.
    pub ask: &'static str,
}

/// How a step went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Did {
    pub said: String,
    /// It only counts once the PC has restarted.
    pub restart: bool,
    /// There was nothing for it to change, so nobody has to try whether it helped.
    pub idle: bool,
}

const fn step(name: &'static str, act: Act) -> Step {
    Step { name, act, ask: "" }
}

const fn script(name: &'static str) -> Step {
    step(name, Act::Script(name))
}

const DEVICE: Step = step("Restart the device", Act::Device);
const ADAPTER: Step = step("Restart the adapter", Act::Device);
pub const DRIVER: Step = step("Find a driver online", Act::Driver);
const GRAPHICS: Step = step("Restart the graphics", Act::Graphics);
const NETWORK: Step = Step { ask: "Fixed network addresses are deleted. The PC has to restart afterwards.", ..script("Reset the network") };
const FIREWALL: Step = Step { ask: "Every rule that was added to it is deleted.", ..script("Reset the firewall") };
const UPDATE: Step = Step { ask: "What it has downloaded and the list of past updates are deleted.", ..script("Reset Windows Update") };
/// Not one of the steps: it only opens a menu that needs someone who knows it.
pub const OPTIONS: Step = Step { ask: "The PC restarts right away and shows them before Windows starts.", ..script("Startup options") };

/// What helps with a part, gentlest first.
pub fn steps(part: Part) -> &'static [Step] {
    match part {
        Drivers => const { &[DRIVER] },
        Sound => const { &[step("Turn on the sound", Act::Hear(false)), step("Pick the right output", Act::Pick), script("Restart the sound"), DEVICE, DRIVER] },
        Microphone => const { &[step("Allow the microphone", Act::Allow("microphone")), step("Turn on the microphone", Act::Hear(true)), DEVICE, DRIVER] },
        Camera => const { &[step("Allow the camera", Act::Allow("webcam")), DEVICE, DRIVER] },
        Wifi => const { &[script("Turn on Wi-Fi"), ADAPTER, DRIVER] },
        Cable => const { &[ADAPTER, DRIVER] },
        Internet => const { &[script("Turn on Wi-Fi"), script("Get a new address"), script("Clear the DNS cache"), script("Turn off the proxy"), ADAPTER, DRIVER, NETWORK, FIREWALL] },
        Bluetooth => const { &[script("Turn on Bluetooth"), script("Restart the Bluetooth service"), DEVICE, DRIVER] },
        Keyboard => const { &[step("Turn off sticky and filter keys", Act::Keys), DEVICE, DRIVER] },
        Touchpad => const { &[script("Turn on the touchpad"), DEVICE, DRIVER] },
        Mouse | Jack | Card => const { &[DEVICE, DRIVER] },
        Usb => const { &[script("Turn off power saving for USB"), step("Restart the USB controller", Act::Device), DRIVER] },
        Screen | Hdmi => const { &[GRAPHICS, DRIVER] },
        Battery => const { &[step("Restart the battery device", Act::Device)] },
        Update => const { &[script("Restart the services of Windows Update"), UPDATE, script("Repair Windows files")] },
        Windows => const { &[script("Restart the taskbar"), script("Repair Windows files"), script("Quick virus scan")] },
        Speed => const { &[script("Busiest programs")] },
        Shutdown => const { &[script("Turn off fast startup")] },
        Disk => const { &[step("Check the disk", Act::Disk)] },
        Memory => const { &[script("Test the memory")] },
    }
}

/// How to find out whether a step has helped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum After {
    /// The part's own test says so.
    Test,
    /// Only a person can tell.
    Ask,
    /// It only tells something, or it shows later.
    Nothing,
}

pub fn after(part: Part) -> After {
    match part {
        Speed | Shutdown | Disk | Memory => After::Nothing,
        // A restarted taskbar or repaired files don't undo a blue screen.
        Windows => After::Ask,
        _ if part.alone() => After::Test,
        _ => After::Ask,
    }
}

/// What to say when none of it has helped.
pub fn hopeless(part: Part) -> &'static str {
    match part {
        Drivers => "Look for this PC's model on the site of its maker",
        Internet => "Nothing here helped, so it's probably the router or its line",
        Windows | Update => "Nothing here helped, so Windows probably has to be installed again",
        _ => "Nothing here helped, so the part itself is probably faulty",
    }
}

impl Step {
    /// Does it. `Err` says why it couldn't.
    pub fn run(&self, part: Part, here: &Here, work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Result<Did, Trouble> {
        tell(self.name, None);
        #[cfg(feature = "dev")]
        if self.act != Act::Driver {
            return super::pretend::fix(here, part, self.name, stop);
        }
        self.really(part, here, work, stop, tell)
    }

    fn really(&self, part: Part, here: &Here, work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Result<Did, Trouble> {
        let failed = |e: io::Error| Trouble::io(format!("{} didn't work", self.name), &e);
        let said = |said: String| Did { idle: said.contains(" already"), said, restart: false };
        match self.act {
            Act::Script(name) => ran(self.name, &Script::named(name).script.replace("RADIO", &radio(name)), Script::named(name).cmd(), work, stop, tell),
            Act::Allow(what) => ran(self.name, &Script::named("Allow it").script.replace("WHAT", what), false, work, stop, tell),
            Act::Hear(input) => sound::unmute(input).map(said).map_err(failed),
            Act::Pick => sound::pick().map(said).map_err(failed),
            Act::Keys => keys().map(said).map_err(failed),
            Act::Graphics => graphics().map(said).map_err(failed),
            Act::Device => devices(self.name, part, here),
            Act::Disk => {
                let system = std::env::var("SystemDrive").ok().and_then(|d| plug::number(Path::new(&(d + "\\"))));
                let all = specs::disks(work, stop).map_err(failed)?;
                if let Some(bad) = all.iter().find(|d| d.failing && Some(d.number) == system) {
                    return Err(Trouble::new("This disk is failing", "A repair makes it work hard, and that can finish it off.", "Copy the files to another disk first, then replace it.").fact("Disk", &bad.name));
                }
                ran(self.name, &Script::named("Check the disk").script, true, work, stop, tell)
            }
            Act::Driver => {
                let wanted = |d: &Device| if part == Drivers { d.fault().is_some_and(Fault::needs_driver) } else { part.owns(d) };
                let came = drivers::online(here, wanted, work, stop, tell)?;
                if let (0, Some((_, why))) = (came.added, came.troubles.into_iter().next()) {
                    return Err(why);
                }
                Ok(Did { said: match came.added { 0 => "Windows Update has none for it".into(), 1 => "Windows Update had one".into(), n => format!("Windows Update had {n}") }, restart: came.restart, idle: came.added == 0 })
            }
        }
    }
}

/// Runs a script of a step. What it printed is what there is to say about it.
fn ran(name: &str, text: &str, cmd: bool, work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Result<Did, Trouble> {
    const RESTART: u32 = 3010;
    let mut follow = |news| {
        if let crate::shell::News::Printed(text) = news {
            let last: &str = str::lines(&text).rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
            // Both Windows' tools for repairs say how far they are.
            let share = last.split('%').next().and_then(|t| t.rsplit([' ', '[', '=']).find(|w| !w.is_empty())).and_then(|n| n.parse::<f32>().ok()).filter(|_| last.contains('%'));
            tell(name, share.map(|s| s / 100.0));
        }
    };
    let out = crate::shell::command(text, cmd, None, work, stop, &mut follow).map_err(|e| Trouble::io(format!("{name} didn't work"), &e))?;
    match out.code {
        _ if out.stopped => Err(Trouble::new("Cancelled", "", "")),
        0 | RESTART => Ok(Did { said: out.text, restart: out.code == RESTART, idle: false }),
        code => Err(Trouble::new(format!("{name} didn't work"), "Windows couldn't finish it.", "Restart the PC and try again.").fact("Code", code).fact("Windows says", out.text)),
    }
}

/// Turns on the radio of Wi-Fi or Bluetooth, the way Windows' own settings do.
fn radio(name: &str) -> String {
    let kind = if name.ends_with("Wi-Fi") { "WiFi" } else { "Bluetooth" };
    format!(
        r#"Add-Type -AssemblyName System.Runtime.WindowsRuntime
$wait = @([WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]
function Get-Answer($asked, $type) {{ $task = $wait.MakeGenericMethod($type).Invoke($null, @($asked)); [void]$task.Wait(15000); $task.Result }}
[void][Windows.Devices.Radios.Radio, Windows.System.Devices, ContentType = WindowsRuntime]
[void][Windows.Devices.Radios.RadioAccessStatus, Windows.System.Devices, ContentType = WindowsRuntime]
[void](Get-Answer ([Windows.Devices.Radios.Radio]::RequestAccessAsync()) ([Windows.Devices.Radios.RadioAccessStatus]))
$all = @(Get-Answer ([Windows.Devices.Radios.Radio]::GetRadiosAsync()) ([Collections.Generic.IReadOnlyList[Windows.Devices.Radios.Radio]]) | Where-Object {{ "$($_.Kind)" -eq '{kind}' }})
if (-not $all) {{ 'Windows sees none. A key or a switch on the PC may have turned it off.' }}
foreach ($one in $all) {{
    if ("$($one.State)" -eq 'On') {{ "$($one.Name) was on already"; continue }}
    $came = Get-Answer ($one.SetStateAsync([Windows.Devices.Radios.RadioState]::On)) ([Windows.Devices.Radios.RadioAccessStatus])
    if ("$($one.State)" -eq 'On' -or "$came" -eq 'Allowed') {{ "$($one.Name) is on now" }} else {{ "$($one.Name) can't be turned on from here. Look for a key or a switch on the PC." }}
}}
"#
    )
}

/// Sticky keys, filter keys and toggle keys make a keyboard seem broken.
fn keys() -> io::Result<String> {
    const ON: u32 = 1;
    // What asks for it, what sets it, and how many numbers it has.
    const ALL: [(&str, u32, u32, usize); 3] = [("Filter keys", 0x32, 0x33, 6), ("Toggle keys", 0x34, 0x35, 2), ("Sticky keys", 0x3a, 0x3b, 2)];
    let mut were = Vec::new();
    for (name, get, set, numbers) in ALL {
        let size = (numbers * 4) as u32;
        let mut now = [0u32; 6];
        now[0] = size;
        unsafe {
            if SystemParametersInfoW(get, size, now.as_mut_ptr().cast(), 0) == 0 || now[1] & ON == 0 {
                continue;
            }
            now[1] &= !ON;
            if SystemParametersInfoW(set, size, now.as_mut_ptr().cast(), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        were.push(name);
    }
    Ok(if were.is_empty() { "They were off already".into() } else { format!("{} were on. They're off now", were.join(" and ")) })
}

/// The keys Windows itself has for that: Windows, Ctrl, Shift and B.
fn graphics() -> io::Result<String> {
    const KEYS: [u16; 4] = [0x5b, 0x11, 0x10, 0x42];
    let key = |key: u16, up: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } } };
    let all: Vec<INPUT> = KEYS.iter().map(|k| key(*k, false)).chain(KEYS.iter().rev().map(|k| key(*k, true))).collect();
    if unsafe { SendInput(all.len() as u32, all.as_ptr(), size_of::<INPUT>() as i32) } as usize != all.len() {
        return Err(io::Error::last_os_error());
    }
    thread::sleep(Duration::from_secs(4));
    Ok("The screen went dark for a moment".into())
}

/// What PM Installer and Windows themselves run from. None if that can't be told.
fn needed() -> Option<Vec<String>> {
    let exe = std::env::current_exe().ok()?;
    let mut all = plug::under(&exe)?;
    all.extend(plug::under(Path::new(&(std::env::var("SystemDrive").ok()? + "\\")))?);
    Some(all)
}

/// Which of them can be restarted without pulling the drive from under this app.
fn safe<'a>(part: Part, all: &'a [Device], needed: Option<&[String]>) -> Vec<&'a Device> {
    all.iter().filter(|d| match needed {
        Some(needed) => !needed.iter().any(|id| id.eq_ignore_ascii_case(&d.id)),
        // Then nothing that a drive can hang on.
        None => !matches!(part, Usb | Card),
    }).collect()
}

/// Turns the devices of a part off and on again.
fn devices(name: &str, part: Part, here: &Here) -> Result<Did, Trouble> {
    let all: Vec<Device> = here.devices(false).into_iter().filter(|d| part.owns(d) && d.fault() != Some(Fault::NoDriver)).collect();
    if all.is_empty() {
        return Err(Trouble::new("There's no device to restart", "This PC has none for it, or none with a driver.", ""));
    }
    let some = safe(part, &all, needed().as_deref());
    if some.is_empty() {
        return Err(Trouble::new("It can't be restarted from here", "PM Installer's own drive is on it.", "Restart the PC instead."));
    }
    let (mut said, mut restart, mut trouble) = (Vec::new(), false, None);
    for device in some {
        match restarted(&device.id) {
            Ok(needs) => {
                restart |= needs;
                said.push(format!("{}{}", device.name(), if needs { " restarts with the PC" } else { " was restarted" }));
            }
            Err(e) => trouble = trouble.or(Some(Trouble::io(format!("{name} didn't work"), &e).fact("Device", device.name()))),
        }
    }
    // It takes a moment until everything on it is back.
    thread::sleep(Duration::from_secs(3));
    match trouble {
        Some(why) if said.is_empty() => Err(why),
        _ => Ok(Did { said: said.join("\n"), restart, idle: false }),
    }
}

/// Restarts one device, and says whether that has to wait for the PC to restart. Windows does it as
/// one thing, so it can't stay turned off in between.
fn restarted(id: &str) -> io::Result<bool> {
    type Create = unsafe extern "system" fn(*const c_void, *const c_void) -> isize;
    type Open = unsafe extern "system" fn(isize, *const u16, *const c_void, u32, *mut SP_DEVINFO_DATA) -> i32;
    type Set = unsafe extern "system" fn(isize, *const SP_DEVINFO_DATA, *const SP_PROPCHANGE_PARAMS, u32) -> i32;
    type Call = unsafe extern "system" fn(u32, isize, *const SP_DEVINFO_DATA) -> i32;
    type Get = unsafe extern "system" fn(isize, *const SP_DEVINFO_DATA, *mut SP_DEVINSTALL_PARAMS_W) -> i32;
    type Destroy = unsafe extern "system" fn(isize) -> i32;
    let library = Library::open("setupapi.dll")?;
    let ok = |result: i32| if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) };
    unsafe {
        let (create, open, set): (Create, Open, Set) = (library.get(c"SetupDiCreateDeviceInfoList")?, library.get(c"SetupDiOpenDeviceInfoW")?, library.get(c"SetupDiSetClassInstallParamsW")?);
        let (call, get, destroy): (Call, Get, Destroy) = (library.get(c"SetupDiCallClassInstaller")?, library.get(c"SetupDiGetDeviceInstallParamsW")?, library.get(c"SetupDiDestroyDeviceInfoList")?);
        let list = create(ptr::null(), ptr::null());
        if list == -1 {
            return Err(io::Error::last_os_error());
        }
        let restart = || {
            let mut device = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..mem::zeroed() };
            ok(open(list, win::wide(id).as_ptr(), ptr::null(), 0, &mut device))?;
            let how = SP_PROPCHANGE_PARAMS { ClassInstallHeader: SP_CLASSINSTALL_HEADER { cbSize: size_of::<SP_CLASSINSTALL_HEADER>() as u32, InstallFunction: DIF_PROPERTYCHANGE }, StateChange: DICS_PROPCHANGE, Scope: DICS_FLAG_CONFIGSPECIFIC, HwProfile: 0 };
            ok(set(list, &device, &how, size_of::<SP_PROPCHANGE_PARAMS>() as u32))?;
            ok(call(DIF_PROPERTYCHANGE, list, &device))?;
            let mut after = SP_DEVINSTALL_PARAMS_W { cbSize: size_of::<SP_DEVINSTALL_PARAMS_W>() as u32, ..mem::zeroed() };
            ok(get(list, &device, &mut after))?;
            Ok(after.Flags & (DI_NEEDREBOOT | DI_NEEDRESTART) != 0)
        };
        let result = restart();
        destroy(list);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::ALL;
    use std::collections::HashSet;

    #[test]
    fn every_part_has_steps_that_exist() {
        for part in ALL {
            let all = steps(part);
            assert!(!all.is_empty() && all.iter().map(|s| s.name).collect::<HashSet<_>>().len() == all.len(), "{part:?}");
            for one in all {
                if let Act::Script(name) = one.act {
                    assert!(!Script::named(name).script.is_empty());
                }
            }
            // What deletes something is never the first thing it tries.
            assert!(all[0].ask.is_empty(), "{part:?}");
        }
        for name in ["Reset the network", "Reset the firewall", "Reset Windows Update", "Startup options"] {
            assert!(ALL.iter().flat_map(|p| steps(*p)).chain([&OPTIONS]).filter(|s| s.name == name).all(|s| !s.ask.is_empty()), "{name}");
        }
    }

    #[test]
    fn never_pulls_its_own_drive_from_under_it() {
        let device = |id: &str| Device { id: id.into(), class: "USB".into(), ..Device::default() };
        let all = [device("PCI\\VEN_8086&DEV_A12F\\3"), device("PCI\\VEN_1B21&DEV_1142\\4")];
        let needed = ["USBSTOR\\DISK\\1".to_owned(), "PCI\\VEN_8086&DEV_A12F\\3".to_owned()];
        assert_eq!(safe(Usb, &all, Some(&needed)), [&all[1]]);
        assert!(safe(Usb, &all, None).is_empty(), "if it can't tell, it leaves all of them alone");
        assert_eq!(safe(Camera, &all, None).len(), 2);
    }

    /// Only looks. Windows' own disk is always among what's needed.
    #[test]
    fn knows_what_this_pc_needs() {
        let needed = needed().unwrap();
        assert!(needed.iter().any(|id| super::super::plug::class(id) == "DiskDrive"));
    }

    /// Nothing is changed by a development build.
    #[cfg(feature = "dev")]
    #[test]
    fn changes_nothing_here() {
        for part in ALL {
            for one in steps(part).iter().filter(|s| s.act != Act::Driver) {
                let why = one.run(part, &Here(None), Path::new("nowhere"), &AtomicBool::new(false), &mut |_, _| {}).unwrap_err();
                assert!(why.why.contains("development"), "{part:?} {}", one.name);
            }
        }
    }
}
