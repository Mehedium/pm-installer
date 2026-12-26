//! What's plugged into this PC and built into it, and which of it doesn't work. Windows only has a
//! proper name for a device once that has a driver, so the others are named by their numbers here.

use crate::{specs::Glyph, win};
use serde::{Deserialize, Serialize};
use std::ptr;
use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::*, Properties::*},
    Foundation::DEVPROPKEY,
    NetworkManagement::{
        IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH},
        Ndis::IfOperStatusUp,
    },
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    /// Its place in Windows' tree of devices.
    pub id: String,
    /// What drivers know it by, in capitals: the most exact one first.
    pub ids: Vec<String>,
    /// How many of those are its own. The rest it shares with others.
    pub own: usize,
    /// Such as `Net`. Empty without a driver.
    pub class: String,
    /// What Windows calls it.
    pub said: String,
    /// The code in Device Manager. 0 for none.
    pub problem: u32,
    /// The file its driver came with, such as `oem12.inf`.
    pub inf: String,
    pub service: String,
}

/// Why a device doesn't work.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    NoDriver,
    /// Graphics that run on the driver Windows has for every card.
    Basic,
    /// It has a driver that doesn't start.
    Driver,
    Restart,
    Off,
    /// It starts once another device does, such as a touchpad behind a controller without a driver.
    Waiting,
    Broken,
}

impl Fault {
    /// Whether another driver can help.
    pub fn needs_driver(self) -> bool {
        !matches!(self, Fault::Restart | Fault::Off | Fault::Waiting)
    }
}

/// Who made a device, by the numbers for PCI and sound first, then by those for USB.
const MAKERS: [(&str, &[&str]); 36] = [
    ("Intel", &["VEN_8086", "VID_8087", "VID_8086", "INT", "VEN_INT"]),
    ("AMD", &["VEN_1002", "VEN_1022", "AMD", "VEN_AMD"]),
    ("NVIDIA", &["VEN_10DE", "VID_0955"]),
    ("Realtek", &["VEN_10EC", "VID_0BDA"]),
    ("MediaTek", &["VEN_14C3", "VID_0E8D"]),
    ("Ralink", &["VEN_1814", "VID_148F"]),
    ("Qualcomm", &["VEN_168C", "VEN_17CB", "VEN_1969", "VID_0CF3", "VID_05C6"]),
    ("Broadcom", &["VEN_14E4", "VID_0A5C"]),
    ("Marvell", &["VEN_11AB", "VEN_1B4B", "VID_1286"]),
    ("Conexant", &["VEN_14F1", "VID_0572"]),
    ("IDT", &["VEN_111D"]),
    ("Cirrus Logic", &["VEN_1013", "CSC"]),
    ("VIA", &["VEN_1106"]),
    ("Creative", &["VEN_1102", "VID_041E"]),
    ("JMicron", &["VEN_197B"]),
    ("Ricoh", &["VEN_1180"]),
    ("O2Micro", &["VEN_1217"]),
    ("Texas Instruments", &["VEN_104C"]),
    ("ASMedia", &["VEN_1B21"]),
    ("Alcor", &["VID_058F"]),
    ("Genesys Logic", &["VEN_17A0", "VID_05E3"]),
    ("Synaptics", &["VID_06CB", "SYN", "VEN_SYN"]),
    ("Validity", &["VID_138A"]),
    ("Goodix", &["VID_27C6", "GXFP"]),
    ("ELAN", &["VID_04F3", "ELAN", "VEN_ELAN"]),
    ("EgisTec", &["VID_1C7A"]),
    ("Chicony", &["VID_04F2"]),
    ("Lite-On", &["VID_04CA"]),
    ("Foxconn", &["VID_0489"]),
    ("AzureWave", &["VID_13D3"]),
    ("Bison", &["VID_5986"]),
    ("HP", &["HPQ", "HPIC", "VEN_HPQ", "VID_03F0"]),
    ("Lenovo", &["LEN", "VPC", "IBM", "VEN_LEN", "VID_17EF"]),
    ("Dell", &["DELL", "DDV", "VID_413C"]),
    ("ASUS", &["ASUS", "ATK", "VID_0B05"]),
    ("Toshiba", &["TOS", "VID_0930"]),
];

