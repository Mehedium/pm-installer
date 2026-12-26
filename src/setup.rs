//! What a run puts right about Windows on every PC: the time zone, the clock, and the icons on the
//! desktop. How it was is noted down, so all of it apart from the clock can be taken back.

use crate::{
    shop::{Icon, Placed, Places},
    steps::Came,
    trouble::Trouble,
    when, win,
};
use std::{
    fs, io,
    net::UdpSocket,
    os::windows::process::CommandExt,
    process::Command,
    sync::mpsc::channel,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

// ───────────────────────────────────────────────────────────── the time zone and the clock

/// What Windows calls the time zone of Dhaka.
const DHAKA: &str = "Bangladesh Standard Time";
/// Windows asks the first one itself.
const SERVERS: [&str; 2] = ["time.windows.com", "time.cloudflare.com"];
/// The clocks of these servers start in 1900.
const SINCE_1900: f64 = 2_208_988_800.0;
/// Seconds a clock may be off without anyone noticing.
const FINE: f64 = 2.0;

fn zone(to: &Places) -> String {
    match &to.pretend {
        Some(pc) => fs::read_to_string(pc.join("time zone.txt")).map_or_else(|_| "Pacific Standard Time".into(), |t| t.trim().to_owned()),
        None => win::zone(),
    }
}

fn set_zone(to: &Places, zone: &str) -> Result<(), Trouble> {
    const WHAT: &str = "The time zone couldn't be set";
    if let Some(pc) = &to.pretend {
        return fs::create_dir_all(pc).and_then(|()| fs::write(pc.join("time zone.txt"), zone)).map_err(|e| Trouble::io(WHAT, &e));
    }
    const NO_WINDOW: u32 = 0x0800_0000;
    let tool = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()) + "\\System32\\tzutil.exe";
    let out = Command::new(tool).args(["/s", zone]).creation_flags(NO_WINDOW).output().map_err(|e| Trouble::io(WHAT, &e))?;
    if win::zone() == zone {
        return Ok(());
    }
    let said = [out.stdout, out.stderr].concat();
    Err(Trouble::new(WHAT, "Windows kept the one it had.", "Set it in Settings, Time & language, Date & time.").fact("Time zone", win::zone()).fact("Windows says", String::from_utf8_lossy(&said)))
}

/// How many seconds this PC's clock is behind. None if no time server answered.
fn behind(to: &Places) -> Option<f64> {
    if let Some(pc) = &to.pretend {
        return fs::read_to_string(pc.join("clock.txt")).ok()?.trim().parse().ok();
    }
    // Without internet, looking for the server alone can take long.
    let (tell, told) = channel();
    thread::spawn(move || tell.send(SERVERS.iter().find_map(|server| ask(server))));
    told.recv_timeout(Duration::from_secs(8)).ok().flatten()
}

fn set_clock(to: &Places, behind: f64) -> Result<(), Trouble> {
    let done = match &to.pretend {
        Some(pc) => fs::write(pc.join("clock.txt"), "0"),
        None => win::move_clock(behind),
    };
    done.map_err(|e| Trouble::io("The clock couldn't be set", &e).fact("Behind", format!("{behind:.0} seconds")))
}

fn since_1900() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64()) + SINCE_1900
}

/// Asks a time server the way Windows does. Unlike Windows this also takes an answer that's years
/// away, which is what a PC with an empty BIOS battery needs.
fn ask(server: &str) -> Option<f64> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    socket.connect((server, 123)).ok()?;
    let mut question = [0u8; 48];
    question[0] = 0x23;
    question[40..].copy_from_slice(&((since_1900().fract() * 2f64.powi(32)) as u64 ^ 0x5a5a_0000_0000_0000 | std::process::id() as u64).to_be_bytes());
    let asked = Instant::now();
    socket.send(&question).ok()?;
    let mut answer = [0u8; 48];
    let len = socket.recv(&mut answer).ok()?;
    let there = read(&question, &answer[..len])? + asked.elapsed().as_secs_f64() / 2.0;
    Some(there - since_1900())
}

/// The seconds since 1900 in an answer, if it's one to this question and the server knows the time.
fn read(question: &[u8; 48], answer: &[u8]) -> Option<f64> {
    let answer: &[u8; 48] = answer.get(..48)?.try_into().ok()?;
    let number = |at: usize| u32::from_be_bytes([answer[at], answer[at + 1], answer[at + 2], answer[at + 3]]);
    let (server, knows) = (answer[0] & 7 == 4, answer[0] >> 6 != 3 && (1..16).contains(&answer[1]));
    if !server || !knows || answer[24..32] != question[40..48] || number(40) == 0 {
        return None;
    }
    // Their count starts over in 2036.
    let round = if number(40) >> 31 == 0 { 2f64.powi(32) } else { 0.0 };
    Some(round + number(40) as f64 + number(44) as f64 / 2f64.powi(32))
}

