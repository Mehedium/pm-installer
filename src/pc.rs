//! How strong this PC is: how many installs it can take at once, and how long they take on it.

use crate::win;
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Disk {
    Ssd,
    /// The slow built-in storage of cheap laptops and tablets.
    Emmc,
    Hdd,
}

impl Disk {
    pub fn label(self) -> &'static str {
        match self {
            Disk::Ssd => "SSD",
            Disk::Emmc => "eMMC",
            Disk::Hdd => "Hard disk",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pc {
    /// Maker and model.
    pub model: String,
    pub cpu: String,
    pub threads: usize,
    pub mhz: u32,
    pub memory_gb: f32,
    /// The one Windows is on.
    pub disk: Disk,
    pub windows: String,
}

impl Pc {
    pub fn here() -> Pc {
        let root = RegKey::predef(HKEY_LOCAL_MACHINE);
        let cpu = root.open_subkey("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0");
        let bios = root.open_subkey("HARDWARE\\DESCRIPTION\\System\\BIOS");
        let text = |key: &std::io::Result<RegKey>, name: &str| key.as_ref().ok().and_then(|k| k.get_value::<String, _>(name).ok()).unwrap_or_default().trim().to_owned();
        Pc {
            model: format!("{} {}", text(&bios, "SystemManufacturer"), text(&bios, "SystemProductName")).trim().to_owned(),
            cpu: text(&cpu, "ProcessorNameString"),
            threads: std::thread::available_parallelism().map_or(2, usize::from),
            mhz: cpu.as_ref().ok().and_then(|k| k.get_value("~MHz").ok()).unwrap_or(2400),
            memory_gb: win::memory().0 as f32 / (1u64 << 30) as f32,
            disk: win::disk(),
            windows: win::version(),
        }
    }

    /// How many installs it can take at once.
    pub fn limit(&self) -> usize {
        match self.memory_gb {
            gb if gb <= 5.0 || self.disk != Disk::Ssd => 1,
            gb if gb <= 9.0 => 2,
            _ => 4,
        }
    }

    /// How many times longer an install takes here than on a good PC: one with an SSD, 8 threads
    /// and enough memory. Unpacking keeps the processor busy and writing keeps the disk busy, so
    /// each counts for half.
    pub fn slowness(&self) -> f32 {
        let low_power = ["celeron", "pentium", "atom", "athlon", " a4-", " a6-", " e1-", " e2-"];
        let name = self.cpu.to_lowercase();
        let threads = match self.threads {
            0..=3 => 1.6,
            4..=7 => 1.2,
            _ => 1.0,
        };
        let kind = if low_power.iter().any(|n| name.contains(n)) { 1.25 } else { 1.0 };
        // The clock on record is the lowest one, so it only counts for a little.
        let clock = (2400.0 / self.mhz.max(400) as f32).sqrt().clamp(0.85, 1.3);
        let disk = match self.disk {
            Disk::Ssd => 1.0,
            Disk::Emmc => 1.7,
            Disk::Hdd => 2.4,
        };
        let memory = match self.memory_gb {
            gb if gb < 3.5 => 1.5,
            gb if gb < 7.0 => 1.2,
            _ => 1.0,
        };
        (threads * kind * clock + disk) / 2.0 * memory
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn pc(cpu: &str, threads: usize, mhz: u32, memory_gb: f32, disk: Disk) -> Pc {
        Pc { model: "Maker Model".into(), cpu: cpu.into(), threads, mhz, memory_gb, disk, windows: String::new() }
    }

    #[test]
    fn weaker_pcs_take_longer() {
        let strong = pc("AMD Ryzen 5 3600", 12, 3600, 16.0, Disk::Ssd);
        let office = pc("Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz", 8, 1800, 8.0, Disk::Ssd);
        let cheap = pc("Intel(R) Celeron(R) N4020 CPU @ 1.10GHz", 2, 1100, 4.0, Disk::Emmc);
        let old = pc("Intel(R) Core(TM) i3-4005U CPU @ 1.70GHz", 4, 1700, 4.0, Disk::Hdd);
        let times = [&strong, &office, &cheap, &old].map(Pc::slowness);
        assert!((0.85..=1.0).contains(&times[0]) && (1.0..1.2).contains(&times[1]), "{times:?}");
        assert!(times[2] > 1.8 && times[3] > 1.8 && times[2] < 4.0 && times[3] < 4.0, "{times:?}");
        assert_eq!([&strong, &office, &cheap, &old].map(Pc::limit), [4, 2, 1, 1]);
    }

    #[test]
    fn knows_this_pc() {
        let pc = Pc::here();
        assert!(!pc.cpu.is_empty() && pc.threads > 0 && pc.mhz > 400 && pc.memory_gb > 1.0, "{pc:?}");
        println!("{pc:?}, {:.2} times as long as a good PC", pc.slowness());
    }
}