/// Devices only a laptop's maker knows by their number. Only the ones that are certain: a wrong
/// name is worse than none.
const KNOWN: [(&[&str], &str); 8] = [
    (&["INT33A0"], "Smart Connect"),
    (&["INT3400", "INT3402", "INT3403", "INTC1040", "INTC1041", "INTC1043"], "Heat control"),
    (&["INT33D5", "INTC1051"], "Buttons for sound and brightness"),
    (&["SMO8800", "SMO8801", "SMO8810", "SMO8811", "SMO8820", "SMO8821", "HPQ0004", "HPQ6000", "HPQ6007"], "Fall sensor for the hard disk"),
    (&["HPQ6001", "ATK4001", "ATK4002"], "Wireless button"),
    (&["VPC2004", "LEN0068", "LEN0268"], "Power management"),
    (&["ATK0100"], "Hotkeys"),
    (&["PNP0C50"], "Touchpad or touch screen"),
];

/// What a device on the PCI bus is, by the start of its class.
/// These numbers are the same for every brand.
const SORTS: [(&str, &str); 18] = [
    ("0280", "Wi-Fi adapter"),
    ("02", "Ethernet adapter"),
    ("03", "Graphics"),
    ("0403", "Sound"),
    ("0401", "Sound"),
    ("04", "Multimedia device"),
    ("01", "Storage controller"),
    ("0703", "Modem"),
    ("0700", "Serial port"),
    ("0805", "Card reader"),
    ("0C03", "USB controller"),
    ("0C05", "SMBus controller"),
    ("0C80", "Serial bus controller"),
    ("0D", "Wireless device"),
    ("10", "Security device"),
    ("08", "System device"),
    ("06", "System device"),
    ("05", "System device"),
];

pub const UNKNOWN: &str = "Unknown device";

impl Device {
    /// None for one that works, and for what only exists in software.
    pub fn fault(&self) -> Option<Fault> {
        let bus = self.id.split('\\').next().unwrap_or_default().to_uppercase();
        if ["SWD", "ROOT", "HTREE"].contains(&bus.as_str()) {
            return None;
        }
        Some(match self.problem {
            0 if self.service.eq_ignore_ascii_case("BasicDisplay") => Fault::Basic,
            // The last two are on their way out: someone ejected them.
            0 | 45 | 46 | 47 => return None,
            1 | 28 => Fault::NoDriver,
            3 | 18 | 19 | 31 | 32 | 37 | 39 | 40 | 41 | 48 | 49 | 52 | 56 => Fault::Driver,
            14 | 21 | 38 | 54 => Fault::Restart,
            22 | 29 => Fault::Off,
            50 | 51 => Fault::Waiting,
            _ => Fault::Broken,
        })
    }

    fn any(&self, part: &str) -> bool {
        self.ids.iter().any(|id| id.contains(part))
    }

    /// Its numbers without the bus in front, such as `INTC1055` or `VEN_8086&DEV_A0F0`.
    fn numbers(&self) -> impl Iterator<Item = &str> {
        self.ids.iter().map(|id| id.rsplit('\\').next().unwrap_or(id).trim_start_matches('*'))
    }