/// `14 hours`, in the largest unit that fits.
fn long(seconds: f64) -> String {
    const UNITS: [(f64, &str); 5] = [(31_557_600.0, "year"), (86_400.0, "day"), (3_600.0, "hour"), (60.0, "minute"), (1.0, "second")];
    let seconds = seconds.abs();
    // What's almost a whole one counts as that.
    let (size, name) = UNITS.into_iter().find(|(size, _)| seconds / size >= 0.95).unwrap_or(UNITS[4]);
    let n = (seconds / size).round().max(1.0);
    format!("{n} {name}{}", if n == 1.0 { "" } else { "s" })
}

/// Sets the time zone, and puts the clock right if a time server can be reached.
pub fn clock(to: &Places) -> Result<Came, Trouble> {
    put_right(to, true).map(|(said, _)| Came::done(said))
}

/// The same for someone who asked for it, so without a time server it has failed. The time zone is
/// only set along with it if every PC gets that.
pub fn sync(to: &Places, dhaka: bool) -> Result<String, Trouble> {
    let (said, checked) = put_right(to, dhaka)?;
    if checked {
        return Ok(said);
    }
    Err(Trouble::new("The clock couldn't be checked", "No time server answered. This PC is probably offline.", "Connect it to the internet and try again.").fact("How it is now", said))
}

/// What there is to say about both, and whether a time server answered.
fn put_right(to: &Places, dhaka: bool) -> Result<(String, bool), Trouble> {
    let was = zone(to);
    let first = if !dhaka {
        String::new()
    } else if was == DHAKA {
        "It was Dhaka already. ".to_owned()
    } else {
        // What it was before the first time counts.
        to.note_down(|placed| if placed.zone.is_empty() { placed.zone.clone_from(&was) })?;
        set_zone(to, DHAKA)?;
        format!("Set to Dhaka, it was {was}. ")
    };
    let behind = behind(to);
    if let Some(seconds) = behind.filter(|s| s.abs() >= FINE) {
        set_clock(to, seconds)?;
    }
    let (date, time) = win::now();
    let checked = match behind {
        Some(s) if s.abs() >= FINE => format!(". It was {} {} and was set online", long(s), if s > 0.0 { "behind" } else { "ahead" }),
        Some(_) => ", which is right".into(),
        None => ". It wasn't checked, since no time server answered".into(),
    };
    Ok((format!("{first}The clock shows {}{checked}", when::both(&date, &time)), behind.is_some()))
}

// ───────────────────────────────────────────────────────────── icons on the desktop

/// This PC and Recycle Bin, and whether Windows shows them when nobody has said anything.
const ICONS: [(&str, bool); 2] = [("{20D04FE0-3AEA-1069-A2D8-08002B30309D}", false), ("{645FF040-5081-101B-9F08-00AA002F954E}", true)];
/// In here, 1 hides one and 0 shows it.
const HIDDEN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\HideDesktopIcons\\NewStartPanel";

fn redraw(to: &Places) {
    if to.pretend.is_none() {
        win::redraw_desktop();
    }
}

/// Shows both on the desktop.
pub fn icons(to: &Places) -> Result<Came, Trouble> {
    if !to.mine() {
        return Ok(Came::left("Another account is signed in, so its desktop stays as it is"));
    }
    let failed = |e: io::Error| Trouble::io("This PC and Recycle Bin couldn't be shown on the desktop", &e).fact("Registry key", HIDDEN);
    let key = to.personal(HIDDEN).map_err(failed)?;
    let noted = to.placed().icons;
    let hidden: Vec<Icon> = ICONS
        .iter()
        .map(|(id, usual)| (Icon { id: (*id).to_owned(), was: key.get_value::<u32, _>(id).ok() }, *usual))
        .filter(|(icon, usual)| icon.was.map_or(!usual, |hides| hides != 0))
        // Someone hid it again after an earlier visit.
        .filter(|(icon, _)| !noted.iter().any(|n| n.id == icon.id))
        .map(|(icon, _)| icon)
        .collect();
    if hidden.is_empty() {
        return Ok(Came::left(if noted.is_empty() { "They were there already" } else { "They were put there before" }));
    }
    to.note_down(|placed| placed.icons.extend(hidden.iter().cloned()))?;
    for icon in &hidden {
        key.set_value(&icon.id, &0u32).map_err(failed)?;
    }
    redraw(to);
    Ok(Came::done("This PC and Recycle Bin are on the desktop"))
}

