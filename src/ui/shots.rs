//! Development only: draws every screen with sample data, without a window, and saves pictures.

use super::{App, Check, Dialog, EditApp, EditCommand, EditShop, LOGO, Update, View};
use crate::{
    Painter, book,
    files::{Record, hash_text},
    guard,
    installer::Kind,
    logs,
    queue::{Item, Job, Queue, Run, State},
    shop::{Card, Logo, Shop},
    tasks::{self, Problem},
    trouble::{Trouble, exit_code},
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
        files: vec![Record { path: "setup.exe".into(), size: mb << 20, sha256: String::new() }],
        ..book::App::default()
    };
    let command = |name: &str, script: &str| book::Command { id: book::new_id(name, [].into_iter()), name: name.into(), script: script.into(), presets: vec![], sha256: hash_text(script), usual: 0 };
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
    }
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
    let real = crate::screen::scale(w as u32, h as u32, scale);
    let ctx = Context::default();
    ctx.options_mut(|o| o.zoom_factor = real / scale);
    let mut app = App::new(&ctx, folders.clone());
    app.book = sample(folders);
    app.guard = Some(guard::Status { active: vec!["Windows Defender".into()], defender: true, excluded: false, trouble: None });
    app.installed = vec!["VLC media player".into()];
    app.icon_side = (super::kit::ICON * scale).round() as usize;
    for a in &app.book.apps {
        // Icons of programs on this PC, or a letter.
        let file = crate::demo::icon_file(&a.id);
        let icon = file.and_then(|f| crate::icons::read(&f, app.icon_side, &std::env::temp_dir()));
        app.icons.insert(a.id.clone(), icon.map(|i| ctx.load_texture("icon", i, egui::TextureOptions::LINEAR)));
    }
    set(&mut app);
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
            let output = if matches!(output, "1603" | "changed" | "unsure") { "" } else { output };
            Item { state, output: output.into(), trouble, ..Item::new(job) }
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
    shoot(dir, "12-exclude-dialog", normal, 1.0, None, f, |a| {
        tick(a, &home);
        a.dialog = Some(Dialog::Exclude(vec![]));
    });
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
        e.storing = Some(0.43);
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
        let one = |day: i64| logs::Entry { file: PathBuf::new(), pc: "PC".into(), when: format!("{} 14:05", logs::date(day)), day, count: None };
        a.logs = (0..38).map(|i| one(20_810 - i)).collect();
        a.view = View::Maintenance;
    });
    let edit_shop = |a: &mut App, shop: Shop, logo: bool| {
        let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("branding\\ico\\pm-installer-app.ico");
        let icon = if logo { crate::icons::read(&picture, a.icon_side, &std::env::temp_dir()) } else { None };
        a.icons.insert(LOGO.into(), icon.map(|i| a.ctx.load_texture("logo", i, egui::TextureOptions::LINEAR)));
        a.edit_shop = Some(EditShop { shop, logo: None, here: false, busy: false });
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
    shoot(dir, "44-specs", normal, 1.0, None, f, specs);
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
            logs::Entry { file: PathBuf::from(format!("E:\\logs\\{i}.txt")), pc: names[i as usize % 4].into(), when: format!("{} 14:{:02}", logs::date(day), 59 - i), day, count: Some(count) }
        }).collect();
        a.logs[4].pc = logs::CRASH.into();
        a.logs[4].count = Some(logs::Count::default());
        a.view = View::Logs;
    };
    shoot(dir, "56-logs", normal, 1.0, Some(Pos2::new(200.0, 120.0)), f, some_logs);
    shoot(dir, "57-logs-empty", normal, 1.0, None, f, |a| a.view = View::Logs);
    shoot(dir, "58-logs-delete", normal, 1.0, None, f, |a| {
        some_logs(a);
        a.dialog = Some(Dialog::DeleteLogs(vec![PathBuf::new(); 24], "2026-11-23".into()));
    });
    let log = "DESKTOP-4F7KQ2, 2026-12-23 14:59:07\n\nGoogle Chrome: ok, 0:41\n7-Zip: ok, 0:06\nAdobe Acrobat Reader: FAILED\n    The installer failed\n    Why: It ran into a serious error, which Windows calls 1603. Usually an older version is in the way or the PC needs a restart first.\n    Fix: Restart the PC and try again.\n    Exit code: 1603\nShop details: left on this PC\n";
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
}

#[cfg(test)]
mod tests {
    use super::*;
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
    /// "Select all", behind the two presets of the app list or alone above the commands.
    const ALL: [(f32, f32); 2] = [(573.0, 104.0), (500.0, 104.0)];

    #[test]
    fn long_lists_can_be_reached_to_the_end() {
        let (mut app, mut hand, _) = long_app("long list");
        let tick = |app: &App| app.ticked.iter().cloned().collect::<Vec<_>>();
        hand.wait(&mut app);
        hand.press(&mut app, Key::End);
        hand.click(&mut app, LAST.0, LAST.1);
        assert_eq!(tick(&app), ["a:app-119"]);

        // Editing an app and coming back doesn't lose the place.
        app.edit_app = Some(EditApp::new(app.book.apps[118].clone(), false));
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
        assert_eq!(tick(&app), ["a:app-119"]);
        hand.press(&mut app, Key::PageUp);
        hand.click(&mut app, LAST.0, LAST.1);
        assert!(!app.ticked.contains("a:app-117") && app.ticked.len() == 2, "a page further up: {:?}", app.ticked);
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
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.toasts.shows("Copied"));
        hand.click(&mut app, 108.0, FOOT);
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
        let (save, cancel) = (892.0, 108.0);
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
        hand.click(&mut app, 700.0, 110.0);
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
        hand.click(&mut app, 892.0, FOOT);
        assert!(matches!(&app.dialog, Some(Dialog::DeleteLogs(which, _)) if which.len() == 2));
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
        hand.click(&mut app, 892.0, FOOT);
        hand.answer(&mut app, 595.0);
        until(&mut app, &mut hand, &|a| !a.deleting_logs && a.logs.len() == 3);
        assert_eq!(left(&app), 3);
        app.log_days.clear();
        hand.wait(&mut app);
        hand.click(&mut app, 892.0, FOOT);
        assert!(app.dialog.is_none(), "no number, nothing to delete");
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
        let _ = std::fs::remove_dir_all(base);
    }
}