    /// Empty for one that's not in the list.
    pub fn maker(&self) -> &'static str {
        let is = |mark: &&str| {
            if mark.contains('_') {
                return self.any(*mark);
            }
            // Letters in front of a number. Others may only start the same way.
            self.id.to_uppercase().starts_with("ACPI\\") && self.numbers().any(|n| n.strip_prefix(*mark).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit() || *mark == "INT" && c == 'C')))
        };
        MAKERS.iter().find(|(_, marks)| marks.iter().any(is)).map_or("", |(name, _)| name)
    }

    /// What it is, in a word or two, or its full name if Windows knows that.
    pub fn name(&self) -> String {
        let said = self.said.trim();
        // One with a driver has its name from there.
        if !self.inf.is_empty() && self.fault() != Some(Fault::Basic) && !said.is_empty() {
            return said.to_owned();
        }
        if let Some((_, name)) = KNOWN.iter().find(|(all, _)| self.numbers().any(|n| all.contains(&n))) {
            return (*name).to_owned();
        }
        let id = self.id.to_uppercase();
        let sort = self.ids.iter().find_map(|id| id.split("CC_").nth(1)).filter(|_| id.starts_with("PCI\\")).unwrap_or("none");
        if let Some((_, name)) = SORTS.iter().find(|(start, _)| sort.starts_with(start)) {
            return (*name).to_owned();
        }
        let name = match () {
            _ if sort.starts_with("0780") && self.any("VEN_8086") => "Management Engine",
            _ if sort.starts_with("FF00") && self.any("VEN_10EC") => "Card reader",
            _ if id.starts_with("SWC\\") => "Software component",
            _ if id.starts_with("HDAUDIO\\FUNC_02") => "Modem",
            _ if id.starts_with("HDAUDIO\\") => "Sound",
            _ if self.any("CLASS_E0&SUBCLASS_01") => "Bluetooth",
            _ if self.any("CLASS_0E") => "Camera",
            _ if ["VID_138A", "VID_27C6", "VID_1C7A", "VID_06CB", "VID_10A5"].iter().any(|v| self.any(v)) => "Fingerprint reader",
            // Windows calls everything like this until there's a driver.
            _ if !said.is_empty() && !["unknown", "base system", "pci device", "usb device"].iter().any(|n| said.to_lowercase().contains(n)) => said,
            _ if id.starts_with("USB\\") => "USB device",
            _ if id.starts_with("ACPI\\") => "System device",
            _ => UNKNOWN,
        };
        name.to_owned()
    }

    pub fn glyph(&self) -> Glyph {
        let sort = self.name();
        match () {
            _ if sort.contains("Wi-Fi") || sort.contains("Ethernet") || self.class.eq_ignore_ascii_case("Net") => Glyph::Network,
            _ if sort == "Graphics" || self.class.eq_ignore_ascii_case("Display") => Glyph::Graphics,
            _ => Glyph::Processor,
        }
    }

    /// What to look it up by on the internet: its most exact number without the part that counts
    /// versions.
    pub fn number(&self) -> &str {
        let id = self.ids.first().map_or(self.id.as_str(), String::as_str);
        id.split("&REV_").next().unwrap_or(id)
    }

    /// How well a driver for these devices suits it: 0 is best. None if it doesn't. `exact` leaves
    /// out numbers that many different devices share, such as the one for all Wi-Fi adapters.
    pub fn suits(&self, fits: impl Fn(&str) -> bool, exact: bool) -> Option<usize> {
        // On these, each device has a number of its own.
        const NUMBERED: [&str; 4] = ["PCI\\", "USB\\", "HDAUDIO\\", "HID"];
        let own = |i: usize, id: &str| id.contains("DEV_") || id.contains("PID_") || (i < self.own && !NUMBERED.iter().any(|bus| id.starts_with(bus)));
        self.ids.iter().enumerate().position(|(i, id)| fits(id) && (!exact || own(i, id)))
    }
}

// ───────────────────────────────────────────────────────────── asking Windows