/// Puts back what the note says, unless someone changed it since.
pub fn undo(placed: &Placed, to: &Places) -> Result<(), Trouble> {
    if to.mine()
        && let Ok(key) = to.personal(HIDDEN)
    {
        let ours = placed.icons.iter().filter(|icon| ICONS.iter().any(|(id, _)| *id == icon.id) && key.get_value::<u32, _>(&icon.id).is_ok_and(|v| v == 0));
        for icon in ours {
            let _ = match icon.was {
                Some(was) => key.set_value(&icon.id, &was),
                None => key.delete_value(&icon.id),
            };
        }
        if !placed.icons.is_empty() {
            redraw(to);
        }
    }
    if placed.zone.is_empty() || zone(to) != DHAKA { Ok(()) } else { set_zone(to, &placed.zone) }
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;
    use crate::queue::tests::{Clean, pretend_pc};

    #[test]
    fn puts_windows_right_and_back() {
        let root = std::env::temp_dir().join(format!("pm installer setup-{}", std::process::id()));
        let key = format!("Software\\PM Installer Test setup-{}", std::process::id());
        let _clean = Clean(root.clone(), key.clone());
        let (to, pc) = (pretend_pc(&root, &key), root.join("this pc"));
        let shown = |i: usize| to.personal(HIDDEN).unwrap().get_value::<u32, _>(ICONS[i].0).ok();

        // Offline, with the time zone Windows comes with.
        let said = clock(&to).unwrap().said;
        assert!(said.starts_with("Set to Dhaka, it was Pacific Standard Time. The clock shows ") && said.ends_with("M. It wasn't checked, since no time server answered"), "{said}");
        let why = sync(&to, true).unwrap_err();
        assert!(why.what == "The clock couldn't be checked" && why.detail.contains("It was Dhaka already. The clock shows "), "{why:?}");
        for (seconds, ending) in [("50400", "M. It was 14 hours behind and was set online"), ("0", "M, which is right"), ("-1.5", "M, which is right"), ("-86400", "M. It was 1 day ahead and was set online")] {
            fs::write(pc.join("clock.txt"), seconds).unwrap();
            let said = clock(&to).unwrap().said;
            assert!(said.starts_with("It was Dhaka already. The clock shows ") && said.ends_with(ending), "{said}");
        }

        // Someone elsewhere has a time zone of their own.
        fs::write(pc.join("clock.txt"), "50400").unwrap();
        set_zone(&to, "India Standard Time").unwrap();
        let said = sync(&to, false).unwrap();
        assert!(said.starts_with("The clock shows ") && said.ends_with("M. It was 14 hours behind and was set online") && zone(&to) == "India Standard Time", "{said}");
        assert!(sync(&to, true).unwrap().starts_with("Set to Dhaka, it was India Standard Time. The clock shows "));

        let first = icons(&to).unwrap();
        assert!(first.done && first.said == "This PC and Recycle Bin are on the desktop");
        assert_eq!((shown(0), shown(1)), (Some(0), None));
        assert!(!icons(&to).unwrap().done);
        // The owner hid it again, and it stays that way.
        to.personal(HIDDEN).unwrap().set_value(ICONS[0].0, &1u32).unwrap();
        assert!(!icons(&to).unwrap().done);
        assert_eq!(shown(0), Some(1));

        to.personal(HIDDEN).unwrap().set_value(ICONS[0].0, &0u32).unwrap();
        assert!(to.used());
        to.clear().unwrap();
        assert_eq!((zone(&to).as_str(), shown(0), to.used()), ("Pacific Standard Time", None, false));

        // A time zone that someone set since stays.
        to.personal(HIDDEN).unwrap().set_value(ICONS[1].0, &1u32).unwrap();
        clock(&to).unwrap();
        icons(&to).unwrap();
        assert_eq!((shown(0), shown(1)), (Some(0), Some(0)));
        set_zone(&to, "India Standard Time").unwrap();
        to.clear().unwrap();
        assert_eq!((zone(&to).as_str(), shown(0), shown(1)), ("India Standard Time", None, Some(1)));
    }

    #[test]
    fn reads_the_answer_of_a_time_server() {
        let mut question = [0u8; 48];
        question[40..].copy_from_slice(&7u64.to_be_bytes());
        let mut answer = [0u8; 48];
        (answer[0], answer[1]) = (0x24, 2);
        answer[24..32].copy_from_slice(&question[40..48]);
        answer[40..44].copy_from_slice(&3_900_000_000u32.to_be_bytes());
        answer[44..48].copy_from_slice(&(1u32 << 31).to_be_bytes());
        assert_eq!(read(&question, &answer), Some(3_900_000_000.5));
        let but = |at: usize, value: u8| {
            let mut other = answer;
            other[at] = value;
            read(&question, &other)
        };
        // No server, one that doesn't know the time, one that's out of reach, and an answer to someone else.
        assert_eq!([but(0, 0x23), but(0, 0xe4), but(1, 0), but(31, 8)], [None; 4]);
        assert_eq!(read(&question, &answer[..40]), None);
        // After 2036.
        assert_eq!(but(40, 0).map(|t| t > 2f64.powi(32)), Some(true));
        assert_eq!([50_400.0, -86_400.0, 90.0, 3.0, 400.0 * 86_400.0, 3_580.0].map(long), ["14 hours", "1 day", "2 minutes", "3 seconds", "1 year", "1 hour"]);
    }
}
