//! Development only: draws every screen with sample data, without a window, and saves pictures.

#[cfg(test)]
use super::Starter;
use super::{
    App, Check, Dialog, EditApp, EditCommand, EditShop, EditWalls, LOGO, Update, View,
    links::Row,
    parts::{Chain, Job as Going},
    shop::{Behind, SiteRow},
};
use crate::{
    Painter,
    bloat::{self, Bloat, How as Gets},
    book::{self, Runs},
    files::{Record, hash_text},
    bookmarks::Bookmark,
    check::{
        self, Outcome, Part,
        fix::{self, Did},
    },
    demo,
    devices::Fault,
    drivers::{self, Here, Missing},
    guard,
    installer::{Kind, Listed},
    logs,
    pc::Disk,
    queue::{Item, Job, Queue, Run, State},
    shop::{Card, Logo, Shop},
    sites::Website,
    source::{Offer, Step},
    speed,
    stats,
    steps::{self, How, Which},
    sync,
    tasks::{self, Problem},
    trouble::{Trouble, exit_code},
    walls::Pair,
    zips,
};
use egui::{Context, Event, Pos2, RawInput, Rect, vec2};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn sample(root: &book::Folders) -> book::Book {
    let app = |name: &str, kind: Kind, args: &str, mb: u64, presets: &[&str], listed: &str| book::App {
        id: book::new_id(name, [].into_iter()),
        name: name.into(),
        file: format!("{}-setup.exe", name.split(' ').next().unwrap()),
        kind,
        args: args.into(),
        silent: !args.is_empty(),
        presets: presets.iter().map(|p| p.to_string()).collect(),
        listed_as: listed.into(),
        files: vec![Record { path: format!("{}-setup.exe", name.split(' ').next().unwrap()), size: mb << 20, sha256: String::new() }],
        ..book::App::default()
    };
    let command = |name: &str, script: &str| book::Command { id: book::new_id(name, [].into_iter()), name: name.into(), script: script.into(), sha256: hash_text(script), ..book::Command::default() };
    let _ = root;
    book::Book {
        apps: vec![
            app("Google Chrome", Kind::Unknown, "/silent /install", 112, &["Home", "Office"], ""),
            app("7-Zip", Kind::Nsis, "/S", 2, &["Home", "Office"], "7-Zip 24.08 (x64)"),
            app("VLC media player", Kind::Nsis, "/S", 44, &["Home"], ""),
            app("Adobe Acrobat Reader", Kind::Unknown, "/sAll /rs /msi EULA_ACCEPT=YES", 390, &["Office"], ""),
            app("Firefox", Kind::Unknown, "/S", 66, &[], ""),
            app("AnyDesk", Kind::Unknown, "", 5, &["Home"], ""),
            app("LibreOffice", Kind::Msi, "/qn /norestart", 350, &["Office"], ""),
            app("WinRAR", Kind::Unknown, "/S", 4, &["Home"], ""),
            app("Microsoft Visual C++ 2015-2022 Redistributable x64", Kind::Burn, "/quiet /norestart", 25, &[], ""),
            app("Zoom", Kind::Msi, "/qn /norestart", 98, &[], ""),
            app("Notepad++", Kind::Nsis, "/S", 6, &[], ""),
        ],
        commands: vec![
            command("Show file extensions", "$key = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced'\nSet-ItemProperty $key HideFileExt 0\nStop-Process -Name explorer"),
            command("Never sleep while plugged in", "powercfg /change standby-timeout-ac 0"),
            command("Set the time zone", "Set-TimeZone 'Nowhere Standard Time'"),
        ],
        settings: book::Settings::default(),
        shop: Default::default(),
        ..book::Book::default()
    }
}

fn marks() -> Vec<Bookmark> {
    let mark = |name: &str, address: &str, folder: &str| Bookmark { name: name.into(), address: address.into(), folder: folder.into() };
    vec![
        mark("Your shop", "https://example.com/", ""),
        mark("Gmail", "https://mail.google.com/", ""),
        mark("YouTube", "https://www.youtube.com/", ""),
        mark("Government services and forms for everyone", "https://www.example.org/services/forms/all?language=en&page=1", "Useful"),
        mark("Google Docs", "https://docs.google.com/", "Office"),
        mark("Google Drive", "https://drive.google.com/", "Office"),
    ]
}

fn websites() -> Vec<Website> {
    let site = |name: &str, address: &str| Website { id: book::new_id(name, [].into_iter()), name: name.into(), address: address.into() };
    vec![site("Your shop", "https://example.com/"), site("Warranty check", "https://example.com/warranty"), site("Government services and forms for everyone", "https://www.example.org/services/forms/all?language=en&page=1")]
}

/// A list far longer than any window.
fn lengthen(app: &mut App) {
    let base = app.book.apps.clone();
    app.book.apps = (1..=120)
        .map(|n| {
            let like = &base[(n - 1) % base.len()];
            let icon = app.icons.get(&like.id).cloned().flatten();
            let id = format!("app-{n}");
            app.icons.insert(id.clone(), icon);
            book::App { id, name: format!("{} {n}", like.name), ..like.clone() }
        })
        .collect();
}

fn shop() -> Shop {
    Shop {
        name: "Your shop".into(),
        phone: "01700-000000".into(),
        website: "example.com".into(),
        address: "12 Example Road".into(),
        hours: "10 to 8, closed on Fridays".into(),
        ..Shop::default()
    }
}

/// Puts files as large as an app's in its folder, and nothing else. They're empty inside.
fn stock(folders: &book::Folders, app: &book::App) {
    let dir = folders.app(&app.id);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for record in &app.files {
        std::fs::File::create(dir.join(&record.path)).and_then(|f| f.set_len(record.size)).unwrap();
    }
}

/// Compares the sample list with that of a flash drive. They were the same once, unless it's the
/// `first` time, and `change` is what happened to both since.
fn compared(app: &mut App, first: bool, change: impl FnOnce(&mut book::Book, &mut book::Book)) -> sync::Look {
    let ours = app.folders.clone();
    let theirs = book::Folders { root: ours.root.join("flash"), ..ours.clone() };
    let _ = std::fs::remove_dir_all(&ours.root);
    for folders in [&ours, &theirs] {
        app.book.save(folders).unwrap();
    }
    for ago in [30, 60, 90] {
        std::fs::write(ours.logs().join(format!("DESKTOP-{ago} 2026-08-{} 10-00-00.txt", ago / 5)), "text").unwrap();
        std::fs::write(theirs.logs().join(format!("DESKTOP-{ago} 2026-08-{} 10-00-00.txt", ago / 5)), "text").unwrap();
    }
    let look = |book: &book::Book, exe| sync::look(&ours, book, &sync::Found::at(&ours.root, theirs.root.clone()), exe, true).unwrap();
    if !first {
        for folders in [&ours, &theirs] {
            app.book.apps.iter().for_each(|a| stock(folders, a));
        }
        look(&app.book, None);
    }
    let mut there = app.book.clone();
    change(&mut app.book, &mut there);
    there.save(&theirs).unwrap();
    app.book.apps.iter().for_each(|a| stock(&ours, a));
    there.apps.iter().for_each(|a| stock(&theirs, a));
    std::fs::remove_file(ours.logs().join("DESKTOP-90 2026-08-18 10-00-00.txt")).unwrap();
    for n in 1..=4 {
        std::fs::write(theirs.logs().join(format!("LAPTOP-{n} 2026-12-0{n} 10-00-00.txt")), "text").unwrap();
    }
    stats::add(&theirs, &"a line\r\n".repeat(17)).unwrap();
    look(&app.book, std::env::current_exe().ok().filter(|_| first).as_deref())
}

/// Runs the app for a while of pretend time, then saves what it shows.
fn shoot(dir: &Path, name: &str, size: (usize, usize), scale: f32, mouse: Option<Pos2>, folders: &book::Folders, set: impl FnOnce(&mut App)) {
    // Only the pictures whose number is asked for, such as PM_INSTALLER_ONLY=01,12.
    if std::env::var("PM_INSTALLER_ONLY").is_ok_and(|only| !only.split(',').any(|n| name.starts_with(n))) {
        return;
    }
    // Every picture at another size, such as PM_INSTALLER_SIZE=640x441@1.
    let other = std::env::var("PM_INSTALLER_SIZE").ok().and_then(|size| {
        let (size, scale) = size.split_once('@')?;
        let (w, h) = size.split_once('x')?;
        Some(((w.parse().ok()?, h.parse().ok()?), scale.parse().ok()?))
    });
    let (w, h, scale) = match other {
        Some(((w, h), scale)) => (w, h, scale),
        None => ((size.0 as f32 * scale) as usize, (size.1 as f32 * scale) as usize, scale),
    };
    // The small bar isn't a small page.
    let real = if name.ends_with("-bar") { scale } else { crate::screen::scale(w as u32, h as u32, scale) };
    let ctx = Context::default();
    ctx.options_mut(|o| o.zoom_factor = real / scale);
    let mut app = App::new(&ctx, folders.clone());
    app.book = sample(folders);
    // Nothing about this PC is on any picture.
    app.checkup.here = Here(Some(std::env::temp_dir().join("pm installer shots").join("no pc")));
    app.guard = Some(guard::Status { active: vec!["Windows Defender".into()], defender: true, excluded: false, trouble: None });
    app.installed = vec!["VLC media player".into()];
    app.icon_side = (super::kit::ICON * scale).round() as usize;
    for a in &app.book.apps {
        // Icons of programs on this PC, or a letter.
        let file = crate::demo::icon_file(&a.id);
        let icon = file.and_then(|f| crate::icons::read(&f, app.icon_side, &std::env::temp_dir()));
        app.icons.insert(a.id.clone(), icon.map(|i| ctx.load_texture("icon", i, egui::TextureOptions::LINEAR)));
    }
    app.folders.work = std::env::temp_dir().join("pm installer shots");
    for id in ["google-chrome", "firefox", "zoom", "notepad"] {
        app.book.apps.iter_mut().filter(|a| a.id == id).for_each(|a| a.link = format!("https://example.com/{id}.exe"));
    }
    // The edit page looks into the folder of its app.
    let root = std::mem::replace(&mut app.folders.root, app.folders.work.join("drive"));
    set(&mut app);
    // No picture needs a real PowerShell behind it.
    app.readying = true;
    if app.edit_app.is_none() {
        app.folders.root = root;
    } else if let Some(saved) = app.edit_app.as_ref().filter(|e| !e.new && !e.folder.differs()).and_then(|e| app.book.apps.iter().find(|a| a.id == e.app.id)) {
        stock(&app.folders, saved);
    }
    let begun = Instant::now();
    while app.shelf.as_ref().is_some_and(|s| !s.apps.iter().all(|(app_, _)| app.icons.contains_key(&format!("?starter {}", app_.id())))) && begun.elapsed().as_secs() < 5 {
        std::thread::sleep(Duration::from_millis(10));
        app.receive();
    }
    let mut painter = Painter::default();
    let mut pixels = vec![0u32; w * h];
    let mut spent = Duration::ZERO;
    const FRAMES: usize = 50;
    for i in 0..FRAMES {
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32) / real)), time: Some(i as f64 * 0.03), ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
        raw.events.extend(mouse.map(Event::PointerMoved));
        let started = Instant::now();
        let mut out = ctx.run_ui(raw, |ui| app.ui(ui));
        painter.learn(&mut out);
        painter.paint(&ctx, out, &mut pixels, w, h);
        if i >= FRAMES / 2 {
            spent += started.elapsed();
        }
    }
    println!("{name}: {:.2} ms per frame", spent.as_secs_f64() * 1000.0 / (FRAMES - FRAMES / 2) as f64);
    let rgb: Vec<u8> = pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
    let mut png = png::Encoder::new(std::fs::File::create(dir.join(format!("{name}.png"))).unwrap(), w as u32, h as u32);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    png.write_header().unwrap().write_image_data(&rgb).unwrap();
    let _ = std::fs::remove_dir_all(app.folders.work.join("drive"));
}