/// A property of a device as text, or as a list with a zero after each. Empty if it has none.
unsafe fn property(node: u32, key: &DEVPROPKEY) -> Vec<String> {
    unsafe {
        // Nearly everything fits in this, so it only has to ask once.
        let (mut kind, mut data, mut size) = (0, vec![0u16; 2048], 4096);
        let mut result = CM_Get_DevNode_PropertyW(node, key, &mut kind, data.as_mut_ptr().cast(), &mut size, 0);
        if result == CR_BUFFER_SMALL {
            data.resize(size.div_ceil(2) as usize, 0);
            result = CM_Get_DevNode_PropertyW(node, key, &mut kind, data.as_mut_ptr().cast(), &mut size, 0);
        }
        if result != CR_SUCCESS {
            return Vec::new();
        }
        data.truncate(size.div_ceil(2) as usize);
        data.split(|c| *c == 0).filter(|part| !part.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// Everything that's there now, or with `gone` also what was there before. A laptop's Bluetooth is
/// gone while it's switched off, for example.
pub fn list(gone: bool) -> Vec<Device> {
    let which = if gone { 0 } else { CM_GETIDLIST_FILTER_PRESENT };
    let mut all = Vec::new();
    unsafe {
        let mut len = 0;
        if CM_Get_Device_ID_List_SizeW(&mut len, ptr::null(), which) != CR_SUCCESS || len == 0 {
            return all;
        }
        // More may be plugged in until it's asked again.
        let mut list = vec![0u16; len as usize + 4096];
        if CM_Get_Device_ID_ListW(ptr::null(), list.as_mut_ptr(), list.len() as u32, which) != CR_SUCCESS {
            return all;
        }
        for id in list.split(|c| *c == 0).filter(|id| !id.is_empty()).map(String::from_utf16_lossy) {
            let mut node = 0;
            if CM_Locate_DevNodeW(&mut node, win::wide(&id).as_ptr(), if gone { CM_LOCATE_DEVNODE_PHANTOM } else { CM_LOCATE_DEVNODE_NORMAL }) != CR_SUCCESS {
                continue;
            }
            let (mut status, mut problem) = (0, 0);
            if CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) != CR_SUCCESS && !gone {
                continue;
            }
            let text = |key: &DEVPROPKEY| property(node, key).into_iter().next().unwrap_or_default();
            let named = |all: Vec<String>| all.into_iter().map(|id| id.to_uppercase()).collect::<Vec<_>>();
            let mut ids = named(property(node, &DEVPKEY_Device_HardwareIds));
            let own = ids.len();
            ids.extend(named(property(node, &DEVPKEY_Device_CompatibleIds)));
            let inf = text(&DEVPKEY_Device_DriverInfPath);
            // Without a driver, what the device says about itself is the best there is.
            let keys: &[DEVPROPKEY] = if inf.is_empty() { &[DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_DeviceDesc] } else { &[DEVPKEY_Device_FriendlyName, DEVPKEY_Device_DeviceDesc] };
            let said = keys.iter().map(&text).find(|t| !t.trim().is_empty()).unwrap_or_default();
            all.push(Device { ids, own, class: text(&DEVPKEY_Device_Class), said, problem: if status & DN_HAS_PROBLEM != 0 { problem } else { 0 }, inf, service: text(&DEVPKEY_Device_Service), id });
        }
    }
    all
}

/// Whether this PC is connected to a network, and whether it has a Wi-Fi adapter that works.
pub fn network() -> (bool, bool) {
    const WIFI: u32 = 71;
    const NOT_REAL: [u32; 2] = [24, 131];
    let mut size = 32_768u32;
    let (mut connected, mut wifi) = (false, false);
    unsafe {
        for _ in 0..3 {
            let mut data = vec![0u64; size.div_ceil(8) as usize];
            let first: *mut IP_ADAPTER_ADDRESSES_LH = data.as_mut_ptr().cast();
            if GetAdaptersAddresses(0, GAA_FLAG_INCLUDE_GATEWAYS, ptr::null(), first, &mut size) != 0 {
                continue;
            }
            let mut at = first.cast_const();
            while let Some(one) = at.as_ref() {
                wifi |= one.IfType == WIFI;
                connected |= one.OperStatus == IfOperStatusUp && !NOT_REAL.contains(&one.IfType) && !one.FirstGatewayAddress.is_null();
                at = one.Next;
            }
            break;
        }
    }
    (connected, wifi)
}

/// Waits until Windows is done with devices that have just shown up, for a minute at most.
pub fn wait() {
    std::thread::sleep(std::time::Duration::from_secs(2));
    unsafe { CMP_WaitNoPendingInstallEvents(60_000) };
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One without a driver.
    pub fn bare(id: &str, ids: &[&str], said: &str) -> Device {
        Device { id: format!("{id}\\3&11583659&0"), ids: ids.iter().map(|s| (*s).to_owned()).collect(), own: ids.len().min(4), said: said.into(), problem: 28, ..Device::default() }
    }

    #[test]
    fn names_what_has_no_driver() {
        let wifi = bare("PCI\\VEN_8086&DEV_A0F0&SUBSYS_00748086&REV_20", &["PCI\\VEN_8086&DEV_A0F0&SUBSYS_00748086&REV_20", "PCI\\VEN_8086&DEV_A0F0&SUBSYS_00748086", "PCI\\VEN_8086&DEV_A0F0&CC_028000", "PCI\\VEN_8086&DEV_A0F0&CC_0280", "PCI\\VEN_8086&DEV_A0F0", "PCI\\CC_0280"], "Network Controller");
        assert_eq!((wifi.name().as_str(), wifi.maker(), wifi.fault(), wifi.glyph()), ("Wi-Fi adapter", "Intel", Some(Fault::NoDriver), Glyph::Network));
        let seen = |id: &str, ids: &[&str], said: &str| {
            let d = bare(id, ids, said);
            format!("{}, {}", d.name(), d.maker())
        };
        assert_eq!(seen("PCI\\VEN_10EC&DEV_8168", &["PCI\\VEN_10EC&DEV_8168&CC_0200"], "Ethernet Controller"), "Ethernet adapter, Realtek");
        assert_eq!(seen("PCI\\VEN_10EC&DEV_522A", &["PCI\\VEN_10EC&DEV_522A&CC_FF00"], "PCI Device"), "Card reader, Realtek");
        assert_eq!(seen("PCI\\VEN_1234&DEV_0001", &["PCI\\VEN_1234&DEV_0001&CC_1300"], "PCI Device"), "Unknown device, ");
        assert_eq!(seen("PCI\\VEN_8086&DEV_1903", &["PCI\\VEN_8086&DEV_1903&CC_1180"], "PCI Data Acquisition and Signal Processing Controller"), "PCI Data Acquisition and Signal Processing Controller, Intel", "Windows' own words when there are no better ones");
        assert_eq!(seen("USB\\VID_0A5C&PID_216D", &["USB\\VID_0A5C&PID_216D", "USB\\CLASS_E0&SUBCLASS_01&PROT_01"], "BCM43142A0"), "Bluetooth, Broadcom");
        assert_eq!(seen("USB\\VID_27C6&PID_538D", &["USB\\VID_27C6&PID_538D", "USB\\CLASS_FF"], "Goodix FingerPrint"), "Fingerprint reader, Goodix");
        assert_eq!(seen("USB\\VID_1111&PID_2222", &["USB\\VID_1111&PID_2222"], "802.11n NIC"), "802.11n NIC, ");
        assert_eq!(seen("HDAUDIO\\FUNC_01&VEN_10EC&DEV_0256", &["HDAUDIO\\FUNC_01&VEN_10EC&DEV_0256"], "Audio Device"), "Sound, Realtek");
        assert_eq!(seen("ACPI\\INT33A0\\0", &["ACPI\\INT33A0", "*INT33A0"], "Unknown device"), "Smart Connect, Intel");
        assert_eq!(seen("ACPI\\VEN_INTC&DEV_1055", &["ACPI\\VEN_INTC&DEV_1055", "ACPI\\INTC1055", "*INTC1055"], ""), "System device, Intel");
        assert_eq!(seen("ACPI\\LEN0268", &["ACPI\\LEN0268", "*LEN0268"], ""), "Power management, Lenovo");
        assert_eq!(seen("ACPI\\LENSE20", &["ACPI\\LENSE20"], ""), "System device, ", "only a number belongs behind the letters");
    }

    #[test]
    fn says_why_something_does_not_work() {
        let with = |problem: u32| Device { problem, said: "Intel(R) Wireless-AC 9560".into(), inf: "oem4.inf".into(), id: "PCI\\VEN_8086".into(), ..Device::default() };
        assert_eq!([0, 45, 47, 28, 39, 14].map(|p| with(p).fault()), [None, None, None, Some(Fault::NoDriver), Some(Fault::Driver), Some(Fault::Restart)]);
        assert_eq!([22, 51, 43, 10].map(|p| with(p).fault()), [Some(Fault::Off), Some(Fault::Waiting), Some(Fault::Broken), Some(Fault::Broken)]);
        assert_eq!(with(43).name(), "Intel(R) Wireless-AC 9560");
        let basic = Device { service: "BasicDisplay".into(), said: "Microsoft Basic Display Adapter".into(), inf: "display.inf".into(), ids: vec!["PCI\\VEN_8086&DEV_9A49&CC_0300".into()], ..with(0) };
        assert_eq!((basic.fault(), basic.name().as_str(), basic.maker()), (Some(Fault::Basic), "Graphics", "Intel"));
        // Something Windows makes up itself isn't part of the PC.
        assert_eq!(Device { id: "SWD\\SYNTHETICGAMEPADENUM\\0".into(), ..with(28) }.fault(), None);
    }

    #[test]
    fn a_driver_suits_by_number() {
        let d = Device { ids: ["PCI\\VEN_1&DEV_2&SUBSYS_3", "PCI\\VEN_1&DEV_2", "PCI\\CC_0300"].map(String::from).to_vec(), own: 1, ..Device::default() };
        let suits = |id: &str, exact: bool| d.suits(|i| i == id, exact);
        assert_eq!([suits("PCI\\VEN_1&DEV_2&SUBSYS_3", true), suits("PCI\\VEN_1&DEV_2", true), suits("PCI\\CC_0300", true), suits("PCI\\CC_0300", false), suits("PCI\\VEN_9", false)], [Some(0), Some(1), None, Some(2), None]);
    }

    /// Only looks.
    #[test]
    fn knows_this_pc() {
        let since = std::time::Instant::now();
        let all = list(false);
        let (connected, wifi) = network();
        println!("{} devices in {:?}, connected {connected}, Wi-Fi {wifi}", all.len(), since.elapsed());
        for d in all.iter().filter(|d| d.problem != 0) {
            println!("{} ({}): {:?}, {d:?}", d.name(), d.maker(), d.fault());
        }
        assert!(all.len() > 20 && all.iter().any(|d| d.class == "Processor" && d.fault().is_none()));
        assert!(all.iter().filter(|d| !d.inf.is_empty()).all(|d| !d.said.is_empty()));
    }
}
