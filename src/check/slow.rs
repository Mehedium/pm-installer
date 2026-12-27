//! Why a PC is slow: heat, its disk, free space, memory or what starts with it.

use super::{Outcome, Verdict, count, least, strain};
use crate::{shop::Places, specs, speed, win};
use std::{io, path::Path, sync::atomic::AtomicBool};

const GB: u64 = 1 << 30;

/// Everything that's looked at.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub heat: Option<strain::Kept>,
    /// The disk Windows is on, and how many megabytes a second it reads. 0 if that can't be told.
    pub disk: Option<(specs::Disk, f32)>,
    /// Bytes of memory: all of it, and what's free.
    pub memory: (u64, u64),
    /// Bytes on the drive of Windows: all of it, and what's free.
    pub space: (u64, u64),
    /// How many apps start with Windows, apart from what it needs.
    pub startup: usize,
}

/// Looks at all of it. The load comes last and takes two minutes, since heat takes that long to show.
pub fn test(work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> io::Result<Outcome> {
    const SECONDS: usize = 120;
    const LOOKING: f32 = 0.08;
    tell("Looking at the disk", Some(0.0));
    let system = super::system_disk();
    // Without an answer about the disk the rest is still worth knowing.
    let disk = specs::disks(work, stop).unwrap_or_default().into_iter().find(|d| Some(d.number) == system).map(|disk| {
        let reads = strain::disk(disk.number, disk.bytes, true, stop, &mut |share| tell("Looking at the disk", Some(share * LOOKING)));
        (disk, reads.map_or(0.0, |r| r.speed / 1e6))
    });
    let startup = speed::look(&Places::here()).startup.iter().filter(|s| s.on).count();
    let (memory, space) = (win::memory(), win::space(Path::new(&(std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\"))));
    let all = strain::load(SECONDS, stop, &mut |second, speed| {
        let now = speed.map_or(String::new(), |s| format!(", at {s:.0}% of its speed"));
        tell(&format!("Every core is busy{now}"), Some(LOOKING + (1.0 - LOOKING) * second as f32 / SECONDS as f32));
    });
    Ok(judge(&Found { heat: strain::judge(&all), disk, memory, space, startup }))
}

/// What's wrong, with what slows it down the most first. Each has a short name for when it isn't the
/// first of them.
fn reasons(found: &Found) -> Vec<(Outcome, &'static str)> {
    let mut all = Vec::new();
    if let Some(strain::Kept::Slowed(to, after)) = found.heat {
        all.push((Outcome::bad(format!("Slows down to {to}% after {after} seconds")).so("It probably gets too hot", "Look at the fan, the dust and the paste"), "heat"));
    }
    if let Some((disk, reads)) = &found.disk {
        if disk.failing {
            all.push((Outcome::bad("The disk is failing").so("A failing disk makes everything wait", "Copy its files now, then replace it"), "a failing disk"));
        } else if *reads > 0.0 && *reads < least(disk) {
            all.push((Outcome::bad(format!("The disk reads only {reads:.0} MB/s")).so(format!("Every healthy disk of this kind reads {:.0} MB/s or more", least(disk)), "Test it on its own under Disk, and replace it if it stays this slow"), "a disk that reads too slowly"));
        }
    }
    let (total, free) = found.space;
    if total > 0 && (free < 2 * GB || free < 15 * GB && free < total / 10) {
        let said = format!("Only {} free on the disk", crate::files::size_text(free));
        let so = |one: Outcome| one.so("Windows needs room to work and to update", "Delete what nobody needs");
        all.push((so(if free < 2 * GB { Outcome::bad(said) } else { Outcome::caution(said) }), "little free space"));
    }
    if found.disk.as_ref().is_some_and(|(d, _)| d.hard && !d.failing) {
        all.push((Outcome::caution("Windows is on a hard disk").so("An SSD reads at least five times as fast", "Replacing it would help most"), "a hard disk"));
    }
    let (total, free) = found.memory;
    // Some of it often belongs to the graphics, so Windows has a little less.
    let size = (total as f64 / GB as f64).ceil();
    if total > 0 && size <= 4.0 {
        all.push((Outcome::caution(format!("Only {size} GB of memory")).so("A browser with a few pages fills that, and then Windows has to use the disk instead", "More memory would help"), "little memory"));
    } else if total > 0 && free < total / 10 {
        all.push((Outcome::caution(format!("{}% of the memory is in use", 100 - free * 100 / total)).so("Once it's full, Windows has to use the disk instead", "Close what nobody needs. Fix lists the busiest programs"), "full memory"));
    }
    if found.startup >= 6 {
        all.push((Outcome::caution(format!("{} apps start with Windows", found.startup)).so("Each of them makes the start longer and takes memory", "Turn off those nobody needs in Clean up"), "many startup apps"));
    }
    // What was first stays first among those that are equally bad.
    all.sort_by_key(|(o, _)| o.verdict);
    all
}

pub fn judge(found: &Found) -> Outcome {
    let all = reasons(found);
    let mut more = Vec::new();
    match found.heat {
        Some(strain::Kept::Speed(to)) => more.push(format!("Under load     keeps {to}% of its speed for 2 minutes")),
        Some(strain::Kept::Slowed(to, after)) => more.push(format!("Under load     drops to {to}% of its speed after {after} seconds")),
        None => {}
    }
    if let Some((disk, reads)) = &found.disk {
        let kind = if disk.hard { "hard disk" } else if disk.emmc { "built-in storage" } else { "SSD" };
        more.push(format!("Disk           {}, {kind}{}", disk.name, if *reads > 0.0 { format!(", reads {reads:.0} MB/s") } else { String::new() }));
    }
    for (name, (total, free)) in [("Free space  ", found.space), ("Free memory ", found.memory)] {
        if total > 0 {
            more.push(format!("{name}   {} of {}", crate::files::size_text(free), crate::files::size_text(total)));
        }
    }
    more.push(format!("Startup        {}", if found.startup == 0 { "nothing extra starts with Windows".into() } else { count(found.startup, "app") }));
    let mut all = all.into_iter();
    match all.next() {
        None if found.heat.is_none() => Outcome::untested("Cancelled"),
        None => Outcome::good("Nothing slows it down").so("It keeps its speed, and its disk, memory and startup are fine", "If it still feels slow, Fix lists the busiest programs"),
        Some((mut worst, _)) => {
            let others: Vec<&str> = all.map(|(_, name)| name).collect();
            if !others.is_empty() {
                worst.todo = format!("{}. Also: {}", worst.todo, others.join(", "));
            }
            debug_assert!(worst.verdict != Verdict::Untested);
            worst
        }
    }
    .with(more)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fine() -> Found {
        let disk = specs::Disk { number: 0, name: "Samsung SSD 870".into(), bytes: 500 * GB, hard: false, emmc: false, usb: false, health: "Good, 97%".into(), zone: Some(specs::Zone::Good), failing: false };
        Found { heat: Some(strain::Kept::Speed(104)), disk: Some((disk, 512.0)), memory: (16 * GB, 9 * GB), space: (465 * GB, 200 * GB), startup: 3 }
    }

    #[test]
    fn names_what_slows_a_pc_down() {
        let good = judge(&fine());
        assert_eq!((good.verdict, good.said.as_str(), good.more.len()), (Verdict::Good, "Nothing slows it down", 5));
        assert_eq!(good.more[1], "Disk           Samsung SSD 870, SSD, reads 512 MB/s");

        let hot = judge(&Found { heat: Some(strain::Kept::Slowed(41, 38)), ..fine() });
        assert!(hot.verdict == Verdict::Bad && hot.said == "Slows down to 41% after 38 seconds" && hot.todo.contains("fan"));

        // An old laptop has several, and the disk is the first of them.
        let mut old = Found { memory: (4 * GB - (GB >> 3), GB), startup: 11, ..fine() };
        let disk = old.disk.as_mut().unwrap();
        (disk.0.hard, disk.1) = (true, 92.0);
        let said = judge(&old);
        assert_eq!((said.verdict, said.said.as_str()), (Verdict::Caution, "Windows is on a hard disk"));
        assert_eq!(said.todo, "Replacing it would help most. Also: little memory, many startup apps");

        // What's worse comes first, whatever it is.
        old.space = (465 * GB, GB);
        let said = judge(&old);
        assert!(said.verdict == Verdict::Bad && said.said.starts_with("Only 1") && said.todo.contains("Also: a hard disk"), "{said:?}");
        old.disk.as_mut().unwrap().0.failing = true;
        assert_eq!(judge(&old).said, "The disk is failing");

        assert_eq!(judge(&Found { memory: (8 * GB, GB / 2), ..fine() }).said, "94% of the memory is in use");
        assert_eq!(judge(&Found { space: (60 * GB, 5 * GB), ..fine() }).verdict, Verdict::Caution);
        assert_eq!(judge(&Found { heat: None, ..fine() }).verdict, Verdict::Untested, "cancelled");
    }
}