pub fn save_all(dir: &Path, folders: book::Folders) {
    std::fs::create_dir_all(dir).unwrap();
    let f = &folders;
    let normal = (1000, 680);
    let tick = |app: &mut App, ids: &[&str]| app.ticked.extend(ids.iter().map(|s| s.to_string()));
    let home = ["a:google-chrome", "a:7-zip", "a:vlc-media-player", "a:anydesk", "a:winrar"];
    let edit = |app: &App, i: usize| EditApp::new(app.book.apps[i].clone(), false);
    let run = |app: &mut App, over: bool, restart: bool, states: Vec<(Job, State, &str)>| {
        let open = if over { states.iter().position(|(_, s, o)| *s == State::Failed || (states.len() == 1 && !o.is_empty())) } else { None };
        let copying = states.iter().any(|(_, s, _)| matches!(s, State::Copying(_) | State::Queued));
        let items = states.into_iter().map(|(job, state, output)| {
            // The third part is what a command printed, or one of these words.
            let trouble = match output {
                "1603" => Some(exit_code(Kind::Msi, 1603).path("Installer", Path::new("C:\\ProgramData\\PM Installer\\work\\adobe\\Adobe-setup.exe")).fact("Command", "\"C:\\ProgramData\\PM Installer\\work\\adobe\\Adobe-setup.exe\" /sAll /rs /msi EULA_ACCEPT=YES").fact("PC", "Windows 10 build 19045, 8 GB memory").fact("Ran for", "0:21")),
                "changed" => Some(Trouble { what: "WinRAR-setup.exe has changed since it was added".into(), ..tasks::changed(Path::new("E:\\apps\\winrar\\WinRAR-setup.exe"), &Record { path: "WinRAR-setup.exe".into(), size: 3_900_112, sha256: hash_text("a") }, &hash_text("b"), 3_900_112) }),
                "unsure" => Some(Trouble::new("Not confirmed", "The installer said it worked, but no app by this name showed up in Windows' list. Some small apps never add themselves. Others are still installing in the background.", "Look for the app in the Start menu. If it's there, all is well.").fact("Exit code", "0, which means success")),
                o if state == State::Failed => Some(Trouble::new("The command failed", o.lines().next().unwrap_or_default(), "Find the line that failed in the output, then edit the command.").fact("Exit code", 1)),
                _ => None,
            };
            let (kind, output) = (output, if matches!(output, "1603" | "changed" | "unsure") { "" } else { output });
            // One that asks questions had its window already.
            let silent = matches!(&job, Job::App(app) if app.silent);
            let facts = stats::Facts { try_window: silent && matches!(kind, "1603" | "unsure"), ..Default::default() };
            Item { state, output: output.into(), trouble, facts, ..Item::new(job) }
        }).collect();
        app.opened_row = open;
        app.queue = Some(Queue::pretend(Run { items, over, restart, drive_free: !over && !copying, started: Some(Instant::now() - Duration::from_secs(84)), took: Duration::from_secs(252), ..Run::default() }));
        app.settled = true;
        app.view = View::Run;
    };
    let ago = |s: u64| State::Running(Instant::now() - Duration::from_secs(s));
    let done = |s: u64, note: &str| State::Done { took: Duration::from_secs(s), sure: note != "unsure", restart: note == "restart" };

    shoot(dir, "01-apps", normal, 1.0, Some(Pos2::new(200.0, 250.0)), f, |a| tick(a, &home));
    shoot(dir, "02-apps-empty", normal, 1.0, None, f, |a| a.book = book::Book::default());
    shoot(dir, "03-add-app", normal, 1.0, None, f, |a| {
        let mut e = edit(a, 1);
        e.new = true;
        e.app.file.clear();
        e.source = Some(PathBuf::from("D:\\Downloads\\7z2408-x64.exe"));
        e.app.presets.clear();
        e.app.listed_as.clear();
        a.edit_app = Some(e);
        a.view = View::EditApp;
    });
    shoot(dir, "04-edit-app", normal, 1.0, None, f, |a| {
        a.edit_app = Some(edit(a, 1));
        a.view = View::EditApp;
    });
    shoot(dir, "05-commands", normal, 1.0, Some(Pos2::new(200.0, 120.0)), f, |a| {
        tick(a, &home[..2]);
        tick(a, &["c:show-file-extensions"]);
        a.view = View::Commands;
    });
    shoot(dir, "06-edit-command", normal, 1.0, None, f, |a| {
        a.edit_command = Some(EditCommand { command: a.book.commands[0].clone(), new: false, preset: String::new() });
        a.view = View::EditCommand;
    });
    // What a command prints while it runs, alone and among others, and one with its own window.
    const SIZES: &str = "9 of 119 GB free\n   41.0 GB  C:\\Users\\Owner\\Videos\n   22.5 GB  C:\\Windows\n    9.8 GB  C:\\Users\\Owner\\Downloads\n    6.1 GB  C:\\Program Files\\LibreOffice\n    4.0 GB  C:\\pagefile.sys\n    2.2 GB  C:\\ProgramData\\Microsoft";
    let printing = |a: &mut App, over: bool, names: &[&str]| {
        let states = names.iter().map(|n| {
            let one = crate::starter::commands().into_iter().find(|c| c.name == *n).unwrap().command("x".into());
            let live = *n == "What fills the disk";
            (Job::Command(one), if over { done(412, "") } else if live { ago(131) } else { State::Queued }, if live { SIZES } else { "" })
        }).collect();
        run(a, over, false, states);
    };
    let alone = |a: &mut App| printing(a, false, &["What fills the disk"]);
    let among = |a: &mut App| printing(a, false, &["What fills the disk", "Free up space"]);
    let window = |a: &mut App| {
        let c = Job::Command(a.book.commands[0].clone());
        run(a, false, false, vec![(c, ago(40), "")]);
        a.queue.as_ref().unwrap().run.lock().unwrap().items[0].facts.opened = Some(Duration::from_millis(6240));
    };
    let more = |a: &mut App| {
        a.open_more_commands();
        a.wanted.insert("Free up space".into());
    };
    let for_cmd = |a: &mut App| {
        let command = book::Command { id: "x".into(), name: "Show the network addresses".into(), script: "ipconfig /all".into(), runs: Runs::Cmd, ..book::Command::default() };
        a.book.commands.push(command.clone());
        a.edit_command = Some(EditCommand { command, new: false, preset: String::new() });
        a.view = View::EditCommand;
    };
    shoot(dir, "G0-more-commands", normal, 1.0, Some(Pos2::new(200.0, 200.0)), f, more);
    shoot(dir, "G1-smallest-more-commands", (760, 560), 1.0, None, f, more);
    shoot(dir, "G2-tiny-more-commands", (456, 900), 1.0, None, f, more);
    let stocked = |a: &mut App| {
        crate::starter::stock(&mut a.book);
        a.view = View::Commands;
    };
    shoot(dir, "G3-commands-stocked", normal, 1.0, Some(Pos2::new(500.0, 236.0)), f, stocked);
    shoot(dir, "GF-tall-commands-stocked", (1000, 1000), 1.0, None, f, stocked);
    shoot(dir, "GD-tiny-commands-stocked", (456, 900), 1.0, None, f, stocked);
    shoot(dir, "GE-smallest-commands-stocked", (760, 560), 1.0, None, f, stocked);
    shoot(dir, "G4-command-prints", normal, 1.0, None, f, alone);
    shoot(dir, "G5-smallest-command-prints", (760, 560), 1.0, None, f, alone);
    shoot(dir, "G6-command-prints-among-others", normal, 1.0, None, f, among);
    shoot(dir, "G7-tiny-command-prints", (456, 900), 1.0, None, f, among);
    shoot(dir, "G8-command-with-its-window", normal, 1.0, None, f, window);
    shoot(dir, "G9-command-printed", normal, 1.0, None, f, |a| printing(a, true, &["What fills the disk"]));
    shoot(dir, "GA-edit-cmd", normal, 1.0, None, f, for_cmd);
    shoot(dir, "GC-tiny-edit-cmd", (456, 900), 1.0, None, f, for_cmd);

    shoot(dir, "07-files", normal, 1.0, None, f, |a| {
        a.guard.as_mut().unwrap().excluded = true;
        a.view = View::Maintenance;
    });
    shoot(dir, "08-files-problems", normal, 1.0, None, f, |a| {
        a.guard = Some(guard::Status { active: vec!["Kaspersky".into()], defender: false, excluded: false, trouble: None });
        a.check = Check::Over(vec![
            Problem { name: "WinRAR".into(), file: Some(("winrar".into(), "winrar-x64-701.exe".into())), trouble: tasks::unreadable(Path::new("E:\\apps\\winrar\\winrar-x64-701.exe"), &std::io::ErrorKind::NotFound.into()) },
            Problem { name: "LibreOffice".into(), file: Some(("libreoffice".into(), "LibreOffice_24.8.msi".into())), trouble: tasks::changed(Path::new("E:\\apps\\libreoffice\\LibreOffice_24.8.msi"), &Record { path: "a".into(), size: 9, sha256: hash_text("a") }, &hash_text("b"), 5) },
            Problem { name: "Set the time zone".into(), file: None, trouble: tasks::changed_command() },
        ]);
        a.view = View::Maintenance;
    });
    shoot(dir, "09-installing", normal, 1.0, Some(Pos2::new(200.0, 238.0)), f, |a| {
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(0), done(41, ""), ""), (j(1), done(6, ""), ""), (j(2), ago(12), ""), (j(10), ago(8), ""), (j(3), State::Copying(0.43), ""), (j(6), State::Queued, ""), (Job::Command(a.book.commands[0].clone()), State::Queued, "")];
        run(a, false, false, states);
    });
    shoot(dir, "10-finished", normal, 1.0, None, f, |a| {
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(0), done(41, ""), ""), (j(1), done(6, ""), ""), (j(8), done(33, "restart"), ""), (j(3), State::Failed, "1603"), (j(7), State::Failed, "changed"), (j(5), done(9, "unsure"), "unsure")];
        run(a, true, true, states);
    });
    shoot(dir, "11-command-result", normal, 1.0, None, f, |a| {
        let c = Job::Command(a.book.commands[2].clone());
        run(a, true, false, vec![(c, State::Failed, "Set-TimeZone : The time zone ID 'Nowhere Standard Time' was not found on the local computer.\nAt C:\\ProgramData\\PM Installer\\work\\run-1\\command.ps1:1 char:1\n+ Set-TimeZone 'Nowhere Standard Time'")]);
    });
    // What comes after the installs, by how each of them went.
    let with_steps = |app: &mut App, over: bool, how: [How; 3]| {
        let j = |i: usize| Job::App(app.book.apps[i].clone());
        let states = vec![(j(0), done(41, ""), ""), (j(1), done(6, ""), ""), (j(2), done(12, ""), "")];
        run(app, over, false, states);
        let steps: Vec<steps::Step> = [Which::Bookmarks, Which::Shop, Which::Pins].into_iter().zip(how).map(|(which, how)| {
            let step = steps::Step::new(which);
            let (said, trouble) = match (which, how) {
                (_, How::Waiting | How::Working) => return steps::Step { how, ..step },
                (Which::Bookmarks, How::Failed) => ("Couldn't write Chrome's bookmarks", Some(Trouble::io("", &std::io::Error::from_raw_os_error(112)).path("Bookmarks", Path::new("E:\\bookmarks.html")).fact("Added to", "Edge and Firefox"))),
                (Which::Bookmarks, _) => ("6 added to Edge, Chrome and Firefox", None),
                (Which::Pins, How::Failed) => ("Google Chrome and VLC media player couldn't be pinned", Some(Trouble::new("", "This version of Windows didn't take the change from another program.", "Right-click the app in the Start menu and choose Pin to taskbar.").fact("Windows build", 26200).fact("Tried with", "a layout file").fact("Pinned before", "Microsoft Edge, File Explorer, Microsoft Store").fact("Pinned now", "File Explorer"))),
                (Which::Pins, _) => ("2 apps pinned", None),
                _ => ("Left on this PC", None),
            };
            steps::Step { how, said: said.into(), again: how == How::Failed, trouble, ..step }
        }).collect();
        let failed = steps.iter().position(|s| s.how == How::Failed);
        app.queue.as_ref().unwrap().run.lock().unwrap().steps = steps;
        app.opened_row = failed.filter(|_| over).map(|i| i + 3);
    };
    shoot(dir, "12-steps-going", normal, 1.0, None, f, |a| with_steps(a, false, [How::Done, How::Working, How::Waiting]));
    shoot(dir, "13-delete-dialog-toast", normal, 1.0, None, f, |a| {
        a.edit_app = Some(edit(a, 1));
        a.view = View::EditApp;
        a.dialog = Some(Dialog::DeleteApp("7-zip".into()));
        a.toasts.say(&a.ctx.clone(), "Copied");
    });
    shoot(dir, "14-toast", normal, 1.0, None, f, |a| {
        tick(a, &home);
        a.toasts.say(&a.ctx.clone(), "2 files copied back");
    });
    shoot(dir, "15-laptop-1366", (1366, 705), 1.0, None, f, |a| tick(a, &home));
    shoot(dir, "16-smallest", (760, 560), 1.0, None, f, |a| {
        a.edit_app = Some(edit(a, 1));
        a.view = View::EditApp;
    });
    shoot(dir, "18-one-install", normal, 1.0, Some(Pos2::new(200.0, 134.0)), f, |a| {
        let j = Job::App(a.book.apps[1].clone());
        run(a, false, false, vec![(j, ago(4), "")]);
    });
    shoot(dir, "19-one-command-done", normal, 1.0, None, f, |a| {
        let c = Job::Command(a.book.commands[0].clone());
        run(a, true, false, vec![(c, done(1, ""), "")]);
    });
    let many = |a: &mut App| {
        let names = ["Accounting", "Gaming", "Students", "Photo and video", "Basic repair"];
        for (app, name) in a.book.apps.iter_mut().zip(names) {
            app.presets.push(name.into());
        }
    };
    shoot(dir, "20-many-presets", normal, 1.0, None, f, |a| {
        many(a);
        tick(a, &home);
    });
    shoot(dir, "21-many-presets-edit", normal, 1.0, None, f, |a| {
        many(a);
        a.edit_app = Some(edit(a, 1));
        a.view = View::EditApp;
    });
    shoot(dir, "22-smallest-problems", (760, 560), 1.0, None, f, |a| {
        a.guard = Some(guard::Status { active: vec!["Kaspersky".into()], defender: false, excluded: false, trouble: None });
        a.check = Check::Over((0..6).map(|i| Problem { name: a.book.apps[i].name.clone(), file: Some((a.book.apps[i].id.clone(), "setup.exe".into())), trouble: tasks::unreadable(Path::new("E:\\apps\\setup.exe"), &std::io::ErrorKind::NotFound.into()) }).collect());
        a.view = View::Maintenance;
    });
    shoot(dir, "23-smallest-command", (760, 560), 1.0, None, f, |a| {
        a.edit_command = Some(EditCommand { command: a.book.commands[0].clone(), new: false, preset: String::new() });
        a.view = View::EditCommand;
    });
    shoot(dir, "24-restart-dialog", normal, 1.0, None, f, |a| {
        let j = Job::App(a.book.apps[8].clone());
        run(a, true, true, vec![(j, done(33, "restart"), "")]);
        a.dialog = Some(Dialog::Restart);
    });
    shoot(dir, "17-scaled-150", (1000, 680), 1.5, None, f, |a| {
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(0), done(41, ""), ""), (j(2), ago(12), ""), (j(3), State::Copying(0.43), ""), (j(6), State::Waiting, "")];
        run(a, false, false, states);
    });
    shoot(dir, "25-error-dialog", normal, 1.0, None, f, |a| {
        tick(a, &home);
        a.troubles.push_back(Trouble::io("Couldn't save the app list", &std::io::Error::from_raw_os_error(19)).path("File", Path::new("E:\\apps.toml")));
    });
    shoot(dir, "26-update-ready", normal, 1.0, None, f, |a| {
        tick(a, &home);
        a.update = Update::Ready("9.9.9".into());
    });
    shoot(dir, "27-maintenance-update", normal, 1.0, None, f, |a| {
        a.view = View::Maintenance;
        a.check = Check::Over(vec![]);
        a.update = Update::Ready("9.9.9".into());
    });
    shoot(dir, "28-maintenance-failed", normal, 1.0, None, f, |a| {
        a.view = View::Maintenance;
        let silent = Trouble::new("Windows Defender didn't answer", "Windows gave no reply in 20 seconds. That's common in the first minutes after Windows was set up or started.", "Wait a few minutes and try again.");
        a.guard = Some(guard::Status { trouble: Some(silent), ..Default::default() });
        a.update = Update::Failed(Trouble::new("Couldn't reach GitHub", "This PC isn't online, or its network blocks github.com.", "Connect it to the internet and try again. Everything else works without it."));
    });
    shoot(dir, "29-cancel-all", normal, 1.0, None, f, |a| {
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(2), ago(12), ""), (j(3), State::Queued, "")];
        run(a, false, false, states);
        a.dialog = Some(Dialog::CancelAll);
    });
    shoot(dir, "30-new-app-empty", normal, 1.0, None, f, |a| {
        let mut e = edit(a, 5);
        e.new = true;
        e.app.file.clear();
        e.app.name.clear();
        e.app.presets.clear();
        a.edit_app = Some(e);
        a.view = View::EditApp;
    });
    shoot(dir, "31-storing", normal, 1.0, None, f, |a| {
        let mut e = edit(a, 1);
        e.step = Some(Step::Storing(0.43));
        a.edit_app = Some(e);
        a.view = View::EditApp;
    });
    shoot(dir, "32-smallest-apps", (760, 560), 1.0, None, f, |a| {
        tick(a, &home);
        a.update = Update::Ready("9.9.9".into());
    });
    shoot(dir, "33-smallest-finished", (760, 560), 1.0, None, f, |a| {
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(0), done(41, ""), ""), (j(3), State::Failed, "1603"), (j(5), done(9, "unsure"), "unsure")];
        run(a, true, true, states);
    });
    shoot(dir, "34-wide-1920", (1920, 1040), 1.0, None, f, |a| tick(a, &home));
    shoot(dir, "35-wide-run", (1920, 1040), 1.0, None, f, |a| {
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(0), done(41, ""), ""), (j(2), ago(12), ""), (j(3), State::Copying(0.43), ""), (j(6), State::Waiting, "")];
        run(a, false, false, states);
    });
    shoot(dir, "36-many-apps", normal, 1.0, None, f, |a| {
        lengthen(a);
        a.ticked.extend(a.book.apps.iter().map(|app| format!("a:{}", app.id)));
    });
    let long_run = |a: &mut App, over: bool| {
        lengthen(a);
        let states = a.book.apps.iter().enumerate().map(|(i, app)| {
            let (state, said) = match i {
                _ if over && i == 70 => (State::Failed, "1603"),
                _ if over || i < 57 => (done(9 + i as u64 % 40, ""), ""),
                57 | 58 => (ago(12), ""),
                59 => (State::Copying(0.43), ""),
                _ => (State::Queued, ""),
            };
            (Job::App(app.clone()), state, said)
        });
        let states = states.collect();
        run(a, over, false, states);
    };
    shoot(dir, "37-long-run", normal, 1.0, None, f, |a| long_run(a, false));
    shoot(dir, "38-long-run-over", normal, 1.0, None, f, |a| long_run(a, true));
    shoot(dir, "39-maintenance-shop", normal, 1.0, None, f, |a| {
        a.book.shop = shop();
        a.records = 214;
        a.book.bookmarks = marks();
        let one = |day: i64| logs::Entry::new(PathBuf::new(), "PC", &logs::date(day), "14-05-00").unwrap();
        a.logs = (0..38).map(|i| one(20_810 - i)).collect();
        a.view = View::Maintenance;
    });
    let edit_shop = |a: &mut App, shop: Shop, logo: bool| {
        let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("branding\\ico\\pm-installer-app.ico");
        let icon = if logo { crate::icons::read(&picture, a.icon_side, &std::env::temp_dir()) } else { None };
        a.icons.insert(LOGO.into(), icon.map(|i| a.ctx.load_texture("logo", i, egui::TextureOptions::LINEAR)));
        a.book.shop = shop.clone();
        a.edit_shop = Some(EditShop { shop, ..EditShop::default() });
        a.edit_walls = Some(EditWalls::default());
        a.view = View::EditShop;
    };
    if std::env::var("PM_INSTALLER_ONLY").is_ok_and(|only| only.split(',').any(|n| n == "card")) {
        let logo = |file: &str| std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("branding").join(file)).unwrap();
        let logo = Logo { ico: logo("ico\\pm-installer-app.ico"), png: logo("png\\pm-installer-app-1024.png") };
        std::fs::write(dir.join("logo.png"), &logo.png).unwrap();
        std::fs::write(dir.join("contact.html"), Card::new(&Shop { email: "hello@example.com".into(), ..shop() }, f).with(Some(logo)).html()).unwrap();
    }
    shoot(dir, "40-shop", normal, 1.0, None, f, |a| edit_shop(a, shop(), true));
    shoot(dir, "41-shop-empty", normal, 1.0, None, f, |a| edit_shop(a, Shop::default(), false));
    shoot(dir, "42-smallest-shop", (760, 560), 1.0, None, f, |a| {
        edit_shop(a, shop(), true);
        a.edit_shop.as_mut().unwrap().here = true;
    });
    shoot(dir, "43-smallest-maintenance", (760, 560), 1.0, None, f, |a| {
        a.book.shop = shop();
        a.records = 214;
        a.view = View::Maintenance;
    });
    let specs = |a: &mut App| {
        a.specs = crate::specs::sample();
        a.view = View::Specs;
    };
    let all_specs = |a: &mut App| {
        specs(a);
        a.all_specs = true;
    };
    shoot(dir, "44-specs", normal, 1.0, None, f, specs);
    shoot(dir, "44b-specs-detailed", normal, 1.0, None, f, all_specs);
    shoot(dir, "44c-tall-specs-detailed", (1000, 1500), 1.0, None, f, all_specs);
    shoot(dir, "44d-smallest-specs-detailed", (760, 560), 1.0, None, f, all_specs);
    shoot(dir, "44e-wide-specs-detailed", (1920, 1040), 1.0, None, f, all_specs);
    shoot(dir, "45-wide-specs", (1920, 1040), 1.0, None, f, specs);
    shoot(dir, "46-smallest-specs", (760, 560), 1.0, None, f, specs);
    shoot(dir, "47-specs-reading", normal, 1.0, None, f, |a| {
        a.reading_specs = true;
        a.view = View::Specs;
    });
    shoot(dir, "48-smallest-commands", (760, 560), 1.0, Some(Pos2::new(200.0, 166.0)), f, |a| {
        a.ticked.extend(a.book.commands.iter().map(|c| format!("c:{}", c.id)));
        a.view = View::Commands;
    });
    shoot(dir, "49-commands-empty", normal, 1.0, None, f, |a| {
        a.book = book::Book::default();
        a.view = View::Commands;
    });
    shoot(dir, "50-tall-specs", (1000, 1400), 1.0, None, f, specs);

    // A zip that was just picked, or is on the drive already.
    let zip = |a: &mut App, inside: &str, portable: bool, new: bool| {
        let list = ["Driver pack\\setup.exe", "Driver pack\\extras\\control panel installer.msi", "Driver pack\\x86\\setup.exe", "start.cmd"];
        let programs = list.iter().zip([48_300_000, 9_700_000, 31_000_000, 312]).map(|(path, size)| zips::Entry { path: path.to_string(), size }).collect();
        let files = vec![Record { path: "Driver pack 7.2.zip".into(), size: 90 << 20, sha256: String::new() }];
        let app = book::App { id: "7-zip".into(), name: "Driver pack".into(), file: "Driver pack 7.2.zip".into(), inside: inside.into(), portable, kind: Kind::Nsis, args: "/S".into(), silent: true, files, ..book::App::default() };
        let mut e = EditApp { programs, ..EditApp::new(app, new) };
        if new {
            e.source = Some(PathBuf::from("D:\\Downloads\\Driver pack 7.2.zip"));
            e.app.file.clear();
        } else {
            a.book.apps[1] = e.app.clone();
        }
        a.edit_app = Some(e);
        a.view = View::EditApp;
    };
    shoot(dir, "51-add-zip", normal, 1.0, None, f, |a| zip(a, "Driver pack\\setup.exe", false, true));
    shoot(dir, "52-edit-portable", normal, 1.0, None, f, |a| zip(a, "Driver pack\\setup.exe", true, false));
    shoot(dir, "53-zip-files", normal, 1.0, Some(Pos2::new(200.0, 120.0)), f, |a| {
        zip(a, "Driver pack\\setup.exe", false, true);
        a.view = View::Inside;
    });
    shoot(dir, "54-zip-reading", normal, 1.0, None, f, |a| {
        zip(a, "", false, true);
        let e = a.edit_app.as_mut().unwrap();
        (e.reading, e.app.name, e.app.kind) = (true, String::new(), Kind::Unknown);
    });
    shoot(dir, "55-edit-zip-window", (760, 560), 1.0, None, f, |a| {
        zip(a, "Driver pack\\extras\\control panel installer.msi", false, false);
        let e = a.edit_app.as_mut().unwrap();
        (e.app.silent, e.app.kind) = (false, Kind::Msi);
    });
    let some_logs = |a: &mut App| {
        let today = logs::day(&crate::win::now().0).unwrap();
        let names = ["DESKTOP-4F7KQ2", "RAHIM-LAPTOP", "OFFICE-PC-3", "A-VERY-LONG-PC-NAME-THAT-GOES-ON"];
        a.logs = (0..34i64).map(|i| {
            let day = today - i * i / 3;
            let count = logs::Count { ok: (i % 9) as usize, failed: (i % 5 == 1) as usize * 2, unsure: (i % 7 == 3) as usize };
            let entry = logs::Entry::new(PathBuf::from(format!("E:\\logs\\{i}.txt")), names[i as usize % 4], &logs::date(day), &format!("{:02}-{:02}-00", 9 + i % 9, 59 - i));
            logs::Entry { count: Some(count), ..entry.unwrap() }
        }).collect();
        a.logs[4].pc = logs::CRASH.into();
        a.logs[4].count = Some(logs::Count::default());
        a.view = View::Logs;
    };
    shoot(dir, "56-logs", normal, 1.0, Some(Pos2::new(200.0, 120.0)), f, some_logs);
    shoot(dir, "57-logs-empty", normal, 1.0, None, f, |a| a.view = View::Logs);
    shoot(dir, "58-logs-delete", normal, 1.0, None, f, |a| {
        some_logs(a);
        a.dialog = Some(Dialog::DeleteLogs(vec![PathBuf::new(); 24], "23-11-2026".into()));
    });
    let log = "DESKTOP-4F7KQ2, 23-12-2026 2:59 PM\n\nGoogle Chrome: ok, 0:41\n7-Zip: ok, 0:06\nAdobe Acrobat Reader: FAILED\n    The installer failed\n    Why: It ran into a serious error, which Windows calls 1603. Usually an older version is in the way or the PC needs a restart first.\n    Fix: Restart the PC and try again.\n    Exit code: 1603\nShop details: left on this PC\n";
    shoot(dir, "59-log", normal, 1.0, None, f, |a| {
        some_logs(a);
        a.log = Some((a.logs[0].clone(), Some(log.into())));
        a.view = View::Log;
    });
    shoot(dir, "60-smallest-logs", (760, 560), 1.0, None, f, some_logs);
    let mixed = |a: &mut App| {
        a.book.apps[1] = book::App { inside: "7z.exe".into(), ..a.book.apps[1].clone() };
        a.book.apps[2] = book::App { inside: "vlc\\vlc.exe".into(), portable: true, ..a.book.apps[2].clone() };
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(0), done(41, ""), ""), (j(2), done(3, ""), ""), (j(1), State::Copying(0.43), ""), (j(6), State::Queued, "")];
        run(a, false, false, states);
    };
    shoot(dir, "61-zip-run", normal, 1.0, None, f, mixed);
    // A screen of 640 x 480, a small laptop at 150%, a phone-shaped window, 4K at 100% and 300%.
    shoot(dir, "62-tiny-apps", (640, 441), 1.0, None, f, |a| tick(a, &home));
    shoot(dir, "63-laptop-150-zip", (904, 446), 1.5, None, f, |a| zip(a, "Driver pack\\setup.exe", false, true));
    shoot(dir, "64-narrow-run", (456, 900), 1.0, None, f, mixed);
    shoot(dir, "65-4k-apps", (3840, 2080), 1.0, None, f, |a| tick(a, &home));
    shoot(dir, "66-4k-300", (1264, 640), 3.0, None, f, |a| tick(a, &home));
    shoot(dir, "67-wide-logs", (1920, 1040), 1.0, None, f, some_logs);

    // Download links.
    let linked = |a: &mut App| {
        let links = [("google-chrome", "https://dl.google.com/chrome/install/googlechromestandaloneenterprise64.msi", "143.0.7499.110"), ("7-zip", "https://github.com/ip7z/7zip", "24.08"), ("firefox", "https://download.mozilla.org/?product=firefox-msi-latest-ssl&os=win64&lang=en-US", ""), ("anydesk", "https://download.anydesk.com/AnyDesk.exe", "9.0.4"), ("zoom", "https://zoom.us/client/latest/ZoomInstallerFull.msi?archType=x64", "6.2.11"), ("notepad", "https://github.com/notepad-plus-plus/notepad-plus-plus", "8.7")];
        for (id, link, version) in links {
            let app = a.book.apps.iter_mut().find(|app| app.id == id).unwrap();
            (app.link, app.version) = (link.into(), version.into());
        }
    };
    let link_page = |a: &mut App, step: Option<Step>| {
        linked(a);
        let mut e = edit(a, 1);
        e.step = step;
        a.edit_app = Some(e);
        a.view = View::EditApp;
    };
    let new_link = |a: &mut App| {
        let app = book::App { link: "github.com/ip7z/7zip".into(), ..book::App::default() };
        a.edit_app = Some(EditApp::new(app, true));
        a.view = View::EditApp;
    };
    shoot(dir, "68-link-edit", normal, 1.0, None, f, |a| link_page(a, None));
    shoot(dir, "69-link-new", normal, 1.0, None, f, new_link);
    shoot(dir, "70-link-looking", normal, 1.0, None, f, |a| link_page(a, Some(Step::Looking)));
    shoot(dir, "71-link-loading", normal, 1.0, None, f, |a| link_page(a, Some(Step::Loading(77 << 20, 180 << 20))));
    let several = |a: &mut App| {
        new_link(a);
        let files = [("7z2606-x64.msi", 2_003_456), ("7z2606.msi", 1_569_792), ("7z2606-x64.exe", 1_659_704), ("7zr.exe", 600_064), ("7z2606.exe", 1_359_350), ("a-file-with-a-very-long-name-that-goes-on-and-on-2606.zip", 0)];
        a.edit_app.as_mut().unwrap().offers = files.map(|(name, size)| Offer { name: name.into(), url: name.into(), size, ..Offer::default() }).into();
        a.view = View::Download;
    };
    shoot(dir, "72-link-files", normal, 1.0, Some(Pos2::new(200.0, 120.0)), f, several);
    let updates = |a: &mut App, over: bool| {
        linked(a);
        a.open_updates();
        let u = a.updates.as_mut().unwrap();
        let failed = Trouble::new("Couldn't reach zoom.us", "This PC isn't online, its network blocks that site, or there's no such site.", "Connect it to the internet and try again. Everything else works without it.");
        let row = |i: usize| match i {
            0 => Row::New,
            1 => Row::Same,
            2 if over => Row::New,
            2 => Row::Going(Step::Loading(77 << 20, 180 << 20)),
            _ if !over => Row::Waiting,
            3 | 5 => Row::Same,
            _ => Row::Failed(failed.clone()),
        };
        u.rows.iter_mut().enumerate().for_each(|(i, r)| r.1 = row(i));
        u.round = (if over { 6 } else { 2 }, 6);
        if over {
            u.rows.rotate_right(2);
        }
    };
    shoot(dir, "73-updates", normal, 1.0, None, f, |a| {
        linked(a);
        a.open_updates();
    });
    shoot(dir, "74-updates-running", normal, 1.0, None, f, |a| updates(a, false));
    shoot(dir, "75-updates-over", normal, 1.0, None, f, |a| updates(a, true));
    shoot(dir, "76-smallest-updates", (760, 560), 1.0, None, f, |a| updates(a, false));
    shoot(dir, "77-smallest-link", (760, 560), 1.0, None, f, |a| link_page(a, Some(Step::Loading(77 << 20, 180 << 20))));
    shoot(dir, "78-maintenance-links", normal, 1.0, None, f, |a| {
        linked(a);
        a.view = View::Maintenance;
    });
    shoot(dir, "79-link-page-error", normal, 1.0, None, f, |a| {
        link_page(a, None);
        a.troubles.push_back(Trouble::new("That link opens a web page", "It leads to a page to read, not to the installer itself.", "On that page, right-click the download button, copy its link and use that. If the site only starts downloads in a browser, download it there and pick the file.").fact("Address", "https://www.7-zip.org/download.html").fact("Type", "text/html"));
    });
    shoot(dir, "80-close-while-loading", normal, 1.0, None, f, |a| {
        updates(a, false);
        a.dialog = Some(Dialog::CloseWhileBusy);
    });
    shoot(dir, "81-tiny-link", (456, 900), 1.0, None, f, |a| link_page(a, None));

    // Ready-made apps.
    let shelf = |a: &mut App, how: u8| {
        a.open_starters();
        let s = a.shelf.as_mut().unwrap();
        s.ticked = ["anydesk", "everything", "qbittorrent", "steam"].map(str::to_owned).into();
        let failed = Trouble::new("Couldn't reach voidtools.com", "This PC isn't online, its network blocks that site, or there's no such site.", "Connect it to the internet and try again. Everything else works without it.");
        for (app, row) in &mut s.apps {
            *row = match (how, app.id().as_str()) {
                (1, "qbittorrent") => Row::Going(Step::Loading(17 << 20, 41 << 20)),
                (1, "steam") => Row::Waiting,
                (1 | 2, "everything") => Row::Failed(failed.clone()),
                _ => continue,
            };
        }
        s.round = (2, 4);
        if how == 2 {
            s.ticked = ["everything".to_owned()].into();
        }
        if how > 0 {
            a.book.apps[5].name = "AnyDesk".into();
        } else {
            a.book.apps.retain(|app| app.id != "anydesk");
        }
    };
    shoot(dir, "82-starters", normal, 1.0, Some(Pos2::new(200.0, 180.0)), f, |a| shelf(a, 0));
    shoot(dir, "83-starters-going", normal, 1.0, None, f, |a| shelf(a, 1));
    shoot(dir, "84-starters-failed", normal, 1.0, None, f, |a| shelf(a, 2));
    shoot(dir, "85-tiny-starters", (456, 900), 1.0, None, f, |a| shelf(a, 0));
    shoot(dir, "86-tiny-starters-going", (456, 900), 1.0, None, f, |a| shelf(a, 1));

    // Bookmarks.
    let pages = |a: &mut App, full: bool| {
        a.book.bookmarks = if full { marks() } else { vec![] };
        a.open_bookmarks();
    };
    shoot(dir, "87-bookmarks", normal, 1.0, None, f, |a| pages(a, true));
    shoot(dir, "88-bookmarks-empty", normal, 1.0, None, f, |a| pages(a, false));
    shoot(dir, "89-tiny-bookmarks", (456, 900), 1.0, None, f, |a| pages(a, true));

    // Steps after a run.
    shoot(dir, "90-steps-done", normal, 1.0, None, f, |a| with_steps(a, true, [How::Done; 3]));
    shoot(dir, "91-steps-pins-failed", normal, 1.0, None, f, |a| with_steps(a, true, [How::Done, How::Done, How::Failed]));
    shoot(dir, "92-steps-bookmarks-failed", normal, 1.0, None, f, |a| with_steps(a, true, [How::Failed, How::Done, How::Done]));
    shoot(dir, "93-steps-again", normal, 1.0, None, f, |a| {
        with_steps(a, true, [How::Working, How::Done, How::Done]);
        let mut run = a.queue.as_ref().unwrap().run.lock().unwrap();
        (run.again, run.steps[0].retried) = (true, true);
    });
    shoot(dir, "94-tiny-steps", (456, 900), 1.0, None, f, |a| with_steps(a, true, [How::Failed, How::Done, How::Failed]));

    let whole_page = |a: &mut App| {
        a.book.shop = shop();
        a.records = 214;
        a.book.bookmarks = marks();
        a.book.websites = websites();
        a.book.wallpapers = vec![Default::default(); 3];
        a.guard.as_mut().unwrap().excluded = true;
        a.view = View::Maintenance;
    };
    shoot(dir, "95-tall-maintenance", (1000, 1400), 1.0, None, f, whole_page);
    shoot(dir, "96-tiny-maintenance", (456, 1400), 1.0, None, f, whole_page);
    shoot(dir, "97-tiny-apps", (456, 900), 1.0, None, f, |a| tick(a, &home));
    shoot(dir, "98-tiny-edit", (456, 900), 1.0, None, f, |a| {
        a.edit_app = Some(edit(a, 1));
        a.view = View::EditApp;
    });
    shoot(dir, "99-edit-portable-pin", normal, 1.0, None, f, |a| {
        a.book.apps[1].portable = true;
        a.book.apps[1].pin = true;
        a.edit_app = Some(edit(a, 1));
        a.view = View::EditApp;
    });
    // AnyDesk opens its own window, so its license number can be typed there.
    let license = |a: &mut App| a.book.apps[5].license = "DEMO-1234-5678-ABCD".into();
    let license_page = |a: &mut App| {
        license(a);
        a.edit_app = Some(edit(a, 5));
        a.view = View::EditApp;
    };
    let license_run = |a: &mut App| {
        license(a);
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(1), done(6, ""), ""), (j(5), ago(12), ""), (j(6), State::Queued, "")];
        run(a, false, false, states);
    };
    // The same one, copied in blocks.
    let in_blocks = |a: &mut App| {
        a.book.apps[5].license = "3627-73387-38383".into();
        a.book.apps[5].license_blocks = true;
    };
    let copied = |a: &mut App, n: usize| {
        let app = a.book.apps[5].clone();
        (0..n).for_each(|_| a.copy_license(&app, None));
        a.bar = None;
    };
    let blocks_page = |a: &mut App| {
        in_blocks(a);
        a.edit_app = Some(edit(a, 5));
        a.view = View::EditApp;
    };
    let blocks_run = |a: &mut App| {
        in_blocks(a);
        copied(a, 1);
        let j = |i: usize| Job::App(a.book.apps[i].clone());
        let states = vec![(j(1), done(6, ""), ""), (j(5), ago(12), ""), (j(6), State::Queued, "")];
        run(a, false, false, states);
    };
    let bar = |a: &mut App| {
        blocks_run(a);
        let app = a.book.apps[5].clone();
        a.copy_license(&app, None);
    };
    shoot(dir, "H0-blocks-edit", normal, 1.0, None, f, blocks_page);
    shoot(dir, "H1-blocks-run", normal, 1.0, None, f, blocks_run);
    shoot(dir, "H2-tiny-blocks-edit", (456, 900), 1.0, None, f, blocks_page);
    shoot(dir, "H3-tiny-blocks-run", (456, 900), 1.0, None, f, blocks_run);
    shoot(dir, "H4-smallest-blocks-edit", (760, 560), 1.0, None, f, blocks_page);
    shoot(dir, "H5-bar", (500, 56), 1.0, None, f, bar);
    let long = |a: &mut App| {
        in_blocks(a);
        a.book.apps[5].license = "ABCDE-12345-FGHIJ-67890-KLMNO-24680-PQRST".into();
        let app = a.book.apps[5].clone();
        (0..3).for_each(|_| a.copy_license(&app, None));
    };
    shoot(dir, "H6-long-bar", (640, 96), 1.0, None, f, long);
    shoot(dir, "H7-large-bar", (500, 56), 1.5, None, f, bar);
    shoot(dir, "H8-tiny-long-blocks-run", (456, 900), 1.0, None, f, |a| {
        long(a);
        a.bar = None;
        let app = Job::App(a.book.apps[5].clone());
        run(a, false, false, vec![(app, ago(12), "")]);
    });

    shoot(dir, "A0-license-edit", normal, 1.0, None, f, license_page);
    shoot(dir, "A1-license-run", normal, 1.0, None, f, license_run);
    shoot(dir, "A2-tiny-license-edit", (456, 900), 1.0, None, f, license_page);
    shoot(dir, "A3-tiny-license-run", (456, 900), 1.0, None, f, license_run);

    // The line for what goes on without its page.
    let installing = |a: &mut App, view: View| {
        let jobs = [0, 1, 2, 5, 9].map(|i| Job::App(a.book.apps[i].clone()));
        let states = [done(41, ""), done(6, ""), ago(12), State::Copying(0.4), State::Queued];
        run(a, false, false, jobs.into_iter().zip(states).map(|(job, state)| (job, state, "")).collect());
        a.view = view;
    };
    shoot(dir, "B0-apps-during-run", normal, 1.0, None, f, |a| installing(a, View::Apps));
    shoot(dir, "B1-maintenance-during-updates", normal, 1.0, None, f, |a| {
        updates(a, false);
        a.view = View::Maintenance;
    });
    shoot(dir, "B2-edit-during-starters", normal, 1.0, None, f, |a| {
        shelf(a, 1);
        a.edit_app = Some(edit(a, 1));
        a.view = View::EditApp;
    });
    shoot(dir, "B3-apps-unsaved", normal, 1.0, None, f, |a| {
        new_link(a);
        a.view = View::Apps;
    });
    shoot(dir, "B4-apps-have-to-wait", normal, 1.0, None, f, |a| {
        link_page(a, Some(Step::Loading(77 << 20, 180 << 20)));
        a.view = View::Apps;
        tick(a, &home);
        a.install(a.chosen());
    });
    shoot(dir, "B5-commands-after-run", normal, 1.0, None, f, |a| {
        installing(a, View::Commands);
        a.queue.as_ref().unwrap().run.lock().unwrap().over = true;
    });
    shoot(dir, "B6-tiny-apps-during-run", (456, 900), 1.0, None, f, |a| installing(a, View::Apps));
    shoot(dir, "B7-smallest-bookmarks-during-updates", (760, 560), 1.0, None, f, |a| {
        updates(a, false);
        pages(a, true);
    });
    shoot(dir, "B8-apps-after-check", normal, 1.0, None, f, |a| {
        a.check = Check::Over((0..3).map(|i| Problem { name: a.book.apps[i].name.clone(), file: None, trouble: tasks::changed_command() }).collect());
        a.unseen = true;
    });
    shoot(dir, "B9-run-with-shop-unsaved", normal, 1.0, None, f, |a| {
        installing(a, View::Run);
        a.edit_shop = Some(EditShop { shop: shop(), ..EditShop::default() });
        a.edit_walls = Some(EditWalls::default());
    });

    // The shop's own pages, with websites and wallpapers.
    let sites = |a: &mut App, scroll: bool| {
        edit_shop(a, shop(), true);
        a.book.websites = websites();
        let mut known = Vec::new();
        for (site, picture) in a.book.websites.iter().zip(["round", "done", ""]) {
            let icon = crate::icons::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("branding\\ico\\pm-installer-{picture}.ico")), a.icon_side, &std::env::temp_dir());
            known.push((site.address.clone(), icon));
        }
        let edit = a.edit_shop.as_mut().unwrap();
        edit.sites = a.book.websites.iter().map(|site| SiteRow::known(site)).collect();
        edit.password = "1234".into();
        // Puts the end of the page on the picture.
        edit.fresh = scroll.then_some(2);
        for (address, icon) in known {
            let icon = icon.map(|i| a.ctx.load_texture("site", i, egui::TextureOptions::LINEAR));
            a.icons.insert(format!("?site {address}"), icon);
        }
    };
    shoot(dir, "F0-shop-websites", normal, 1.0, None, f, |a| sites(a, false));
    shoot(dir, "F1-shop-websites-end", normal, 1.0, None, f, |a| sites(a, true));
    shoot(dir, "F2-tall-shop", (1000, 900), 1.0, None, f, |a| sites(a, false));
    shoot(dir, "F3-tiny-shop", (456, 1000), 1.0, None, f, |a| sites(a, false));
    let walls = |a: &mut App, pairs: usize| {
        let place = a.folders.work.join("scenery");
        let colours = [([96, 150, 214], [52, 96, 92]), ([28, 40, 84], [20, 34, 48]), ([214, 112, 84], [92, 44, 52]), ([170, 206, 190], [58, 116, 70])];
        let files: Vec<PathBuf> = (0..4).map(|i| place.join(format!("{i}.png"))).collect();
        let mut edit = EditWalls::default();
        for (file, (sky, ground)) in files.iter().zip(colours) {
            if !file.exists() {
                crate::demo::scenery(file, sky, ground).unwrap();
            }
            let picture = crate::pictures::read(file, [208, 117], crate::pictures::Fit::Cover).unwrap();
            edit.thumbs.insert(file.clone(), Some(a.ctx.load_texture("wallpaper", picture, egui::TextureOptions::LINEAR)));
        }
        edit.thumbs.insert("gone".into(), None);
        let pair = |a: Option<&PathBuf>, b: Option<&PathBuf>| Pair { pictures: [a.cloned(), b.cloned()], ..Pair::default() };
        let gone = PathBuf::from("gone");
        edit.pairs = vec![pair(files.first(), files.get(1)), pair(files.get(2), files.get(1)), pair(files.get(3), Some(&gone)), pair(files.get(3), None), pair(None, None)];
        edit.pairs.truncate(pairs);
        edit_shop(a, shop(), true);
        edit.read = true;
        a.edit_walls = Some(edit);
        a.edit_shop.as_mut().unwrap().pictures = true;
    };
    shoot(dir, "F4-wallpapers", normal, 1.0, Some(Pos2::new(110.0, 140.0)), f, |a| walls(a, 5));
    shoot(dir, "F5-wallpapers-empty", normal, 1.0, None, f, |a| walls(a, 0));
    shoot(dir, "F6-tiny-wallpapers", (456, 900), 1.0, None, f, |a| walls(a, 5));
    let password = |a: &mut App, typed: &str, wrong: bool| {
        whole_page(a);
        a.dialog = Some(Dialog::Password { typed: typed.into(), wrong, then: Behind::Shop });
    };
    shoot(dir, "F7-password", normal, 1.0, None, f, |a| password(a, "1234", false));
    shoot(dir, "F8-password-wrong", (456, 640), 1.0, None, f, |a| password(a, "", true));
    shoot(dir, "F9-setup-failed", normal, 1.0, None, f, |a| {
        with_steps(a, true, [How::Done; 3]);
        let refused = Trouble::new("The lock screen picture couldn't be set", "Windows didn't take it. That can happen on a Windows that isn't activated, or where someone else manages the PC.", "Set it in Settings, Personalization, Lock screen. The picture is in the folder below.").path("Picture", Path::new("C:\\ProgramData\\Shop details\\wallpaper\\lock-1a2b3c4d.jpg"));
        let zone = Trouble::new("The time zone couldn't be set", "Windows kept the one it had.", "Set it in Settings, Time & language, Date & time.").fact("Time zone", "Pacific Standard Time");
        let mut run = a.queue.as_ref().unwrap().run.lock().unwrap();
        let place = run.steps.len() - 1;
        for (which, why) in [(Which::Websites, Trouble::io("Couldn't put the websites on the desktop", &std::io::Error::from_raw_os_error(5))), (Which::Clock, zone), (Which::Icons, Trouble::io("This PC and Recycle Bin couldn't be shown on the desktop", &std::io::Error::from_raw_os_error(5))), (Which::Wallpaper, refused)].into_iter().rev() {
            run.steps.insert(place, steps::Step::new(which).failed(why));
        }
        a.opened_row = Some(run.items.len() + place + 3);
    });

    // Files that were changed in an app's folder by hand.
    let by_hand = |a: &mut App, gone: bool| {
        let saved = a.book.apps[1].clone();
        stock(&a.folders, &saved);
        let dir = a.folders.app(&saved.id);
        if gone {
            std::fs::remove_file(dir.join(&saved.file)).unwrap();
        } else {
            std::fs::write(dir.join(&saved.file), b"MZ Nullsoft.NSIS another").unwrap();
            for name in ["settings.ini", "language.txt"] {
                std::fs::write(dir.join(name), name).unwrap();
            }
        }
        a.edit_app = Some(edit(a, 1));
        a.view = View::EditApp;
        let folder = crate::folder::look(&a.folders, &saved, &Default::default(), false);
        a.folder_seen(&saved, folder);
    };
    shoot(dir, "C0-folder-changed", normal, 1.0, None, f, |a| by_hand(a, false));
    shoot(dir, "C1-folder-refused", normal, 1.0, None, f, |a| by_hand(a, true));
    shoot(dir, "C2-smallest-folder-changed", (760, 560), 1.0, None, f, |a| by_hand(a, false));
    shoot(dir, "C3-tiny-folder-changed", (456, 900), 1.0, None, f, |a| by_hand(a, false));
    shoot(dir, "C4-tiny-folder-refused", (456, 900), 1.0, None, f, |a| by_hand(a, true));
    let none_left = |a: &mut App| {
        a.open_starters();
        a.shelf.as_mut().unwrap().apps.retain(|(s, _)| ["google-chrome", "firefox"].contains(&s.id().as_str()));
    };
    shoot(dir, "C5-starters-none-left", normal, 1.0, None, f, none_left);
    shoot(dir, "C6-tiny-starters-none-left", (456, 900), 1.0, None, f, none_left);
    shoot(dir, "C7-ending", normal, 1.0, None, f, |a| {
        installing(a, View::Run);
        a.ending = true;
    });
    shoot(dir, "C8-close-during-run", normal, 1.0, None, f, |a| {
        installing(a, View::Run);
        a.dialog = Some(Dialog::CloseWhileBusy);
    });
    shoot(dir, "C9-one-install-almost-done", normal, 1.0, None, f, |a| {
        let j = Job::App(a.book.apps[1].clone());
        run(a, false, false, vec![(j, done(6, ""), "")]);
    });
    let changes = |ours: &mut book::Book, theirs: &mut book::Book| {
        let app = |book: &mut book::Book, i: usize, change: &dyn Fn(&mut book::App)| change(&mut book.apps[i]);
        app(ours, 0, &|a| a.files[0].sha256 = "newer".into());
        app(ours, 10, &|a| a.presets.push("Office".into()));
        app(ours, 8, &|a| a.args = "/passive".into());
        app(ours, 2, &|a| a.presets.push("Office".into()));
        app(theirs, 2, &|a| (a.files[0].sha256, a.name) = ("other".into(), "VLC".into()));
        ours.commands[1].script += " ";
        ours.commands[1].sha256 = hash_text(&ours.commands[1].script);
        theirs.commands.remove(1);
        ours.apps.remove(9);
        ours.apps[4].files[0].size += 1;
        theirs.shop = shop();
        theirs.bookmarks = marks();
    };
    let first = |ours: &mut book::Book, theirs: &mut book::Book| {
        ours.apps.truncate(8);
        ours.apps[1].files[0].sha256 = "newer".into();
        theirs.apps.drain(2..6);
        theirs.commands.truncate(2);
        ours.commands.truncate(1);
    };
    let found = |last: Option<&str>| Some(sync::Found { root: "E:\\PM Installer".into(), last: last.map(str::to_owned), here: sync::Side::Pc });
    use super::sync::Waiting;
    let plugged = |a: &mut App, waiting: Waiting| {
        a.sync.found = found(Some("2026-12-23"));
        (a.sync.all, a.sync.waiting) = (a.sync.found.iter().cloned().collect(), waiting);
    };
    for (name, size, waiting) in [("E0-flash-drive", normal, Waiting::Nothing), ("E1-flash-drive-waits", normal, Waiting::Things(3, 12)), ("E9-smallest-flash-drive-waits", (760, 560), Waiting::Newer), ("EA-tiny-flash-drive-waits", (456, 900), Waiting::Things(3, 12))] {
        shoot(dir, name, size, 1.0, None, f, |a| {
            plugged(a, waiting);
            a.records = 214;
            a.view = View::Maintenance;
        });
    }
    for (name, size) in [("EB-two-flash-drives", normal), ("EC-smallest-two-flash-drives", (760, 560)), ("ED-tiny-two-flash-drives", (456, 900))] {
        shoot(dir, name, size, 1.0, None, f, |a| {
            plugged(a, Waiting::Things(1, 0));
            a.sync.all.push(sync::Found { root: "F:\\PM Installer".into(), ..a.sync.all[0].clone() });
            a.view = View::Maintenance;
        });
    }
    // What the other pages say about it.
    for (name, size, waiting) in [("EE-apps-notice", normal, Waiting::Things(3, 12)), ("EF-smallest-apps-notice", (760, 560), Waiting::Things(3, 12)), ("EG-tiny-apps-notice", (456, 900), Waiting::Things(12, 214)), ("EH-apps-notice-newer", normal, Waiting::Newer)] {
        shoot(dir, name, size, 1.0, None, f, |a| {
            plugged(a, waiting);
            tick(a, &home);
        });
    }
    shoot(dir, "EI-parts-notice", normal, 1.0, None, f, |a| {
        plugged(a, Waiting::Things(1, 1));
        a.view = View::Parts;
    });
    shoot(dir, "EJ-main-pc-notice", normal, 1.0, None, f, |a| {
        plugged(a, Waiting::Things(2, 9));
        a.sync.found.as_mut().unwrap().here = sync::Side::Drive;
    });
    shoot(dir, "EK-main-pc", normal, 1.0, None, f, |a| {
        plugged(a, Waiting::Things(2, 9));
        a.sync.found.as_mut().unwrap().here = sync::Side::Drive;
        a.view = View::Maintenance;
    });
    for (name, size) in [("E2-sync", normal), ("E3-sync-small", (760, 560)), ("E4-sync-narrow", (456, 900))] {
        shoot(dir, name, size, 1.0, None, f, |a| {
            let look = compared(a, false, changes);
            a.show_sync(look, None);
        });
    }
    for (name, size) in [("E5-sync-first", normal), ("EL-smallest-sync-first", (760, 560)), ("EM-tiny-sync-first", (456, 900))] {
        shoot(dir, name, size, 1.0, None, f, |a| {
            let look = compared(a, true, first);
            a.show_sync(look, None);
        });
    }
    // What can't be done is said before it starts.
    shoot(dir, "EN-sync-left-out", normal, 1.0, None, f, |a| {
        let mut look = compared(a, false, |ours, theirs| {
            theirs.shop.phone = "2".into();
            ours.commands[0].script += "\nexplorer";
            ours.apps[1].presets.clear();
        });
        if let sync::Look::Plan(plan) = &mut look {
            let used = std::io::Error::from_raw_os_error(32);
            plan.unread.push(("Shop details".into(), Trouble::io("Couldn't read logo.png", &used)));
        }
        a.show_sync(look, None);
    });
    shoot(dir, "EO-smallest-sync-going", (760, 560), 1.0, None, f, |a| {
        let look = compared(a, false, changes);
        a.show_sync(look, Some(("Adobe Acrobat Reader", 0.62)));
    });
    shoot(dir, "E6-sync-going", normal, 1.0, None, f, |a| {
        let look = compared(a, false, changes);
        a.show_sync(look, Some(("Google Chrome", 0.37)));
    });
    shoot(dir, "E7-sync-newer", normal, 1.0, None, f, |a| a.show_sync(sync::Look::Newer("0.9.0".into(), PathBuf::new()), None));
    shoot(dir, "E8-sync-same", normal, 1.0, None, f, |a| {
        let theirs = a.folders.root.join("flash");
        a.book.save(&book::Folders { root: theirs.clone(), ..a.folders.clone() }).unwrap();
        let look = sync::look(&a.folders, &a.book, &sync::Found::at(&a.folders.root, theirs), None, true).unwrap();
        a.show_sync(look, None);
    });

    // Troubleshooting: the list before and after, then every part with its test and its fix.
    let some = |a: &mut App| {
        a.checkup.results = check::sample();
        let internet = Outcome { fixed: Some("Turn off the proxy"), ..a.checkup.results[&Part::Internet].clone() };
        a.checkup.results.insert(Part::Internet, internet);
        a.checkup.results.insert(Part::Drivers, Outcome::bad("3 devices don't work").so("Network Controller, Bluetooth, SM Bus Controller", ""));
        [Part::Memory, Part::Speed].iter().for_each(|p| _ = a.checkup.results.remove(p));
        a.view = View::Parts;
    };
    let testing = |a: &mut App| {
        some(a);
        a.checkup.job = Some(Going { part: Part::Disk, step: None, said: "Reading".into(), share: Some(0.43), stop: Default::default() });
        a.checkup.queue = [Part::Memory, Part::Speed].into();
    };
    shoot(dir, "K0-parts", normal, 1.0, None, f, |a| a.view = View::Parts);
    shoot(dir, "K1-parts-tested", normal, 1.0, Some(Pos2::new(200.0, 192.0)), f, testing);
    shoot(dir, "K2-smallest-parts", (760, 560), 1.0, None, f, testing);
    shoot(dir, "K3-tiny-parts", (456, 900), 1.0, None, f, testing);
    shoot(dir, "K4-apps-while-testing", normal, 1.0, None, f, |a| {
        testing(a);
        a.view = View::Apps;
    });
    let part = |a: &mut App, part: Part, mending: bool| {
        (a.checkup.open, a.checkup.mending, a.view) = (part, mending, View::Part);
    };
    let known = |a: &mut App, which: Part| {
        part(a, which, false);
        a.checkup.results = check::sample();
    };
    shoot(dir, "K5-internet", normal, 1.0, None, f, |a| known(a, Part::Internet));
    shoot(dir, "K6-not-tested", normal, 1.0, None, f, |a| part(a, Part::Memory, false));
    let reading = |a: &mut App| {
        testing(a);
        part(a, Part::Disk, false);
    };
    shoot(dir, "K7-testing", normal, 1.0, None, f, reading);
    shoot(dir, "K8-wifi-location", normal, 1.0, None, f, |a| {
        known(a, Part::Wifi);
        let hidden = Outcome::untested("Networks stay hidden until Location is on").so("", "Turn it on in Windows' setting, then test again");
        a.checkup.results.insert(Part::Wifi, Outcome { hidden: true, ..hidden });
    });
    shoot(dir, "K9-battery", normal, 1.0, None, f, |a| known(a, Part::Battery));
    for (name, size) in [("L0-disk", normal), ("L1-smallest-disk", (760, 560)), ("L2-tiny-disk", (456, 900))] {
        shoot(dir, name, size, 1.0, None, f, |a| known(a, Part::Disk));
    }
    for (name, size) in [("L3-slow-pc", normal), ("L4-smallest-slow-pc", (760, 560)), ("L5-tiny-slow-pc", (456, 900))] {
        shoot(dir, name, size, 1.0, None, f, |a| known(a, Part::Speed));
    }
    shoot(dir, "L6-windows", normal, 1.0, None, f, |a| known(a, Part::Windows));
    shoot(dir, "L7-none-here", normal, 1.0, None, f, |a| known(a, Part::Cable));
    // Fixing.
    let went = |a: &mut App, which: Part, all: &[Result<&str, &str>]| {
        for (i, one) in all.iter().enumerate() {
            let result = one.map(|said| Did { said: said.into(), ..Did::default() }).map_err(|why| Trouble::new(format!("{} didn't work", fix::steps(which)[i].name), why, "Try the next one."));
            a.checkup.went.insert((which, i), result);
        }
    };
    let steps = |a: &mut App| {
        part(a, Part::Internet, true);
        went(a, Part::Internet, &[Ok("Wi-Fi is on"), Ok("IPv4 Address: 192.168.0.24\nDefault Gateway: 192.168.0.1"), Err("Windows didn't clear it.")]);
        a.checkup.job = Some(Going { part: Part::Internet, step: Some(3), said: "Turn off the proxy".into(), share: None, stop: Default::default() });
        a.checkup.chain = Some(Chain { part: Part::Internet, at: Some(3), all: true, was: check::Verdict::Bad });
    };
    shoot(dir, "KB-fix-going", normal, 1.0, None, f, steps);
    shoot(dir, "KC-smallest-fix-going", (760, 560), 1.0, None, f, steps);
    shoot(dir, "KD-tiny-fix-going", (456, 900), 1.0, None, f, steps);
    shoot(dir, "KE-fix", normal, 1.0, None, f, |a| {
        some(a);
        part(a, Part::Internet, true);
        went(a, Part::Internet, &[Ok("Wi-Fi is on"), Ok("IPv4 Address: 192.168.0.24\nDefault Gateway: 192.168.0.1")]);
        a.checkup.shown = Some(1);
    });
    shoot(dir, "KH-nothing-helped", normal, 1.0, None, f, |a| {
        part(a, Part::Bluetooth, true);
        went(a, Part::Bluetooth, &[Ok("Bluetooth is on"), Ok(""), Ok("Intel(R) Wireless Bluetooth(R)"), Ok("Windows Update has none for it")]);
        a.checkup.results.insert(Part::Bluetooth, Outcome::bad("Turned off").so("", fix::hopeless(Part::Bluetooth)));
    });
    shoot(dir, "KI-fix-windows", normal, 1.0, None, f, |a| part(a, Part::Windows, true));
    shoot(dir, "KJ-slow-pc", normal, 1.0, None, f, |a| {
        part(a, Part::Speed, true);
        went(a, Part::Speed, &[Ok("Processor\n    38.4 %   chrome\n    12.0 %   MsMpEng\n     2.1 %   explorer\n\nMemory, 5.9 of 7.8 GB in use\n   1,904 MB  chrome\n     412 MB  Teams")]);
        a.checkup.shown = Some(0);
    });
    shoot(dir, "KK-ask-first", normal, 1.0, None, f, |a| {
        part(a, Part::Internet, true);
        a.dialog = Some(Dialog::Step(Part::Internet, fix::steps(Part::Internet).iter().position(|s| s.name == "Reset the network").unwrap()));
    });
    shoot(dir, "KL-startup-options", normal, 1.0, None, f, |a| {
        part(a, Part::Windows, true);
        a.dialog = Some(Dialog::StartupOptions);
    });
    shoot(dir, "KM-close-while-fixing", normal, 1.0, None, f, |a| {
        steps(a);
        a.dialog = Some(Dialog::CloseWhileBusy);
    });
    shoot(dir, "KN-low-battery", normal, 1.0, None, f, |a| {
        tick(a, &home);
        a.dialog = Some(Dialog::LowBattery(17, Vec::new()));
    });

    // Its drivers: before anything was done, and what's left after that.
    let drives = |a: &mut App, after: bool| {
        let mut missing: Vec<Missing> = demo::laptop().into_iter().filter_map(|device| Some(Missing { fault: device.fault()?, device })).collect();
        if after {
            missing.drain(..3);
            missing[0].fault = Fault::Restart;
            a.drivers.without = missing.iter().filter(|m| m.fault == Fault::NoDriver).map(|m| m.device.id.clone()).collect();
        }
        a.drivers.found = Some(drivers::Found { missing, connected: after, wifi: after });
        part(a, Part::Drivers, false);
    };
    shoot(dir, "I0-drivers", normal, 1.0, None, f, |a| drives(a, false));
    shoot(dir, "I1-drivers-after", normal, 1.0, Some(Pos2::new(200.0, 120.0)), f, |a| drives(a, true));
    shoot(dir, "I2-drivers-none-missing", normal, 1.0, None, f, |a| {
        drives(a, true);
        a.drivers.found.as_mut().unwrap().missing.clear();
    });
    shoot(dir, "I3-drivers-online", normal, 1.0, None, f, |a| {
        drives(a, true);
        a.drivers.job = Some(("Asking Windows Update".into(), None));
    });
    shoot(dir, "I4-smallest-drivers", (760, 560), 1.0, None, f, |a| drives(a, false));
    shoot(dir, "I5-tiny-drivers", (456, 900), 1.0, None, f, |a| drives(a, false));
    for (name, n, after, asked) in [("I6-device-without", 0, false, false), ("I7-device-not-to-find", 2, true, true), ("I8-device-broken", 4, false, false)] {
        shoot(dir, name, normal, 1.0, None, f, |a| {
            drives(a, after);
            let why = a.drivers.found.as_ref().unwrap().missing[n].trouble(asked);
            a.dialog = Some(Dialog::Trouble(why));
        });
    }
    shoot(dir, "I9-tiny-drivers-going", (456, 900), 1.0, None, f, |a| {
        drives(a, true);
        a.drivers.job = Some(("Installing Intel(R) Wi-Fi 6 AX201 160MHz".into(), Some(0.4)));
    });
    shoot(dir, "IA-close-while-installing-drivers", normal, 1.0, None, f, |a| {
        drives(a, false);
        a.drivers.job = Some(("Installing Intel(R) Wi-Fi 6 AX201 160MHz".into(), Some(0.18)));
        a.dialog = Some(Dialog::CloseWhileBusy);
    });

    // Cleaning up: what can go, and the switches for speed.
    let bloat = |name: &str| Bloat { name: name.into(), how: Gets::Packages(Vec::new()) };
    let bloated = |a: &mut App, picked: &[&str]| {
        let mut list: Vec<Bloat> = ["McAfee LiveSafe", "WebAdvisor by McAfee"].map(|n| Bloat { name: n.into(), how: Gets::Own(Listed::sample(n)) }).into();
        list.extend(["3D Viewer", "Candy Crush Saga", "Cortana", "Feedback Hub", "HP Connected Photo", "HP JumpStarts", "Mail and Calendar", "Maps", "Microsoft 365", "Mixed Reality Portal", "Movies & TV", "OneNote for Windows 10", "Phone Link", "Skype", "Solitaire Collection", "Spotify", "Tips", "Weather", "Xbox Console Companion"].map(bloat));
        a.cleanup.list = Some(list);
        a.cleanup.picked = picked.iter().map(|p| (*p).to_owned()).collect();
        a.view = View::Cleanup;
    };
    shoot(dir, "J0-clean-up", normal, 1.0, None, f, |a| bloated(a, &[]));
    let some = ["McAfee LiveSafe", "Candy Crush Saga", "Cortana", "Skype"];
    shoot(dir, "J1-clean-up-ticked", normal, 1.0, Some(Pos2::new(500.0, 240.0)), f, |a| bloated(a, &some));
    for (name, picked) in [("J2-remove-both", &some[..]), ("J3-remove-one", &some[1..2]), ("J4-remove-antivirus", &some[..1])] {
        shoot(dir, name, normal, 1.0, None, f, |a| {
            bloated(a, picked);
            a.dialog = Some(Dialog::RemoveApps);
        });
    }
    let removing = |a: &mut App, said: &str| {
        bloated(a, &some);
        a.cleanup.job = Some((said.into(), Some(0.5)));
    };
    shoot(dir, "J5-removing", normal, 1.0, None, f, |a| removing(a, "Removing Cortana"));
    shoot(dir, "J6-removing-antivirus", normal, 1.0, None, f, |a| removing(a, "Follow the uninstaller of McAfee LiveSafe"));
    shoot(dir, "J7-apps-while-removing", normal, 1.0, None, f, |a| {
        removing(a, "Removing Cortana");
        a.view = View::Apps;
    });
    shoot(dir, "J8-close-while-removing", normal, 1.0, None, f, |a| {
        removing(a, "Removing Cortana");
        a.dialog = Some(Dialog::CloseWhileBusy);
    });
    shoot(dir, "J9-nothing-to-remove", normal, 1.0, None, f, |a| {
        bloated(a, &[]);
        a.cleanup.list = Some(Vec::new());
    });
    shoot(dir, "JA-smallest-clean-up", (760, 560), 1.0, None, f, |a| bloated(a, &some));
    shoot(dir, "JB-tiny-clean-up", (456, 900), 1.0, None, f, |a| bloated(a, &some));
    shoot(dir, "JC-still-there", normal, 1.0, None, f, |a| {
        bloated(a, &some);
        a.removed(bloat::sample());
    });
    let speedy = |a: &mut App, weak: bool| {
        bloated(a, &[]);
        (a.pc.memory_gb, a.pc.disk) = if weak { (3.9, Disk::Hdd) } else { (16.0, Disk::Ssd) };
        let on = Some(!weak);
        a.cleanup.state = Some(speed::sample(on, on, on));
        a.cleanup.speed = true;
    };
    shoot(dir, "JD-speed", normal, 1.0, None, f, |a| speedy(a, true));
    shoot(dir, "JE-speed-on", normal, 1.0, Some(Pos2::new(500.0, 160.0)), f, |a| speedy(a, false));
    shoot(dir, "JF-smallest-speed", (760, 560), 1.0, None, f, |a| speedy(a, true));
    shoot(dir, "JG-tiny-speed", (456, 900), 1.0, None, f, |a| speedy(a, true));
    shoot(dir, "JH-speed-another-account", normal, 1.0, None, f, |a| {
        speedy(a, false);
        a.pc.disk = Disk::Hdd;
        a.cleanup.state = Some(speed::sample(None, None, None));
    });
    shoot(dir, "D0-apps-long-name", normal, 1.0, Some(Pos2::new(800.0, 296.0)), f, |a| tick(a, &["a:microsoft-visual-c-2015-2022-redistributable-x64"]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue;
    use egui::{Key, Modifiers, PointerButton};

    /// A mouse for an app with no window.
    struct Hand(Context, f64);

    impl Hand {
        fn frame(&mut self, app: &mut App, event: Event) {
            self.1 += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 680.0))), time: Some(self.1), events: vec![event], ..Default::default() };
            self.0.clone().run_ui(raw, |ui| app.ui(ui)).textures_delta.clear();
        }

        fn click(&mut self, app: &mut App, x: f32, y: f32) {
            let pos = Pos2::new(x, y);
            for _ in 0..12 {
                self.frame(app, Event::PointerMoved(pos));
            }
            for pressed in [true, false] {
                self.frame(app, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            }
        }

        fn press(&mut self, app: &mut App, key: Key) {
            self.frame(app, Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            self.wait(app);
        }

        /// Long enough for anything that moves to arrive.
        fn wait(&mut self, app: &mut App) {
            for _ in 0..30 {
                self.frame(app, Event::PointerGone);
            }
        }

        /// Presses the left or right button of the dialog that has to be open.
        fn answer(&mut self, app: &mut App, x: f32) {
            assert!(app.dialog.is_some(), "it should have asked first");
            // Its height depends on its text, so this tries down from its middle.
            for y in (340..480).step_by(12) {
                if app.dialog.is_some() {
                    self.click(app, x, y as f32);
                }
            }
            assert!(app.dialog.is_none(), "the dialog has no button there");
        }
    }

    #[test]
    fn cancel_buttons_reach_the_queue() {
        let base = std::env::temp_dir().join(format!("pm installer buttons-{}", std::process::id()));
        let folders = book::Folders { root: base.join("drive"), work: base.join("work") };
        let ctx = Context::default();
        let mut app = App::new(&ctx, folders.clone());
        app.book = sample(&folders);
        let running = || State::Running(Instant::now());
        // 7-Zip and Notepad++ can be stopped right away. LibreOffice is an MSI, so it asks.
        let states = [(0, State::Done { took: Duration::from_secs(4), sure: true, restart: false }), (1, running()), (6, running()), (10, running()), (2, State::Queued), (3, State::Queued)];
        let items = states.into_iter().map(|(i, state)| Item { state, ..Item::new(Job::App(app.book.apps[i].clone())) }).collect();
        app.queue = Some(Queue::pretend(Run { items, started: Some(Instant::now()), ..Run::default() }));
        app.settled = true;
        app.view = View::Run;

        let mut hand = Hand(ctx, 0.0);
        let stopping = |app: &App| app.queue.as_ref().unwrap().run.lock().unwrap().items.iter().map(Item::cancelling).collect::<Vec<_>>();
        let skipped = |app: &App| app.queue.as_ref().unwrap().run.lock().unwrap().items.iter().filter(|i| i.state == State::Skipped).count();
        let row = |i: usize| 122.0 + 70.0 * i as f32;
        let (cancel, left, right) = (902.0, 404.0, 595.0);

        hand.click(&mut app, cancel, row(1));
        assert_eq!(stopping(&app), [false, true, false, false, false, false]);
        hand.click(&mut app, cancel, row(2));
        hand.answer(&mut app, left);
        assert!(!stopping(&app)[2], "Keep going keeps going");
        hand.click(&mut app, cancel, row(2));
        hand.answer(&mut app, right);
        assert!(stopping(&app)[2]);
        hand.click(&mut app, cancel, row(4));
        assert_eq!(skipped(&app), 1);
        hand.click(&mut app, 892.0, 632.0);
        assert_eq!(skipped(&app), 2, "Skip the rest");
        assert!(!stopping(&app)[3], "what's running carries on");
        hand.click(&mut app, 108.0, 632.0);
        hand.answer(&mut app, right);
        assert!(stopping(&app)[3], "Cancel all");
    }

    fn long_app(name: &str) -> (App, Hand, PathBuf) {
        let base = std::env::temp_dir().join(format!("pm installer {name}-{}", std::process::id()));
        let folders = book::Folders { root: base.join("drive"), work: base.join("work") };
        let ctx = Context::default();
        let mut app = App::new(&ctx, folders.clone());
        app.book = sample(&folders);
        lengthen(&mut app);
        (app, Hand(ctx, 0.0), base)
    }

    /// The tile at the bottom left of a list, and the middle of the bottom row of buttons.
    const LAST: (f32, f32) = (200.0, 560.0);
    const FOOT: f32 = 632.0;
    /// The same row while the line for what's going on is under it, and that line.
    const ABOVE: f32 = 600.0;
    const STRIP: (f32, f32) = (300.0, 648.0);
    /// The arrow at the top left that leads back.
    const BACK: (f32, f32) = (48.0, 50.0);
    /// "Select all", behind the two presets of the app list or alone above the commands.
    const ALL: [(f32, f32); 2] = [(573.0, 104.0), (500.0, 104.0)];

    #[test]
    fn long_lists_can_be_reached_to_the_end() {
        let (mut app, mut hand, _) = long_app("long list");
        let tick = |app: &App| app.ticked.iter().cloned().collect::<Vec<_>>();
        hand.wait(&mut app);
        hand.press(&mut app, Key::End);
        hand.click(&mut app, LAST.0, LAST.1);
        assert_eq!(tick(&app), ["a:app-118"], "three side by side, so the last row starts with this one");

        // Editing an app and coming back doesn't lose the place.
        app.edit_app = Some(EditApp::new(app.book.apps[117].clone(), false));
        app.go(View::EditApp);
        hand.wait(&mut app);
        hand.press(&mut app, Key::Escape);
        assert_eq!(app.view, View::Apps);
        hand.click(&mut app, LAST.0, LAST.1);
        assert!(app.ticked.is_empty(), "the same tile is still there");

        // A question in front keeps the page still.
        app.dialog = Some(Dialog::DeleteApp("app-1".into()));
        hand.press(&mut app, Key::Home);
        assert!(app.dialog.is_some());
        app.dialog = None;
        hand.wait(&mut app);
        hand.click(&mut app, LAST.0, LAST.1);
        assert_eq!(tick(&app), ["a:app-118"]);
        hand.press(&mut app, Key::PageUp);
        hand.click(&mut app, LAST.0, LAST.1);
        assert!(!app.ticked.contains("a:app-115") && app.ticked.len() == 2, "a page further up: {:?}", app.ticked);
    }

    #[test]
    fn a_license_number_is_typed_copied_and_removed() {
        let (mut app, mut hand, base) = long_app("license");
        app.book.apps.truncate(1);
        let first = &mut app.book.apps[0];
        (first.silent, first.args, first.files[0].size) = (false, String::new(), 5);
        stock(&app.folders, first);
        // Its switch, its field and "Copy" above them.
        let (switch, number, copy) = ((470.0, 458.0), (200.0, 458.0), (474.0, 424.0));
        app.open_app(app.book.apps[0].clone(), false);
        looked(&mut app, &mut hand);
        hand.click(&mut app, switch.0, switch.1);
        hand.click(&mut app, number.0, number.1);
        hand.frame(&mut app, Event::Text(" AB12-34 ".into()));
        hand.click(&mut app, copy.0, copy.1);
        assert!(app.toasts.shows("Copied"));
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!((app.view, app.book.apps[0].license.as_str()), (View::Apps, "AB12-34"));
        assert_eq!(book::Book::load(&app.folders).0.apps[0].license, "AB12-34");

        // While it installs, its row has the number too.
        app.toasts = Default::default();
        let item = Item { state: State::Running(Instant::now()), ..Item::new(Job::App(app.book.apps[0].clone())) };
        app.queue = Some(Queue::pretend(Run { items: vec![item], started: Some(Instant::now()), ..Run::default() }));
        (app.settled, app.view) = (true, View::Run);
        hand.wait(&mut app);
        hand.click(&mut app, 200.0, 158.0);
        assert!(app.toasts.shows("Copied"));

        // Switched off, it's gone.
        app.queue = None;
        app.open_app(app.book.apps[0].clone(), false);
        looked(&mut app, &mut hand);
        hand.click(&mut app, switch.0, switch.1);
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!((app.view, app.book.apps[0].license.as_str(), app.book.apps[0].silent), (View::Apps, "", false));

        // One that installs silently gets its own window, since someone has to type the number there.
        app.book.apps[0].silent = true;
        app.open_app(app.book.apps[0].clone(), false);
        looked(&mut app, &mut hand);
        let now = |a: &App| a.edit_app.as_ref().map(|e| (e.licensed, e.app.silent)).unwrap();
        for wanted in [(true, false), (false, true), (true, false)] {
            hand.click(&mut app, switch.0, switch.1);
            assert_eq!(now(&app), wanted);
        }
        // Whoever knows better picks "Silently" again, and then that stays.
        app.edit_app.as_mut().unwrap().app.silent = true;
        app.edit_app.as_mut().unwrap().windowed = false;
        hand.click(&mut app, switch.0, switch.1);
        assert_eq!(now(&app), (false, true));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn what_failed_silently_can_use_its_own_window() {
        let (mut app, mut hand, base) = long_app("own window");
        app.book.apps.truncate(2);
        for a in &mut app.book.apps {
            (a.silent, a.files[0].size) = (true, 5);
            stock(&app.folders, a);
        }
        // Nobody asks Windows Defender for anything here.
        app.book.settings.scan = true;
        let failed = |a: &book::App, try_window: bool| Item { state: State::Failed, trouble: Some(exit_code(Kind::Nsis, 1)), facts: stats::Facts { try_window, ..Default::default() }, ..Item::new(Job::App(a.clone())) };
        let items = vec![failed(&app.book.apps[0], false), failed(&app.book.apps[1], true)];
        app.queue = Some(Queue::pretend(Run { items, over: true, started: Some(Instant::now()), ..Run::default() }));
        (app.settled, app.view) = (true, View::Run);
        hand.wait(&mut app);
        // Only the second one has the button, left of "Details".
        hand.click(&mut app, 784.0, 122.0);
        assert!(app.book.apps.iter().all(|a| a.silent) && app.view == View::Run);
        let names = |a: &App| a.queue.as_ref().unwrap().run.lock().unwrap().items.iter().map(|i| i.job.name().to_owned()).collect::<Vec<_>>();
        app.queue.as_ref().unwrap().run.lock().unwrap().items.swap(0, 1);
        app.opened_row = None;
        hand.wait(&mut app);
        hand.click(&mut app, 784.0, 122.0);
        assert_eq!(app.book.apps.iter().map(|a| a.silent).collect::<Vec<_>>(), [true, false]);
        assert!(!book::Book::load(&app.folders).0.apps[1].silent, "it stays that way");
        assert_eq!(names(&app), [app.book.apps[1].name.clone()], "and only that one runs");
        until(&mut app, &mut hand, &|a| !a.busy());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_license_number_is_copied_in_blocks_from_a_small_bar() {
        let (mut app, mut hand, base) = long_app("license blocks");
        app.book.apps.truncate(1);
        let first = &mut app.book.apps[0];
        (first.silent, first.args, first.license, first.files[0].size) = (false, String::new(), "3627-73387-38383".into(), 5);
        stock(&app.folders, first);
        let state = |app: &App| app.taken.get("3627-73387-38383").map(|t| t.state());

        // The switch is beside the number.
        app.open_app(app.book.apps[0].clone(), false);
        looked(&mut app, &mut hand);
        hand.click(&mut app, 952.0, 458.0);
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.view == View::Apps && app.book.apps[0].license_blocks);
        assert!(book::Book::load(&app.folders).0.apps[0].license_blocks);

        // "Copy next" in its row, which turns the window into the bar.
        let run = |app: &mut App| {
            let item = Item { state: State::Running(Instant::now()), ..Item::new(Job::App(app.book.apps[0].clone())) };
            app.queue = Some(Queue::pretend(Run { items: vec![item], started: Some(Instant::now()), ..Run::default() }));
            (app.settled, app.view) = (true, View::Run);
        };
        run(&mut app);
        hand.wait(&mut app);
        hand.click(&mut app, 326.0, 166.0);
        assert_eq!((state(&app), app.is_bar()), (Some((vec![0], 1)), true));
        assert!(!app.toasts.shows("Copied"), "the block says it itself");

        // The bar is only as large as it has to be, and gets another line where there's no room.
        let [wide, high] = app.bar_size(1900.0);
        assert!((450.0..620.0).contains(&wide) && high == 56.0, "{wide} x {high}");
        let [narrow, higher] = app.bar_size(440.0);
        assert!(narrow <= 443.0 && higher > high, "{narrow} x {higher}");

        // Its own buttons are at the right, here in the middle of a window that hasn't shrunk.
        hand.wait(&mut app);
        let (next, back) = ((934.0, 340.0), (814.0, 340.0));
        hand.click(&mut app, next.0, next.1);
        assert_eq!(state(&app), Some((vec![0, 1], 2)));
        hand.click(&mut app, 80.0, 28.0);
        assert_eq!(state(&app), Some((vec![0, 1], 1)), "a block that's clicked is copied again");
        hand.click(&mut app, back.0, back.1);
        assert!(!app.is_bar() && app.view == View::Run);

        // A question needs the whole window.
        hand.click(&mut app, 326.0, 166.0);
        assert!(app.is_bar());
        app.dialog = Some(Dialog::Restart);
        hand.wait(&mut app);
        assert!(!app.is_bar() && app.dialog.is_some());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn ready_made_commands_are_ticked_and_added() {
        let (mut app, mut hand, base) = long_app("ready-made commands");
        app.readying = true;
        app.book.commands.clear();
        app.go(View::Commands);
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!(app.view, View::MoreCommands);
        // Nothing ticked, nothing to add.
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!(app.view, View::MoreCommands);
        for x in [200.0, 500.0, 500.0] {
            hand.click(&mut app, x, 122.0);
        }
        hand.click(&mut app, 892.0, FOOT);
        let all = crate::starter::commands();
        assert_eq!((app.view, app.book.commands.len()), (View::Commands, 1));
        assert!(all[0].is(&app.book.commands[0]) && app.book.commands[0].intact(), "it can be run right away");
        assert_eq!(book::Book::load(&app.folders).0.commands, app.book.commands);

        // The ones on the list aren't offered again.
        app.open_more_commands();
        hand.wait(&mut app);
        hand.click(&mut app, 200.0, 122.0);
        assert!(app.wanted.len() == 1 && app.wanted.contains(&all[1].name), "{:?}", app.wanted);
        // What there is to know about one is on the list too, until it's rewritten.
        let mut one = all[0].clone().command("x".into());
        assert_eq!(app.about_command(&one), "Takes minutes on a hard disk");
        one.script.push_str(" /quiet");
        assert_eq!(app.about_command(&one), "");

        // One of your own, for cmd.
        hand.click(&mut app, 108.0, FOOT);
        assert_eq!(app.view, View::EditCommand);
        hand.click(&mut app, 160.0, 188.0);
        assert_eq!(app.edit_command.as_ref().unwrap().command.runs, Runs::Cmd);
        hand.click(&mut app, 200.0, 134.0);
        hand.frame(&mut app, Event::Text("Say hello".into()));
        hand.click(&mut app, 300.0, 300.0);
        hand.frame(&mut app, Event::Text("echo hello".into()));
        hand.click(&mut app, 892.0, FOOT);
        let last = app.book.commands.last().unwrap().clone();
        assert_eq!((app.view, last.name.as_str(), last.script.as_str(), last.runs), (View::Commands, "Say hello", "echo hello", Runs::Cmd));

        // With all of them on the list there's nothing to pick from.
        assert!(crate::starter::stock(&mut app.book) && app.save());
        app.open_more_commands();
        assert_eq!(app.view, View::EditCommand);

        // The app does that by itself with a list from before, and only once.
        let mut old = book::Book::load(&app.folders).0;
        old.settings.ready_made = false;
        old.commands.truncate(1);
        old.save(&app.folders).unwrap();
        let mut app = App::new(&Context::default(), app.folders.clone());
        assert_eq!(app.book.commands.len(), all.len());
        app.book.commands.pop();
        assert!(app.save());
        assert_eq!(App::new(&Context::default(), app.folders.clone()).book.commands.len(), all.len() - 1);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn select_all_and_unselect_all() {
        let (mut app, mut hand, _) = long_app("select all");
        app.ticked.insert("c:show-file-extensions".into());
        app.ticked.insert("a:app-7".into());
        hand.wait(&mut app);
        hand.click(&mut app, ALL[0].0, ALL[0].1);
        assert_eq!(app.ticked.len(), 121, "every app, and the command from before");
        hand.click(&mut app, ALL[0].0, ALL[0].1);
        assert_eq!(app.ticked.iter().collect::<Vec<_>>(), ["c:show-file-extensions"], "only this list is cleared");
        app.go(View::Commands);
        hand.wait(&mut app);
        hand.click(&mut app, ALL[1].0, ALL[1].1);
        assert_eq!(app.ticked.len(), app.book.commands.len());
    }

    #[test]
    fn the_specs_page_opens_and_closes() {
        let (mut app, mut hand, _) = long_app("specs page");
        app.go(View::Commands);
        app.specs = crate::specs::sample();
        hand.wait(&mut app);
        let first = (200.0, 166.0);
        hand.click(&mut app, first.0, first.1);
        assert!(app.view == View::Specs && !app.reading_specs, "what was read before is shown at once");
        assert!(app.ticked.is_empty(), "it isn't something to install");
        assert!(!app.all_specs, "the simple view comes first");
        let (simple, detailed) = ((835.0, 50.0), (925.0, 50.0));
        hand.click(&mut app, detailed.0, detailed.1);
        assert!(app.all_specs);
        hand.click(&mut app, detailed.0, detailed.1);
        assert!(app.all_specs, "it's picked already");
        hand.click(&mut app, simple.0, simple.1);
        assert!(!app.all_specs);
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.toasts.shows("Copied"));
        hand.click(&mut app, BACK.0, BACK.1);
        assert_eq!(app.view, View::Commands);

        // When Windows doesn't answer there's nothing to show but the reason.
        app.specs.clear();
        app.reading_specs = true;
        app.go(View::Specs);
        app.tx.send(crate::ui::Msg::Specs(Err(Trouble::new("Windows didn't answer", "", "")))).unwrap();
        hand.wait(&mut app);
        assert!(app.view == View::Commands && app.dialog.is_some() && !app.reading_specs);
    }

    #[test]
    fn the_estimate_follows_what_is_ticked() {
        let (mut app, mut hand, _) = long_app("estimate");
        app.pc = crate::pc::tests::pc("AMD Ryzen 5", 12, 3600, 16.0, crate::pc::Disk::Ssd);
        hand.wait(&mut app);
        assert!(app.estimate.is_none(), "nothing is ticked");
        let mut after = |app: &mut App, ids: &[usize]| {
            app.ticked = ids.iter().map(|i| format!("a:app-{i}")).collect();
            hand.wait(app);
            app.estimate.as_ref().unwrap().1
        };
        let (one, three) = (after(&mut app, &[2]), after(&mut app, &[1, 2, 3]));
        assert!(one > 3.0 && three > one, "{one} and {three}");
        app.pc = crate::pc::tests::pc("Intel Celeron", 2, 1100, 4.0, crate::pc::Disk::Hdd);
        app.estimate = None;
        assert!(after(&mut app, &[1, 2, 3]) > three * 1.5, "a weak PC takes longer");
    }

    #[test]
    fn installs_are_recorded_once_the_drive_is_back() {
        let (mut app, mut hand, base) = long_app("records");
        let done = State::Done { took: Duration::from_secs(20), sure: true, restart: false };
        let items = vec![Item { state: done, ..Item::new(Job::App(app.book.apps[0].clone())) }];
        app.pc = crate::pc::tests::pc("Intel Celeron", 2, 1100, 4.0, crate::pc::Disk::Hdd);
        app.queue = Some(Queue::pretend(Run { items, over: true, unsaved: "one,install\r\n".into(), copy_speed: 31.4e6, copied: (50e6, 1.6), ..Run::default() }));
        app.settled = false;
        app.view = View::Run;
        hand.wait(&mut app);
        assert_eq!((app.unsaved.as_str(), app.book.settings.drive_speed), ("one,install\r\n", 31));
        assert!(app.book.apps[0].usual < 12, "20 seconds on this PC are {} on a good one", app.book.apps[0].usual);
        std::fs::create_dir_all(base.join("drive")).unwrap();
        app.leave();
        let text = std::fs::read_to_string(crate::stats::file(&app.folders)).unwrap();
        let _ = std::fs::remove_dir_all(base);
        assert!(app.unsaved.is_empty() && text.ends_with("Whole run s\r\none,install\r\n"), "{text}");
    }

    #[test]
    fn shop_details_are_typed_and_saved() {
        let (mut app, mut hand, base) = long_app("shop page");
        app.open_shop();
        hand.wait(&mut app);
        let (save, cancel) = (892.0, 500.0);
        hand.click(&mut app, save, FOOT);
        assert_eq!(app.view, View::EditShop, "it needs a name first");
        hand.click(&mut app, 200.0, 218.0);
        hand.frame(&mut app, Event::Text("A shop".into()));
        app.edit_shop.as_mut().unwrap().logo = Some(Logo { ico: vec![1], png: vec![2] });

        // A drive that can't be written to loses nothing.
        std::fs::create_dir_all(base.join("drive")).unwrap();
        std::fs::write(base.join("drive\\shop"), "in the way").unwrap();
        hand.click(&mut app, save, FOOT);
        assert!(app.view == View::EditShop && app.edit_shop.as_ref().unwrap().logo.is_some());
        app.troubles.clear();
        app.dialog = None;
        std::fs::remove_file(base.join("drive\\shop")).unwrap();
        hand.click(&mut app, save, FOOT);
        assert_eq!(app.view, View::Maintenance);
        assert_eq!(std::fs::read(base.join("drive\\shop\\logo.png")).unwrap(), [2]);
        let (saved, trouble) = book::Book::load(&app.folders);
        assert!(trouble.is_none() && saved.shop == Shop { name: "A shop".into(), ..Shop::default() });

        app.open_shop();
        hand.wait(&mut app);
        hand.click(&mut app, 200.0, 218.0);
        hand.frame(&mut app, Event::Text(" typed by mistake".into()));
        hand.click(&mut app, cancel, FOOT);
        assert_eq!((app.view, app.book.shop.name.as_str()), (View::Maintenance, "A shop"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn websites_are_added_with_their_icons() {
        use crate::demo::web;
        let (mut app, mut hand, base) = long_app("websites");
        std::fs::create_dir_all(base.join("drive")).unwrap();
        app.icon_side = 32;
        let ico = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("branding\\web\\favicon.ico")).unwrap();
        web::put("/websites/icon.ico", web::Reply::new(200, &ico));
        web::put("/websites/", web::Reply { headers: "Content-Type: text/html\r\n".into(), ..web::Reply::new(200, b"<html><link rel=icon href=icon.ico></html>") });
        let address = format!("{}/websites/", web::base());
        app.open_shop();
        hand.wait(&mut app);
        // Add, and the cursor is in the name.
        hand.click(&mut app, 918.0, 432.0);
        hand.wait(&mut app);
        hand.frame(&mut app, Event::Text("Shop".into()));
        hand.press(&mut app, Key::Tab);
        hand.frame(&mut app, Event::Text(address.clone()));
        hand.wait(&mut app);
        let row = |app: &App| app.edit_shop.as_ref().unwrap().sites[0].site.clone();
        assert!(row(&app).name == "Shop" && row(&app).address == address && !app.icons.contains_key(&format!("?site {address}")), "nothing is asked while someone types");
        hand.click(&mut app, 200.0, 218.0);
        until(&mut app, &mut hand, &|a| a.icons.get(&format!("?site {address}")).is_some_and(Option::is_some));
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!((app.view, app.book.websites.len()), (View::Maintenance, 1), "a website needs no shop");
        let site = app.book.websites[0].clone();
        assert!(site.id == "shop" && std::fs::read(site.ico(&app.folders)).unwrap() == ico);

        // Another address has another icon, or none.
        app.open_shop();
        assert!(!app.unsaved_shop());
        app.edit_shop.as_mut().unwrap().sites[0].site.address = "example.com".into();
        app.edit_shop.as_mut().unwrap().sites.push(SiteRow::default());
        hand.wait(&mut app);
        assert!(app.save_details() && app.book.websites[0].address == "https://example.com" && app.book.websites.len() == 1 && !site.ico(&app.folders).exists());
        // One that's found after it was saved is kept.
        app.site_icon("https://example.com".into(), Some((egui::ColorImage::filled([1, 1], egui::Color32::RED), vec![7])));
        assert_eq!(std::fs::read(site.ico(&app.folders)).unwrap(), [7]);
        app.open_shop();
        app.edit_shop.as_mut().unwrap().sites[0].site.address = "not a site".into();
        assert!(!app.save_details() && app.troubles.pop_back().is_some_and(|t| t.what == "Shop needs an address"));
        app.edit_shop.as_mut().unwrap().sites.clear();
        assert!(app.save_details() && !base.join("drive\\websites").exists());
        // A phone number needs a name to go with it.
        app.open_shop();
        app.edit_shop.as_mut().unwrap().shop.phone = "1".into();
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!(app.view, View::EditShop);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn the_password_opens_the_shops_pages() {
        let (mut app, mut hand, base) = long_app("password");
        std::fs::create_dir_all(base.join("drive")).unwrap();
        app.open_shop();
        app.edit_shop.as_mut().unwrap().password = " 12 34 ".into();
        assert!(app.unsaved_shop() && app.save_details() && !app.locked(), "whoever sets it knows it");
        app.edit_shop = None;
        app.go(View::Maintenance);
        assert_eq!(book::Book::load(&app.folders).0.settings.password, "12 34");

        // The next time the app opens.
        app.unlocked = false;
        let asks = |app: &App| matches!(app.dialog, Some(Dialog::Password { .. }));
        for what in [Behind::Shop, Behind::ShopSwitch, Behind::WallsSwitch] {
            app.enter(what);
            assert!(asks(&app) && app.view == View::Maintenance && !app.book.shop.paused && !app.book.settings.wallpapers);
            hand.press(&mut app, Key::Escape);
            assert!(app.dialog.is_none() && app.locked());
        }
        app.enter(Behind::ShopSwitch);
        hand.wait(&mut app);
        hand.frame(&mut app, Event::Text("1234".into()));
        hand.press(&mut app, Key::Enter);
        assert!(matches!(&app.dialog, Some(Dialog::Password { typed, wrong: true, .. }) if typed.is_empty()) && app.locked());
        hand.frame(&mut app, Event::Text("12 34".into()));
        hand.press(&mut app, Key::Enter);
        assert!(app.dialog.is_none() && !app.locked() && app.book.shop.paused);
        // Everything behind it is open from now on, and stays so on other pages.
        for what in [Behind::WallsSwitch, Behind::Shop] {
            app.enter(what);
            assert!(app.dialog.is_none());
        }
        assert!(app.view == View::EditShop && app.book.settings.wallpapers);
        app.go(View::Apps);
        app.go(View::Maintenance);
        app.enter(Behind::ShopSwitch);
        assert!(app.dialog.is_none() && !app.book.shop.paused);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn wallpapers_are_picked_and_saved() {
        let (mut app, mut hand, base) = long_app("wallpapers");
        std::fs::create_dir_all(base.join("drive")).unwrap();
        let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("branding\\web\\icon-512.png");
        let text = base.join("text.jpg");
        std::fs::write(&text, "hello").unwrap();
        // The second half of the shop's page.
        const PICTURES: (f32, f32) = (922.0, 50.0);
        app.open_shop();
        hand.wait(&mut app);
        hand.click(&mut app, PICTURES.0, PICTURES.1);
        hand.wait(&mut app);
        hand.click(&mut app, 108.0, FOOT);
        hand.wait(&mut app);
        assert!(app.edit_walls.as_ref().unwrap().pairs.len() == 1 && !app.unsaved_shop());
        for (place, x) in [(0, 100.0), (1, 260.0)] {
            hand.click(&mut app, x, 140.0);
            assert!(app.asks.pop() == Some(super::super::Ask::Wallpaper(0, place)));
        }
        let slots = |app: &App| app.edit_walls.as_ref().unwrap().pairs[0].pictures.clone();
        app.picked(super::super::Ask::Wallpaper(0, 1), text);
        until(&mut app, &mut hand, &|a| a.dialog.is_some());
        assert_eq!(slots(&app), [None, None], "a picture that isn't one doesn't stay");
        app.dialog = None;
        app.picked(super::super::Ask::Wallpaper(0, 0), picture.clone());
        until(&mut app, &mut hand, &|a| a.edit_walls.as_ref().unwrap().thumbs.contains_key(&picture));
        // It outlasts another page.
        app.go(View::Maintenance);
        assert!(app.works().iter().any(|w| w.said == "The shop details aren't saved yet"));
        app.open_shop();
        assert_eq!(slots(&app), [Some(picture), None]);
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        until(&mut app, &mut hand, &|a| a.view == View::Maintenance);
        let saved = book::Book::load(&app.folders).0.wallpapers;
        assert!(saved.len() == 1 && saved[0].name == "icon-512" && app.folders.wallpaper(&saved[0].id).join("desktop.png").exists() && app.edit_walls.is_none());

        // The cross takes the pair away, once that's saved. A name that was typed goes with it.
        app.open_shop();
        app.edit_shop.as_mut().unwrap().shop.name = "A shop".into();
        hand.wait(&mut app);
        hand.click(&mut app, PICTURES.0, PICTURES.1);
        hand.wait(&mut app);
        hand.click(&mut app, 318.0, 196.0);
        assert!(app.edit_walls.as_ref().unwrap().pairs.is_empty() && app.unsaved_shop());
        hand.click(&mut app, 892.0, FOOT);
        until(&mut app, &mut hand, &|a| a.view == View::Maintenance && !base.join("drive\\wallpapers").exists());
        assert!(app.book.wallpapers.is_empty() && book::Book::load(&app.folders).0.shop.name == "A shop");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_zip_is_added_and_its_file_changed() {
        let (mut app, mut hand, base) = long_app("zip page");
        app.book.apps.clear();
        std::fs::create_dir_all(base.join("drive")).unwrap();
        let zip = base.join("downloads\\My Tool.zip");
        let explorer = std::fs::read("C:\\Windows\\explorer.exe").unwrap();
        crate::zips::tests::make(&zip, &[("My Tool/tool.exe", &explorer), ("My Tool/extra/setup.exe", b"MZ Nullsoft.NSIS.exehead")]);
        // The answer comes from another thread.
        let until = |app: &mut App, hand: &mut Hand, ok: &dyn Fn(&App) -> bool| {
            let begun = Instant::now();
            while !ok(app) {
                assert!(begun.elapsed() < Duration::from_secs(20), "it took too long: {:?}", app.dialog.is_some());
                std::thread::sleep(Duration::from_millis(10));
                hand.frame(app, Event::PointerGone);
            }
        };
        let page = |app: &App| app.edit_app.as_ref().map(|e| (e.app.inside.clone(), e.app.portable, e.app.args.clone())).unwrap_or_default();

        app.open_app(book::App::default(), true);
        app.picked(super::super::Ask::Installer, zip.clone());
        assert!(app.edit_app.as_ref().unwrap().reading);
        until(&mut app, &mut hand, &|a| !a.edit_app.as_ref().unwrap().reading);
        assert_eq!(page(&app), ("My Tool\\tool.exe".into(), true, String::new()));
        hand.wait(&mut app);
        // "Change", then the second file, which is an installer.
        hand.click(&mut app, 896.0, TOP_ROW + 48.0);
        assert_eq!(app.view, View::Inside);
        hand.wait(&mut app);
        hand.click(&mut app, 500.0, 110.0);
        assert_eq!(app.view, View::EditApp);
        until(&mut app, &mut hand, &|a| !a.edit_app.as_ref().unwrap().reading);
        assert_eq!(page(&app), ("My Tool\\extra\\setup.exe".into(), false, "/S".into()));
        app.look_inside(Some("My Tool\\tool.exe".into()));
        until(&mut app, &mut hand, &|a| !a.edit_app.as_ref().unwrap().reading);
        let name = app.edit_app.as_ref().unwrap().app.name.clone();
        app.save_app(false);
        until(&mut app, &mut hand, &|a| a.view == View::Apps && !a.book.apps.is_empty());
        let saved = app.book.apps[0].clone();
        assert!(saved.portable && saved.file == "My Tool.zip" && saved.name == name && saved.files.len() == 1);
        assert!(saved.ico(&app.folders).exists() && app.folders.app(&saved.id).join("My Tool.zip").exists());
        let (loaded, trouble) = book::Book::load(&app.folders);
        assert!(trouble.is_none() && loaded.apps[0] == saved);

        // Editing it later finds the other file again.
        app.open_app(saved, false);
        until(&mut app, &mut hand, &|a| a.edit_app.as_ref().unwrap().programs.len() == 2);
        // One that holds nothing to run leaves the page as it was.
        crate::zips::tests::make(&zip, &[("readme.txt", b"hello")]);
        app.picked(super::super::Ask::Installer, zip);
        until(&mut app, &mut hand, &|a| a.dialog.is_some());
        let _ = std::fs::remove_dir_all(base);
    }

    /// The middle of the first row of the edit page.
    const TOP_ROW: f32 = 120.0;

    #[test]
    fn installers_are_updated_from_their_links() {
        use crate::demo::web::{self, Reply};
        let (mut app, mut hand, base) = long_app("links");
        app.book.apps.clear();
        let until = |app: &mut App, hand: &mut Hand, ok: &dyn Fn(&App) -> bool| {
            let begun = Instant::now();
            while !ok(app) {
                assert!(begun.elapsed() < Duration::from_secs(20), "it took too long: {:?}", app.dialog.is_some());
                std::thread::sleep(Duration::from_millis(5));
                hand.frame(app, Event::PointerGone);
            }
        };
        let publish = |repo: &str, tag: &str, files: &[(&str, &[u8])], speed: u64| {
            let list = files.iter().map(|(name, body)| {
                web::put(&format!("/files/{repo}/{tag}/{name}"), Reply { speed, ..Reply::new(200, body) });
                format!(r#"{{"name":"{name}","size":{},"browser_download_url":"{}/files/{repo}/{tag}/{name}"}}"#, body.len(), web::base())
            });
            let text = format!(r#"{{"tag_name":"{tag}","assets":[{}]}}"#, list.collect::<Vec<_>>().join(","));
            web::put(&format!("/api/repos/pm-demo/{repo}/releases/latest"), Reply::new(200, text.as_bytes()));
        };
        let stored = |app: &App, i: usize| std::fs::read(app.folders.app(&app.book.apps[i].id).join(&app.book.apps[i].file)).unwrap();
        // "Download" or "Update", beside the link.
        let button = (918.0, 214.0);

        // A new app from a project with two files that fit.
        publish("ui-one", "v1.0", &[("One-1.0-setup.exe", b"MZ Nullsoft.NSIS one point zero"), ("One-1.0-portable.zip", b"PK\x03\x04 not this one")], 0);
        app.open_app(book::App::default(), true);
        hand.wait(&mut app);
        hand.click(&mut app, button.0, button.1);
        assert!(app.edit_app.as_ref().unwrap().step.is_none(), "without a link there's nothing to download");
        hand.click(&mut app, 300.0, button.1);
        hand.frame(&mut app, Event::Text("github.com/pm-demo/ui-one".into()));
        hand.click(&mut app, button.0, button.1);
        until(&mut app, &mut hand, &|a| a.view == View::Download);
        hand.wait(&mut app);
        hand.click(&mut app, 200.0, 110.0);
        until(&mut app, &mut hand, &|a| a.edit_app.as_ref().is_some_and(|e| e.source.is_some() && e.app.kind == Kind::Nsis));
        let edit = app.edit_app.as_ref().unwrap();
        assert_eq!((edit.app.name.as_str(), edit.version(), edit.app.args.as_str()), ("ui-one", "1.0", "/S"));
        assert!(app.book.apps.is_empty() && app.folders.work.exists());
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!(app.view, View::Apps, "nobody has to watch it being copied");
        until(&mut app, &mut hand, &|a| !a.book.apps.is_empty());
        assert!(app.toasts.shows("ui-one added") && app.edit_app.is_none());
        let saved = &app.book.apps[0];
        assert_eq!((saved.version.as_str(), saved.link.as_str(), saved.file.as_str()), ("1.0", "github.com/pm-demo/ui-one", "One-1.0-setup.exe"));
        assert!(!app.folders.work.exists(), "the download is gone from this PC");

        // Later there's a newer one. What was typed on the page is still there after the update.
        app.open_app(app.book.apps[0].clone(), false);
        hand.wait(&mut app);
        hand.click(&mut app, button.0, button.1);
        until(&mut app, &mut hand, &|a| a.edit_app.as_ref().unwrap().step.is_none());
        assert!(app.toasts.shows("1.0 is already the newest"));
        publish("ui-one", "v1.1", &[("One-1.1-setup.exe", b"MZ Nullsoft.NSIS one point one"), ("One-1.1-portable.zip", b"PK\x03\x04 not this one")], 0);
        app.edit_app.as_mut().unwrap().app.name = "My name".into();
        hand.click(&mut app, button.0, button.1);
        until(&mut app, &mut hand, &|a| a.edit_app.as_ref().unwrap().step.is_none());
        assert!(app.toasts.shows("ui-one updated to 1.1") && app.queue.is_none(), "nothing gets installed");
        assert_eq!((stored(&app, 0), app.edit_app.as_ref().unwrap().app.name.as_str()), (b"MZ Nullsoft.NSIS one point one".to_vec(), "My name"));
        assert_eq!(book::Book::load(&app.folders).0.apps[0].file, "One-1.1-setup.exe");
        looked(&mut app, &mut hand);
        assert!(!app.edit_app.as_ref().unwrap().folder.differs(), "the update is on the list already");
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.book.apps[0].name == "My name" && app.book.apps[0].version == "1.1");

        // All of them at once: one newer, one that's gone, one that's cancelled halfway.
        let first = app.book.apps[0].clone();
        for (id, repo) in [("gone", "ui-gone"), ("slow", "ui-slow")] {
            app.book.apps.push(book::App { id: id.into(), name: id.into(), link: format!("github.com/pm-demo/{repo}"), ..first.clone() });
            std::fs::create_dir_all(app.folders.app(id)).unwrap();
            std::fs::copy(app.folders.app(&first.id).join(&first.file), app.folders.app(id).join(&first.file)).unwrap();
        }
        publish("ui-one", "v1.2", &[("One-1.2-setup.exe", b"MZ Nullsoft.NSIS one point two")], 0);
        publish("ui-slow", "v2", &[("One-2.0-setup.exe", &[b"MZ Nullsoft.NSIS".to_vec(), vec![0; 40 << 20]].concat())], 2);
        app.open_updates();
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        until(&mut app, &mut hand, &|a| a.updates.as_ref().unwrap().rows.iter().any(|(_, r)| matches!(r, Row::Going(Step::Loading(got, _)) if *got > 1 << 20)));
        assert!(app.working());
        hand.click(&mut app, BACK.0, BACK.1);
        assert!(app.view == View::Maintenance && app.working(), "it goes on without its page");

        // Anything else that takes time has to wait, but the list can be edited.
        app.install(vec![Job::App(app.book.apps[0].clone())]);
        assert!(app.toasts.shows("Wait until the apps are updated") && app.queue.is_none() && app.held.is_none());
        app.open_app(app.book.apps[2].clone(), false);
        (app.edit_app.as_mut().unwrap().app.name, app.toasts) = ("Slow one".into(), Default::default());
        hand.wait(&mut app);
        hand.click(&mut app, button.0, button.1);
        assert!(app.toasts.shows("Wait until the apps are updated") && app.edit_app.as_ref().unwrap().step.is_none());
        looked(&mut app, &mut hand);
        hand.click(&mut app, 892.0, ABOVE);
        assert_eq!((app.view, app.book.apps[2].name.as_str()), (View::Apps, "Slow one"));
        // The line at the bottom opens the page again, and its arrow leads back to the list.
        hand.wait(&mut app);
        hand.click(&mut app, STRIP.0, STRIP.1);
        assert!(app.view == View::Updates && app.working());
        hand.click(&mut app, BACK.0, BACK.1);
        assert_eq!(app.view, View::Apps);
        hand.wait(&mut app);
        hand.click(&mut app, STRIP.0, STRIP.1);
        hand.wait(&mut app);
        hand.click(&mut app, 108.0, FOOT);
        assert!(!app.working());
        let rows: Vec<&str> = app.updates.as_ref().unwrap().rows.iter().map(|(_, r)| match r { Row::New => "new", Row::Failed(t) => t.what.as_str(), Row::Idle => "idle", _ => "?" }).collect();
        assert_eq!(rows, ["new", "No such project on GitHub", "idle"]);
        assert_eq!([0, 1, 2].map(|i| app.book.apps[i].version.clone()), ["1.2", "1.1", "1.1"]);
        assert_eq!((stored(&app, 0), stored(&app, 2)), (b"MZ Nullsoft.NSIS one point two".to_vec(), b"MZ Nullsoft.NSIS one point one".to_vec()));
        let begun = Instant::now();
        while app.folders.work.exists() {
            assert!(begun.elapsed() < Duration::from_secs(10), "a cancelled download leaves nothing behind");
            std::thread::sleep(Duration::from_millis(20));
        }

        // Closing in the middle of one waits for it to clean up.
        app.update_linked(Some("slow".into()));
        until(&mut app, &mut hand, &|a| a.folders.work.exists());
        app.close();
        assert!(app.dialog.is_some() && !app.quit);
        hand.answer(&mut app, 595.0);
        assert!(app.quit && !app.fetching());
        let _ = std::fs::remove_dir_all(base);
    }

    /// Runs the app until something from another thread has arrived. If it never does, the line that
    /// waited for it is in the message.
    #[track_caller]
    fn until(app: &mut App, hand: &mut Hand, ok: &dyn Fn(&App) -> bool) {
        let begun = Instant::now();
        while !ok(app) {
            let run = || app.queue.as_ref().map(|q| q.run.lock().unwrap().items.iter().map(|i| i.state.clone()).collect::<Vec<_>>());
            assert!(begun.elapsed() < Duration::from_secs(40), "it took too long: {:?}, {:?}, {:?}", app.view, app.held.is_some(), run());
            std::thread::sleep(Duration::from_millis(5));
            hand.frame(app, Event::PointerGone);
        }
    }

    /// Runs the app until its edit page knows what's in the folder.
    fn looked(app: &mut App, hand: &mut Hand) {
        hand.frame(app, Event::PointerGone);
        until(app, hand, &|a| a.edit_app.as_ref().is_some_and(|e| e.watch.since.is_none() && e.watch.done.is_some()));
        hand.wait(app);
    }

    #[test]
    fn files_changed_by_hand_are_taken_in_by_save() {
        let (mut app, mut hand, base) = long_app("by hand");
        app.book.apps.truncate(1);
        let text = "MZ Nullsoft.NSIS one";
        let saved = book::App { file: "setup.exe".into(), kind: Kind::Nsis, args: "/S".into(), silent: true, files: vec![Record { path: "setup.exe".into(), size: text.len() as u64, sha256: hash_text(text) }], ..app.book.apps[0].clone() };
        app.book.apps[0] = saved.clone();
        let dir = app.folders.app(&saved.id);
        let (save, cancel, test, browse) = (892.0, 630.0, 369.0, (784.0, TOP_ROW));

        // A folder that's gone is made again, or there would be nothing to open.
        app.open_app(saved.clone(), false);
        looked(&mut app, &mut hand);
        assert!(app.edit_app.as_ref().unwrap().folder.text() == "setup.exe is gone");
        hand.click(&mut app, browse.0, browse.1);
        assert!(dir.is_dir());
        app.edit_app.as_mut().unwrap().app.name = "Typed".into();
        hand.click(&mut app, save, FOOT);
        assert!(app.view == View::EditApp && app.book.apps[0] == saved, "there's no installer to save");

        // It's noticed that it's back as soon as someone comes back to the window.
        std::fs::write(dir.join("setup.exe"), text).unwrap();
        let back = |app: &mut App, hand: &mut Hand| {
            hand.frame(app, Event::WindowFocused(true));
            looked(app, hand);
        };
        back(&mut app, &mut hand);
        assert!(!app.edit_app.as_ref().unwrap().folder.differs());
        app.edit_app.as_mut().unwrap().app.name = saved.name.clone();
        hand.wait(&mut app);
        hand.click(&mut app, save, FOOT);
        assert_eq!(app.view, View::EditApp, "nothing is different");

        std::fs::write(dir.join("setup.exe"), "MZ Nullsoft.NSIS another one").unwrap();
        std::fs::write(dir.join("extra.txt"), "new").unwrap();
        back(&mut app, &mut hand);
        assert_eq!(app.edit_app.as_ref().unwrap().folder.text(), "Added extra.txt. Changed setup.exe");
        assert_eq!(app.works()[0].said, format!("{} isn't saved yet", saved.name));
        hand.click(&mut app, test, FOOT);
        assert!(app.queue.is_none() && app.view == View::EditApp, "a test doesn't take them in");
        hand.click(&mut app, cancel, FOOT);
        assert!(app.view == View::Apps && app.book.apps[0] == saved, "neither does Cancel");

        // They're still there the next time, without anyone coming back.
        app.open_app(saved.clone(), false);
        looked(&mut app, &mut hand);
        hand.click(&mut app, save, FOOT);
        assert_eq!(app.view, View::Apps);
        let now = app.book.apps[0].clone();
        assert!(now.files.len() == 2 && now.args == "/S" && tasks::check(&app.book, &app.folders, &mut |_| {}).is_empty());
        assert_eq!(book::Book::load(&app.folders).0.apps, [now.clone()]);

        // One with the same size only shows once a run or the file check stumbled over it.
        std::fs::write(dir.join("extra.txt"), "old").unwrap();
        app.open_app(now.clone(), false);
        looked(&mut app, &mut hand);
        assert!(!app.edit_app.as_ref().unwrap().folder.differs());
        app.edit_app = None;
        let found = tasks::check(&app.book, &app.folders, &mut |_| {});
        app.tx.send(super::super::Msg::Result(found)).unwrap();
        app.go(View::Maintenance);
        hand.wait(&mut app);
        app.open_app(now, false);
        looked(&mut app, &mut hand);
        assert_eq!(app.edit_app.as_ref().unwrap().folder.text(), "Changed extra.txt");

        // Another installer that's picked takes the place of all of it.
        let other = base.join("other.exe");
        std::fs::write(&other, "MZ Nullsoft.NSIS other").unwrap();
        app.picked(super::super::Ask::Installer, other);
        until(&mut app, &mut hand, &|a| !a.edit_app.as_ref().unwrap().reading);
        assert!(!app.edit_app.as_ref().unwrap().folder.differs());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn save_waits_for_a_change() {
        let (mut app, mut hand, base) = long_app("grey save");
        std::fs::create_dir_all(base.join("drive")).unwrap();
        let save = 892.0;
        let mut press = |app: &mut App| {
            hand.wait(app);
            hand.click(app, save, FOOT);
            app.view
        };
        app.book.apps[0].files[0].size = 5;
        stock(&app.folders, &app.book.apps[0]);
        app.open_app(app.book.apps[0].clone(), false);
        assert_eq!(press(&mut app), View::EditApp);
        app.edit_app = None;

        let commands = app.book.commands.clone();
        app.open_command(commands[0].clone(), false);
        assert_eq!(press(&mut app), View::EditCommand);
        app.edit_command.as_mut().unwrap().command.script += " ";
        assert_eq!(press(&mut app), View::Commands);
        assert!(app.book.commands[0].script.ends_with(' ') && app.book.commands[0].intact());
        // One that was changed outside the app won't run until it's saved again.
        app.book.commands[1].script += "typed elsewhere";
        app.open_command(app.book.commands[1].clone(), false);
        assert_eq!(press(&mut app), View::Commands);
        assert!(app.book.commands[1].intact());

        app.book.shop = shop();
        app.open_shop();
        assert_eq!(press(&mut app), View::EditShop);
        app.edit_shop.as_mut().unwrap().shop.phone = "01800-000000".into();
        assert_eq!(press(&mut app), View::Maintenance);

        app.book.bookmarks = marks();
        app.open_bookmarks();
        assert_eq!(press(&mut app), View::Bookmarks);
        app.edit_bookmarks.as_mut().unwrap().rows.push(Bookmark::default());
        assert!(press(&mut app) == View::Bookmarks && !app.unsaved_bookmarks(), "an empty row is nothing to save");
        app.edit_bookmarks.as_mut().unwrap().on = false;
        // A drive that can't be written to leaves it there to press again.
        let list = base.join("drive\\apps.toml");
        let _ = std::fs::remove_file(&list);
        std::fs::create_dir_all(list.join("in the way")).unwrap();
        assert!(press(&mut app) == View::Bookmarks && app.unsaved_bookmarks());
        app.troubles.clear();
        app.dialog = None;
        std::fs::remove_dir_all(&list).unwrap();
        assert_eq!(press(&mut app), View::Maintenance);
        assert!(app.book.settings.no_bookmarks && app.book.bookmarks == marks());
        let _ = std::fs::remove_dir_all(base);
    }

    /// The PC gets its bookmarks and the shop's details first, and then the window goes.
    #[test]
    fn closing_in_the_middle_of_a_run_ends_it_first() {
        let (mut app, mut hand, base) = long_app("close run");
        let key = format!("Software\\PM Installer Test close-{}", std::process::id());
        let _clean = queue::tests::Clean(base, key.clone());
        let places = queue::tests::pretend_pc(&_clean.0, &key);
        let text = "@echo off\r\nping -n 60 127.0.0.1 >nul";
        let record = Record { path: "setup.bat".into(), size: text.len() as u64, sha256: hash_text(text) };
        let slow = book::App { id: "slow".into(), name: "Slow".into(), file: "setup.bat".into(), kind: Kind::Nsis, silent: true, pin: true, files: vec![record], ..book::App::default() };
        std::fs::create_dir_all(app.folders.app("slow")).unwrap();
        std::fs::write(app.folders.app("slow").join("setup.bat"), text).unwrap();
        app.queue = Some(Queue::start(vec![Job::App(slow)], app.folders.clone(), queue::tests::setup(&app.folders, places.clone()), || {}));
        (app.settled, app.view) = (false, View::Run);
        until(&mut app, &mut hand, &|a| matches!(a.queue.as_ref().unwrap().run.lock().unwrap().items[0].state, State::Running(_)));

        app.close();
        assert!(app.dialog.is_some() && !app.quit);
        hand.answer(&mut app, 404.0);
        assert!(app.busy() && !app.ending && !app.queue.as_ref().unwrap().skipping(), "Keep going keeps going");
        app.close();
        hand.answer(&mut app, 595.0);
        until(&mut app, &mut hand, &|a| a.quit);
        assert!(!app.busy() && app.settled && places.used());
        let steps: Vec<_> = app.queue.as_ref().unwrap().run.lock().unwrap().steps.iter().map(|s| (s.which, s.how)).collect();
        assert_eq!(steps[1..], [(Which::Shop, How::Done), (Which::Pins, How::Skipped)]);

        // Someone who asks a second time doesn't want to wait for that.
        app.quit = false;
        app.queue.as_ref().unwrap().run.lock().unwrap().over = false;
        app.close();
        assert!(app.ending && app.dialog.is_none() && !app.quit, "only the steps are left, so there's nothing to ask");
        app.close();
        assert!(app.quit);
    }

    #[test]
    fn ready_made_apps_are_ticked_and_added() {
        use crate::demo::web::{self, Reply};
        let (mut app, mut hand, base) = long_app("starters");
        app.book.apps.clear();
        app.icon_side = 32;
        web::put("/ui-starters/one.exe", Reply { headers: "Content-Disposition: attachment; filename=\"One-2.1-setup.exe\"\r\n".into(), ..Reply::new(200, b"MZ Nullsoft.NSIS one") });
        let starter = |name: &str, file: &str| Starter { name: name.into(), link: format!("{}/ui-starters/{file}", web::base()), file: file.into(), args: "/S /own".into(), listed_as: format!("{name} listed") };
        app.starters = vec![starter("One", "one.exe"), starter("Two", "two.exe"), starter("Three", "three.exe")];
        // "Add app" is the only button of an empty list.
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!(app.view, View::Starters);
        until(&mut app, &mut hand, &|a| a.icons.len() > 2);
        hand.wait(&mut app);
        let (one, two) = ((200.0, 122.0), (500.0, 122.0));
        let (add, by_hand) = (892.0, 108.0);
        hand.click(&mut app, add, FOOT);
        assert!(!app.working(), "nothing is ticked");
        for (x, y) in [one, two] {
            hand.click(&mut app, x, y);
        }
        assert_eq!(app.shelf.as_ref().unwrap().ticked.len(), 2);

        // The list on GitHub has grown in the meantime. What was ticked stays so.
        let mut more = app.starters.clone();
        more.push(starter("Four", "four.exe"));
        app.restock(more);
        assert_eq!((app.shelf.as_ref().unwrap().ticked.len(), app.shelf.as_ref().unwrap().apps.len()), (2, 4));
        hand.wait(&mut app);
        hand.click(&mut app, add, FOOT);
        until(&mut app, &mut hand, &|a| !a.working());
        // The second one's file isn't there, so the page stays open with it still ticked.
        assert_eq!((app.view, app.book.apps.len()), (View::Starters, 1));
        let shelf = app.shelf.as_ref().unwrap();
        assert!(matches!(shelf.apps[1].1, Row::Failed(_)) && shelf.ticked.iter().eq(["two"]));
        let saved = app.book.apps[0].clone();
        assert_eq!((saved.name.as_str(), saved.args.as_str(), saved.listed_as.as_str(), saved.file.as_str(), saved.silent), ("One", "/S /own", "One listed", "One-2.1-setup.exe", true));
        assert_eq!(std::fs::read(app.folders.app("one").join(&saved.file)).unwrap(), b"MZ Nullsoft.NSIS one");
        assert_eq!(book::Book::load(&app.folders).0.apps, [saved]);

        // It's there now. The one that was added is gone from here, so this is the first.
        web::put("/ui-starters/two.exe", Reply::new(200, b"MZ Nullsoft.NSIS two"));
        hand.wait(&mut app);
        for ticked in [0, 1] {
            hand.click(&mut app, one.0, one.1);
            assert_eq!(app.shelf.as_ref().unwrap().ticked.iter().filter(|id| *id == "two").count(), ticked);
        }
        hand.click(&mut app, add, FOOT);
        until(&mut app, &mut hand, &|a| a.view == View::Apps);
        assert!(app.toasts.shows("Two added") && app.book.apps.len() == 2 && app.shelf.is_none());
        hand.wait(&mut app);

        // One of its own can still be added by hand.
        app.open_starters();
        hand.wait(&mut app);
        hand.click(&mut app, by_hand, FOOT);
        assert!(app.view == View::EditApp && app.edit_app.as_ref().unwrap().new);

        // With all of them on the list that's the only thing left to do.
        app.edit_app = None;
        app.go(View::Apps);
        app.starters.truncate(2);
        app.open_starters();
        hand.wait(&mut app);
        hand.click(&mut app, one.0, one.1);
        assert!(app.shelf.as_ref().unwrap().ticked.is_empty());
        hand.click(&mut app, add, FOOT);
        assert!(app.view == View::EditApp && app.edit_app.as_ref().unwrap().new && app.shelf.is_none());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn bookmarks_are_typed_imported_and_saved() {
        let (mut app, mut hand, base) = long_app("bookmarks page");
        std::fs::create_dir_all(base.join("drive")).unwrap();
        let list = base.join("drive\\bookmarks.html");
        app.open_bookmarks();
        hand.wait(&mut app);
        let (save, cancel, add, line) = (892.0, 630.0, 369.0, 198.0);
        // The cursor is in the new row already.
        hand.click(&mut app, add, FOOT);
        hand.wait(&mut app);
        hand.frame(&mut app, Event::Text("My shop".into()));
        hand.click(&mut app, save, FOOT);
        hand.wait(&mut app);
        assert!(app.view == View::Bookmarks && app.dialog.is_some(), "a name needs an address");
        app.dialog = None;
        hand.wait(&mut app);
        hand.click(&mut app, 450.0, line);
        hand.frame(&mut app, Event::Text("shop.example".into()));

        let file = base.join("export.html");
        std::fs::write(&file, crate::bookmarks::html(&marks())).unwrap();
        app.picked(super::super::Ask::Bookmarks, file.clone());
        assert!(app.toasts.shows("6 bookmarks imported"));
        app.picked(super::super::Ask::Bookmarks, file.clone());
        assert!(app.toasts.shows("They're all here already"));
        std::fs::write(&file, "<p>Hello").unwrap();
        app.picked(super::super::Ask::Bookmarks, file);
        hand.wait(&mut app);
        assert!(app.dialog.is_some());
        app.dialog = None;
        // The switch, and the cross beside the second row.
        hand.click(&mut app, 935.0, 116.0);
        hand.click(&mut app, 958.0, line + 48.0);
        hand.click(&mut app, save, FOOT);
        assert_eq!(app.view, View::Maintenance);
        let (saved, trouble) = book::Book::load(&app.folders);
        let names: Vec<&str> = saved.bookmarks.iter().map(|b| b.name.as_str()).collect();
        assert!(trouble.is_none() && saved.settings.no_bookmarks && names.len() == 6 && names[..2] == ["My shop", "Gmail"], "{names:?}");
        assert_eq!(crate::bookmarks::read_file(&std::fs::read(&list).unwrap()).len(), 6);

        // Cancel changes nothing, and an empty list takes the file with it.
        app.open_bookmarks();
        app.edit_bookmarks.as_mut().unwrap().rows.clear();
        hand.wait(&mut app);
        hand.click(&mut app, cancel, FOOT);
        assert!(app.view == View::Maintenance && app.book.bookmarks.len() == 6 && list.exists());
        app.open_bookmarks();
        app.edit_bookmarks.as_mut().unwrap().rows.clear();
        hand.wait(&mut app);
        hand.click(&mut app, save, FOOT);
        assert!(app.book.bookmarks.is_empty() && !list.exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn one_click_does_everything() {
        let _alone = queue::tests::LIST.lock().unwrap_or_else(|e| e.into_inner());
        let (mut app, mut hand, base) = long_app("one click");
        let pc = std::env::temp_dir().join("pm installer pretend pc");
        let _ = std::fs::remove_dir_all(&pc);
        let text = "MZ not a real one";
        let record = Record { path: "tool.exe".into(), size: text.len() as u64, sha256: hash_text(text) };
        let one = book::App { id: "chrome".into(), name: "Chrome".into(), file: "tool.exe".into(), portable: true, pin: true, files: vec![record], ..book::App::default() };
        std::fs::create_dir_all(app.folders.app("chrome")).unwrap();
        std::fs::write(app.folders.app("chrome").join("tool.exe"), text).unwrap();
        (app.book.apps, app.book.bookmarks) = (vec![one], marks());
        // The switch for wallpapers starts off, and the others on.
        app.book.websites = websites();
        let picture = base.join("Hills.jpg");
        std::fs::write(&picture, "hills").unwrap();
        app.book.wallpapers = crate::walls::keep(&[Pair { pictures: [Some(picture), None], ..Pair::default() }], &[], &app.folders).unwrap();
        app.ticked = ["a:chrome".to_owned()].into();
        // It would be excluded, but that fails. The run goes ahead anyway, without a question.
        app.guard = Some(guard::Status { active: vec!["Windows Defender".into()], defender: true, excluded: false, trouble: None });
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.held.is_some() && app.dialog.is_none());
        until(&mut app, &mut hand, &|a| a.settled && a.queue.is_some());
        let steps = |app: &App| app.queue.as_ref().unwrap().run.lock().unwrap().steps.iter().map(|s| (s.which, s.how)).collect::<Vec<_>>();
        let first = steps(&app);
        assert!(app.dialog.is_none() && app.held.is_none() && app.troubles.is_empty());

        // With everything scanned nobody asks Windows Defender for anything.
        app.queue = None;
        app.view = View::Apps;
        (app.book.settings.scan, app.book.settings.wallpapers) = (true, true);
        app.book.shop.paused = true;
        app.ticked = ["a:chrome".to_owned()].into();
        app.session = Default::default();
        std::fs::remove_file(pc.join("taskbar.txt")).unwrap();
        std::fs::write(pc.join("taskbar.busy"), "").unwrap();
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.held.is_none());
        until(&mut app, &mut hand, &|a| a.settled && a.queue.is_some());
        let second = steps(&app);
        assert_eq!(app.opened_row, Some(5), "what failed is open");

        // Its own button does only that step again.
        hand.wait(&mut app);
        hand.click(&mut app, 784.0, 122.0);
        until(&mut app, &mut hand, &|a| !a.busy());
        let third = steps(&app);
        let wall = std::fs::read_to_string(pc.join("wallpaper.txt")).and_then(std::fs::read_to_string).unwrap_or_default();
        let good = app.queue.as_ref().unwrap().run.lock().unwrap().good();
        for key in [crate::shop::Places::here().list, "Software\\PM Installer demo PC".into()] {
            let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(key);
        }
        let _ = std::fs::remove_dir_all(&pc);
        let _ = std::fs::remove_dir_all(base);
        let done = |all: &[Which]| all.iter().map(|w| (*w, How::Done)).collect::<Vec<_>>();
        assert_eq!((first[0], &first[1..]), ((Which::Defender, How::Failed), &done(&[Which::Bookmarks, Which::Websites, Which::Clock, Which::Icons, Which::Pins])[..]));
        // The icons are there from the first run.
        assert_eq!(second, [(Which::Bookmarks, How::Done), (Which::Clock, How::Done), (Which::Icons, How::Skipped), (Which::Wallpaper, How::Done), (Which::Pins, How::Failed)]);
        assert_eq!((third[4], good, wall.as_str()), ((Which::Pins, How::Done), 1, "hills"));
    }

    #[test]
    fn apps_are_removed_and_switches_flipped() {
        let (mut app, mut hand, base) = long_app("clean up");
        let key = format!("Software\\PM Installer Test clean up-{}", std::process::id());
        let _clean = crate::queue::tests::Clean(base.clone(), key.clone());
        let pc = base.join("this pc");
        let names = |all: &[&str]| all.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        bloat::Pretend { user: names(&["Microsoft.WindowsStore", "Microsoft.BingNews", "Microsoft.SkypeApp", "Microsoft.Todos"]), ..Default::default() }.write(&pc).unwrap();
        let mut places = crate::shop::Places::pretend(&pc, &format!("{key} shop"));
        places.list = format!("{key}\\list");
        speed::furnish(&places).unwrap();
        app.cleanup.places = places.clone();
        app.go(View::Commands);
        hand.wait(&mut app);
        hand.click(&mut app, 500.0, 166.0);
        assert!(app.view == View::Cleanup && app.ticked.is_empty());
        until(&mut app, &mut hand, &|a| a.cleanup.list.is_some());
        hand.wait(&mut app);
        assert!(app.cleanup.picked.is_empty(), "nothing is ticked by itself");
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.dialog.is_none(), "nothing to remove yet");

        // News, Skype and To Do, side by side under their heading.
        let (tiles, all) = (148.0, (925.0, 102.0));
        hand.click(&mut app, all.0, all.1);
        assert_eq!(app.cleanup.picked.len(), 3);
        hand.click(&mut app, all.0, all.1);
        assert!(app.cleanup.picked.is_empty());
        hand.click(&mut app, 200.0, tiles);
        hand.click(&mut app, 500.0, tiles);
        hand.click(&mut app, 892.0, FOOT);
        assert_eq!(app.removal_question().0, "Remove 2 apps?");
        hand.answer(&mut app, 404.0);
        assert!(app.cleanup.job.is_none(), "Cancel leaves everything");
        // Something else that's going on comes first.
        app.check = Check::Running(1);
        hand.click(&mut app, 892.0, FOOT - 32.0);
        assert!(app.dialog.is_none() && app.toasts.shows("Wait until the file check is over"));
        app.check = Check::Never;
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        hand.answer(&mut app, 595.0);
        until(&mut app, &mut hand, &|a| a.toasts.shows("2 apps removed"));
        until(&mut app, &mut hand, &|a| a.cleanup.list.as_ref().is_some_and(|l| l.iter().map(|b| b.name.as_str()).eq(["To Do"])));
        assert_eq!(bloat::Pretend::read(&pc).user, ["Microsoft.WindowsStore", "Microsoft.Todos"]);

        // The switches, on a PC that needs no advice.
        (app.pc.memory_gb, app.pc.disk) = (16.0, Disk::Ssd);
        hand.click(&mut app, 925.0, 50.0);
        assert!(app.cleanup.speed);
        hand.wait(&mut app);
        let now = |a: &App| a.cleanup.state.clone().unwrap();
        assert_eq!((now(&app).effects, now(&app).hibernation), (Some(false), Some(false)));
        hand.click(&mut app, 200.0, 154.0);
        hand.click(&mut app, 940.0, 154.0);
        until(&mut app, &mut hand, &|a| !a.switching());
        assert_eq!(app.cleanup.state, Some(speed::look(&places)));
        assert_eq!((now(&app).effects, now(&app).clean_up, now(&app).hibernation), (Some(true), Some(false), Some(true)));
        assert!(places.used());
        hand.click(&mut app, 200.0, 154.0);
        hand.click(&mut app, 940.0, 154.0);
        until(&mut app, &mut hand, &|a| !a.switching());
        assert!(now(&app).effects == Some(false) && !places.used());
        hand.press(&mut app, Key::Escape);
        assert_eq!(app.view, View::Commands);
    }

    /// A window's worth of app with a pretend laptop under it.
    fn on_a_laptop(name: &str) -> (App, Hand, PathBuf) {
        let (mut app, hand, base) = long_app(name);
        std::fs::create_dir_all(base.join("drive")).unwrap();
        let pc = base.join("pc");
        drivers::Pretend { slow: 0, ..demo::troubled() }.write(&pc).unwrap();
        app.checkup.here = Here(Some(pc));
        (app, hand, base)
    }

    /// Where a part's tile is on the list.
    fn place(part: Part) -> (f32, f32) {
        let i = check::ALL.iter().position(|p| *p == part).unwrap();
        (120.0 + 318.0 * (i % 3) as f32, 122.0 + 70.0 * (i / 3) as f32)
    }

    #[test]
    fn parts_are_tested_and_fixed() {
        let (mut app, mut hand, base) = on_a_laptop("parts");
        app.go(View::Parts);
        hand.wait(&mut app);
        let said = |app: &App, part: Part| app.checkup.results.get(&part).map(|o| (o.verdict, o.said.clone(), o.fixed));
        // "Test" in the tile, without leaving the list.
        let (x, y) = place(Part::Bluetooth);
        hand.click(&mut app, x + 153.0, y);
        assert!(app.view == View::Parts);
        until(&mut app, &mut hand, &|a| a.checkup.results.contains_key(&Part::Bluetooth));
        assert_eq!(said(&app, Part::Bluetooth), Some((check::Verdict::Bad, "Turned off".into(), None)));
        // "Fix" goes to its steps, and stops at the one that helps.
        hand.wait(&mut app);
        hand.click(&mut app, x + 194.0, y);
        assert!(app.view == View::Part && app.checkup.mending);
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        until(&mut app, &mut hand, &|a| a.toasts.shows("It works now"));
        assert_eq!(app.checkup.results[&Part::Bluetooth].fixed, Some("Turn on Bluetooth"));
        assert_eq!((app.checkup.went.len(), app.checkup.chain.is_none()), (1, true));

        // One that wasn't tested yet is tested first. What deletes something asks.
        app.open_part(Part::Update, true);
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        until(&mut app, &mut hand, &|a| a.dialog.is_some());
        assert!(matches!(app.dialog, Some(Dialog::Step(Part::Update, 1))));
        hand.answer(&mut app, 404.0);
        assert!(app.checkup.chain.is_none() && app.checkup.results[&Part::Update].verdict == check::Verdict::Bad);
        // The same step on its own, and this time it may.
        hand.wait(&mut app);
        hand.click(&mut app, 945.0, 192.0);
        hand.answer(&mut app, 595.0);
        until(&mut app, &mut hand, &|a| a.toasts.shows("It works now") && a.checkup.results[&Part::Update].fixed == Some("Reset Windows Update"));

        // All of it is on the drive.
        let name = |a: &App| std::fs::read_dir(a.folders.logs()).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().contains(logs::CHECKUP)).map(|e| e.path());
        until(&mut app, &mut hand, &|a| name(a).and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| t.contains("Turn on Bluetooth") && t.contains("Reset Windows Update")));
        assert_eq!(std::fs::read_dir(app.folders.logs()).unwrap().count(), 1, "one report for all of it");
        hand.press(&mut app, Key::Escape);
        assert_eq!(app.view, View::Parts);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_report_has_what_was_found_last() {
        let (mut app, _, base) = on_a_laptop("report");
        for round in 0..20 {
            // Many at once, so that some of them get to the drive in another order.
            for turn in 1..=40 {
                app.note(Part::Bluetooth, check::Outcome::good(format!("Found {round}, {turn}.")));
            }
            let begun = Instant::now();
            while !app.saved() {
                assert!(begun.elapsed() < Duration::from_secs(20), "it was never saved");
                std::thread::yield_now();
            }
            let report = std::fs::read_dir(app.folders.logs()).unwrap().next().unwrap().unwrap().path();
            let text = std::fs::read_to_string(report).unwrap();
            assert!(text.contains(&format!("Found {round}, 40.")), "{text}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_round_goes_through_every_part() {
        let (mut app, mut hand, base) = on_a_laptop("round");
        app.go(View::Parts);
        hand.wait(&mut app);
        // Those that only look at this PC, and the long ones, would keep this test for minutes.
        app.checkup.queue = check::ORDER.into_iter().filter(|p| ![Part::Disk, Part::Memory, Part::Speed].contains(p)).collect();
        let wanted = app.checkup.queue.len();
        app.test_part(Part::Drivers);
        until(&mut app, &mut hand, &|a| a.checkup.results.len() == wanted && a.checkup.job.is_none() && a.checkup.queue.is_empty());
        assert!(app.view == View::Parts && app.dialog.is_none(), "nobody has to do anything");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn drivers_are_found_online() {
        let (mut app, mut hand, base) = on_a_laptop("drivers part");
        app.go(View::Parts);
        hand.wait(&mut app);
        let (x, y) = place(Part::Drivers);
        hand.click(&mut app, x, y);
        assert_eq!((app.view, app.checkup.open), (View::Part, Part::Drivers));
        until(&mut app, &mut hand, &|a| a.drivers.found.is_some() && !a.drivers.looking);
        assert_eq!(app.drivers.found.as_ref().unwrap().missing.len(), 6);
        // Something else that's going on comes first.
        app.check = Check::Running(1);
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, ABOVE);
        assert!(app.drivers.job.is_none() && app.toasts.shows("Wait until the file check is over"));
        app.check = Check::Never;
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        until(&mut app, &mut hand, &|a| a.toasts.shows("3 drivers installed") && !a.drivers.looking);
        assert_eq!(app.drivers.found.as_ref().unwrap().missing.len(), 3);
        assert!(app.checkup.results[&Part::Drivers].verdict == check::Verdict::Bad);
        app.dialog = None;
        app.troubles.clear();
        hand.press(&mut app, Key::Escape);
        assert_eq!(app.view, View::Parts);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_low_battery_is_asked_about() {
        let (mut app, mut hand, base) = on_a_laptop("low battery");
        let pc = app.checkup.here.0.clone().unwrap();
        let mut now = drivers::Pretend::read(&pc);
        now.power = Some(crate::power::Cell { full: 40_000, holds: 8_000, draining: true, ..Default::default() });
        now.write(&pc).unwrap();
        let jobs = vec![Job::App(app.book.apps[0].clone())];
        app.install(jobs.clone());
        assert!(matches!(app.dialog, Some(Dialog::LowBattery(20, _))) && app.queue.is_none());
        hand.answer(&mut app, 404.0);
        assert!(app.queue.is_none() && app.held.is_none());
        now.power.as_mut().unwrap().plugged = true;
        now.write(&pc).unwrap();
        app.install(jobs);
        assert!(app.dialog.is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_flash_drive_is_synced() {
        let (mut app, mut hand, base) = long_app("sync page");
        let theirs = book::Folders { root: base.join("flash"), work: base.join("work") };
        // Two small apps, on both sides.
        app.book.apps.truncate(2);
        for (i, a) in app.book.apps.iter_mut().enumerate() {
            let text = format!("installer {i}");
            for f in [&app.folders, &theirs] {
                std::fs::create_dir_all(f.app(&a.id)).unwrap();
                std::fs::write(f.app(&a.id).join(&a.file), &text).unwrap();
            }
            a.files = vec![Record { path: a.file.clone(), size: text.len() as u64, sha256: hash_text(&text) }];
        }
        for f in [&app.folders, &theirs] {
            app.book.save(f).unwrap();
        }
        const SYNC: (f32, f32) = (902.0, 130.0);
        let ready = |a: &App| a.plan().is_some();
        app.sync.found = Some(sync::Found::at(&app.folders.root, theirs.root.clone()));
        app.go(View::Maintenance);
        hand.wait(&mut app);
        hand.click(&mut app, SYNC.0, SYNC.1);
        assert_eq!(app.view, View::Sync);
        until(&mut app, &mut hand, &ready);
        assert!(app.plan().unwrap().empty(), "both are the same, and that's written down");
        hand.press(&mut app, Key::Escape);
        assert_eq!(app.view, View::Maintenance);
        hand.wait(&mut app);
        assert!(!ready(&app));

        // Something that isn't saved could be changed by it.
        app.open_shop();
        app.edit_shop.as_mut().unwrap().shop.phone = "1".into();
        app.go(View::Maintenance);
        hand.wait(&mut app);
        hand.click(&mut app, SYNC.0, SYNC.1);
        assert!(app.view == View::Maintenance && app.toasts.shows("Save or cancel the shop details first"));
        app.edit_shop = None;

        let command = |book: &mut book::Book, script: &str| (book.commands[0].script, book.commands[0].sha256) = (script.into(), hash_text(script));
        let mut there = app.book.clone();
        command(&mut there, "dir theirs");
        there.shop.phone = "2".into();
        there.apps.remove(1);
        there.save(&theirs).unwrap();
        std::fs::remove_dir_all(theirs.app("app-2")).unwrap();
        std::fs::write(theirs.logs().join("LAPTOP 2026-12-01 10-00-00.txt"), "text").unwrap();
        command(&mut app.book, "dir ours");
        app.save();
        app.ticked.extend(["a:app-1".to_owned(), "a:app-2".to_owned()]);
        hand.wait(&mut app);
        hand.click(&mut app, SYNC.0, SYNC.1);
        until(&mut app, &mut hand, &ready);
        assert_eq!(app.plan().unwrap().items.len(), 3);

        // It waits for an answer about the command that both changed.
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert!(ready(&app) && !app.syncing());
        hand.click(&mut app, 251.0, 196.0);
        assert!(app.plan().unwrap().decided());
        hand.click(&mut app, 113.0, 196.0);
        hand.click(&mut app, 251.0, 196.0);
        hand.click(&mut app, 892.0, FOOT);
        until(&mut app, &mut hand, &|a| a.view == View::Maintenance);
        assert!(app.toasts.shows("Both sides are the same now") && app.dialog.is_none());
        assert_eq!((app.book.commands[0].script.as_str(), app.book.shop.phone.as_str(), app.book.apps.len()), ("dir theirs", "2", 1));
        assert!(!app.folders.app("app-2").exists() && app.ticked.iter().eq(["a:app-1"]));
        until(&mut app, &mut hand, &|a| a.logs.len() == 2);
        assert_eq!(app.logs.iter().filter(|e| !e.run()).count(), 1, "the sync has one of its own");
        assert_eq!(app.sync.found.as_ref().unwrap().last, Some(crate::win::now().0));

        // The drive is pulled out while its page is open.
        hand.wait(&mut app);
        hand.click(&mut app, SYNC.0, SYNC.1);
        until(&mut app, &mut hand, &ready);
        app.drives_found(Vec::new());
        assert!(app.view == View::Maintenance && app.toasts.shows("The flash drive was unplugged"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_plugged_drive_says_whats_waiting() {
        use super::super::sync::Waiting;
        let (mut app, mut hand, base) = long_app("sync notice");
        let theirs = book::Folders { root: base.join("flash"), work: base.join("work") };
        app.book.apps.clear();
        for f in [&app.folders, &theirs] {
            std::fs::create_dir_all(f.apps()).unwrap();
            app.book.save(f).unwrap();
        }
        let found = sync::Found::at(&app.folders.root, theirs.root.clone());
        let known = |a: &App| a.sync.waiting != Waiting::Unknown;
        app.drives_found(vec![found.clone()]);
        until(&mut app, &mut hand, &known);
        assert!(app.sync.waiting == Waiting::Nothing && app.sync_notice().is_none(), "nothing to do, so it stays quiet");
        // What's saved here counts as soon as another page opens.
        app.book.shop.phone = "1".into();
        app.save();
        app.go(View::Commands);
        until(&mut app, &mut hand, &|a| a.sync_notice().is_some());
        assert!(app.sync_notice().unwrap().ends_with("isn't synced: 1 change"), "{:?}", app.sync_notice());
        assert!(!theirs.root.join("sync.toml").exists() && !app.folders.root.join("sync.toml").exists(), "it only looked");
        // The two pages that say it themselves don't have it.
        app.go(View::Maintenance);
        assert!(app.sync_notice().is_none());
        app.go(View::Apps);
        hand.wait(&mut app);
        hand.click(&mut app, STRIP.0, STRIP.1);
        assert_eq!(app.view, View::Sync);
        until(&mut app, &mut hand, &|a| a.plan().is_some());
        hand.press(&mut app, Key::Escape);
        // A second drive has its own answer, and the picked one stays until it's gone.
        let other = book::Folders { root: base.join("second"), work: base.join("work") };
        std::fs::create_dir_all(other.apps()).unwrap();
        app.book.save(&other).unwrap();
        let second = sync::Found::at(&app.folders.root, other.root.clone());
        app.drives_found(vec![second.clone(), found]);
        assert_eq!((app.sync.all.len(), app.sync.found.as_ref().unwrap().root.clone()), (2, theirs.root.clone()));
        app.drives_found(vec![second]);
        until(&mut app, &mut hand, &known);
        assert!(app.sync.found.as_ref().unwrap().root == other.root && app.sync.waiting == Waiting::Nothing);
        app.drives_found(Vec::new());
        assert!(app.sync.found.is_none() && app.sync_notice().is_none());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn logs_are_shown_and_old_ones_deleted() {
        let (mut app, mut hand, base) = long_app("logs page");
        let today = logs::day(&crate::win::now().0).unwrap();
        std::fs::create_dir_all(app.folders.logs()).unwrap();
        for ago in [0, 5, 40, 80] {
            let date = logs::date(today - ago);
            std::fs::write(app.folders.logs().join(format!("PC-{ago} {date} 10-00-00.txt")), format!("PC-{ago}, {date} 10:00:00\r\n\r\nChrome: ok, 0:41\r\n")).unwrap();
        }
        let until = |app: &mut App, hand: &mut Hand, ok: &dyn Fn(&App) -> bool| {
            let begun = Instant::now();
            while !ok(app) {
                assert!(begun.elapsed() < Duration::from_secs(20), "it took too long");
                std::thread::sleep(Duration::from_millis(10));
                hand.frame(app, Event::PointerGone);
            }
        };
        app.open_logs();
        until(&mut app, &mut hand, &|a| a.logs.len() == 4 && a.logs[0].count.is_some_and(|c| c.ok == 1));
        hand.wait(&mut app);
        hand.click(&mut app, 200.0, 110.0);
        assert_eq!(app.view, View::Log);
        until(&mut app, &mut hand, &|a| a.log.as_ref().is_some_and(|(e, t)| e.pc == "PC-0" && t.is_some()));
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.toasts.shows("Copied"));
        hand.press(&mut app, Key::Escape);
        assert_eq!(app.view, View::Logs);

        // Thirty days, unless another number is typed.
        let left = |app: &App| std::fs::read_dir(app.folders.logs()).unwrap().count();
        let delete = 108.0;
        hand.click(&mut app, delete, FOOT);
        assert!(matches!(&app.dialog, Some(Dialog::DeleteLogs(which, before)) if which.len() == 2 && *before == crate::when::day_first(&logs::date(today - 30))));
        hand.answer(&mut app, 404.0);
        assert_eq!(left(&app), 4, "Cancel deletes nothing");
        hand.click(&mut app, 516.0, FOOT);
        hand.press(&mut app, Key::End);
        for event in [Event::Key { key: Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }, Event::Text("x4".into())] {
            hand.frame(&mut app, event);
        }
        hand.wait(&mut app);
        assert_eq!(app.log_days, "34");
        app.log_days = "60".into();
        hand.click(&mut app, delete, FOOT);
        hand.answer(&mut app, 595.0);
        until(&mut app, &mut hand, &|a| !a.deleting_logs && a.logs.len() == 3);
        assert_eq!(left(&app), 3);
        app.log_days.clear();
        hand.wait(&mut app);
        hand.click(&mut app, delete, FOOT);
        assert!(app.dialog.is_none(), "no number, nothing to delete");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_run_goes_on_without_its_page() {
        let (mut app, mut hand, base) = long_app("leave run");
        std::fs::create_dir_all(base.join("drive")).unwrap();
        let items = [0, 1].map(|i| Item { state: State::Running(Instant::now()), ..Item::new(Job::App(app.book.apps[i].clone())) }).into();
        app.queue = Some(Queue::pretend(Run { items, started: Some(Instant::now()), ..Run::default() }));
        app.settled = false;
        app.go(View::Commands);
        app.over(View::Run);
        hand.wait(&mut app);
        hand.click(&mut app, BACK.0, BACK.1);
        assert!(app.view == View::Commands && app.busy(), "it leads to where it was opened from");

        // Nothing else starts, and nothing is deleted under it.
        app.ticked = ["a:app-7".to_owned()].into();
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, ABOVE);
        assert!(app.toasts.shows("Wait until the installs are over") && app.view == View::Commands);
        app.toasts = Default::default();
        app.open_app(app.book.apps[0].clone(), false);
        hand.wait(&mut app);
        hand.click(&mut app, 108.0, ABOVE);
        assert!(app.toasts.shows("Wait until the installs are over") && app.dialog.is_none());

        // It ends while something is being typed. That stays, and so does what the run found out.
        app.edit_app.as_mut().unwrap().app.name = "Typed".into();
        {
            let mut run = app.queue.as_ref().unwrap().run.lock().unwrap();
            run.items.iter_mut().for_each(|i| i.state = State::Done { took: Duration::from_secs(9), sure: true, restart: false });
            run.learned = vec![("app-1".into(), "Listed".into())];
            run.over = true;
        }
        hand.wait(&mut app);
        let edit = &app.edit_app.as_ref().unwrap().app;
        assert_eq!((app.view, edit.name.as_str(), edit.listed_as.as_str()), (View::EditApp, "Typed", "Listed"));
        assert!(edit.usual > 0 && edit.usual == app.book.apps[0].usual);

        // Its result waits to be looked at, and what was typed is still there after that.
        hand.click(&mut app, STRIP.0, STRIP.1);
        assert_eq!(app.view, View::Run);
        hand.wait(&mut app);
        // "OK", with the line for the edit page under it.
        hand.click(&mut app, 892.0, ABOVE);
        assert!(app.queue.is_none() && app.view == View::EditApp && app.edit_app.as_ref().unwrap().app.name == "Typed");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn what_was_typed_outlasts_other_pages() {
        let (mut app, mut hand, base) = long_app("typed");
        std::fs::create_dir_all(base.join("drive")).unwrap();
        let items = vec![Item { state: State::Running(Instant::now()), ..Item::new(Job::App(app.book.apps[0].clone())) }];
        app.queue = Some(Queue::pretend(Run { items, started: Some(Instant::now()), ..Run::default() }));
        app.settled = false;
        app.go(View::Maintenance);
        app.open_shop();
        app.edit_shop.as_mut().unwrap().shop.name = "Typed shop".into();
        hand.wait(&mut app);
        // To the run, from there to another page, and all the way back.
        hand.click(&mut app, STRIP.0, STRIP.1);
        assert_eq!((app.view, app.works()[1].said.as_str()), (View::Run, "The shop details aren't saved yet"));
        app.over(View::Updates);
        app.over(View::Run);
        assert_eq!(app.below, [View::EditShop], "it doesn't go around in circles");
        hand.wait(&mut app);
        hand.press(&mut app, Key::Escape);
        assert_eq!((app.view, app.edit_shop.as_ref().unwrap().shop.name.as_str(), app.below.len()), (View::EditShop, "Typed shop", 0));

        // The same through the menu. What's switched there in the meantime counts.
        app.go(View::Maintenance);
        app.book.shop.paused = true;
        app.open_shop();
        assert!(app.edit_shop.as_ref().unwrap().shop.name == "Typed shop" && app.save_details());
        assert!(app.book.shop.paused && app.book.shop.name == "Typed shop" && !app.unsaved_shop());

        app.open_bookmarks();
        app.edit_bookmarks.as_mut().unwrap().rows = marks();
        app.go(View::Maintenance);
        app.open_bookmarks();
        assert_eq!(app.edit_bookmarks.as_ref().unwrap().rows, marks());
        app.edit_bookmarks = None;

        // Only one command at a time can have its page.
        let commands = sample(&app.folders).commands;
        app.book.commands = commands.clone();
        app.go(View::Commands);
        app.edit_command = Some(EditCommand { command: book::Command { script: "typed".into(), ..commands[0].clone() }, new: false, preset: String::new() });
        app.go(View::Commands);
        hand.wait(&mut app);
        assert_eq!(app.works()[1].said, format!("{} isn't saved yet", commands[0].name));
        app.open_command(commands[1].clone(), false);
        assert!(app.toasts.shows(&format!("Save or cancel {} first", commands[0].name)) && app.view == View::Commands);
        app.open_command(commands[0].clone(), false);
        assert!(app.view == View::EditCommand && app.edit_command.as_ref().unwrap().command.script == "typed");
        app.edit_command.as_mut().unwrap().command = commands[0].clone();
        app.open_command(commands[1].clone(), false);
        assert_eq!(app.edit_command.as_ref().unwrap().command, commands[1]);

        // The page with ready-made apps stays when another app has to be saved first.
        app.open_app(app.book.apps[0].clone(), false);
        app.edit_app.as_mut().unwrap().app.name = "Typed".into();
        app.open_starters();
        hand.wait(&mut app);
        hand.click(&mut app, 108.0, ABOVE);
        assert!(app.toasts.shows("Save or cancel Typed first") && app.view == View::Starters && app.shelf.is_some());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn what_needs_a_look_waits_for_it() {
        let (mut app, mut hand, base) = long_app("a look");
        let problem = Problem { name: "One".into(), file: None, trouble: tasks::changed_command() };
        app.check = Check::Running(3);
        app.go(View::Apps);
        app.tx.send(super::super::Msg::Result(vec![problem.clone(), problem])).unwrap();
        hand.wait(&mut app);
        assert_eq!(app.works()[0].said, "File check: 2 problems");
        assert!(!app.toasts.shows("File check: 2 problems") && !app.wait(), "said once, and nothing has to wait for it");
        hand.click(&mut app, STRIP.0, STRIP.1);
        assert_eq!((app.view, app.works().len()), (View::Maintenance, 0));

        // A round with a failure is still there later, with the links there are by then.
        let ids: Vec<String> = app.book.apps[..3].iter().map(|a| a.id.clone()).collect();
        app.book.apps.iter_mut().for_each(|a| a.link.clear());
        app.book.apps[1].link = "example.com/one.exe".into();
        app.book.apps[2].link = "example.com/two.exe".into();
        let failed = || Row::Failed(Trouble::new("It failed", "", ""));
        app.updates = Some(super::super::links::Updates { rows: vec![(ids[0].clone(), failed()), (ids[1].clone(), failed())], round: (2, 2), stop: Default::default() });
        app.open_updates();
        let rows: Vec<(&str, bool)> = app.updates.as_ref().unwrap().rows.iter().map(|(id, r)| (id.as_str(), r.failed())).collect();
        assert_eq!(rows, [(ids[1].as_str(), true), (ids[2].as_str(), false)]);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_long_run_stays_with_what_is_going_on() {
        let (mut app, mut hand, base) = long_app("long run");
        let items = app.book.apps.iter().map(|a| Item::new(Job::App(book::App { kind: Kind::Nsis, ..a.clone() }))).collect();
        app.queue = Some(Queue::pretend(Run { items, started: Some(Instant::now()), ..Run::default() }));
        app.settled = false;
        app.view = View::Run;
        let set = |app: &App, i: usize, state: State| app.queue.as_ref().unwrap().run.lock().unwrap().items[i].state = state;
        let done = || State::Done { took: Duration::from_secs(4), sure: true, restart: false };
        let (button, middle, first) = (902.0, 341.0, 122.0);

        for row in [80, 81] {
            (0..row).for_each(|i| set(&app, i, done()));
            set(&app, row, State::Running(Instant::now()));
            hand.wait(&mut app);
            hand.click(&mut app, button, middle);
            assert!(app.queue.as_ref().unwrap().run.lock().unwrap().items[row].cancelling(), "row {row} is in the middle");
        }

        // When it's over, the one that failed is on top with its details open.
        {
            let mut run = app.queue.as_ref().unwrap().run.lock().unwrap();
            run.items.iter_mut().for_each(|i| i.state = done());
            (run.items[90].state, run.items[90].trouble) = (State::Failed, Some(exit_code(Kind::Nsis, 1).fact("Exit code", 1)));
            run.over = true;
        }
        hand.wait(&mut app);
        assert_eq!(app.opened_row, Some(90));
        hand.click(&mut app, button, first);
        assert_eq!(app.opened_row, None, "its button is at the top of the page");
        hand.click(&mut app, BACK.0, BACK.1);
        assert!(app.queue.is_none() && app.view != View::Run);
        let _ = std::fs::remove_dir_all(base);
    }
}
