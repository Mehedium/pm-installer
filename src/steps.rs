//! What a run does besides installing: the bookmarks, what the shop leaves behind, what's put right
//! about Windows, and the taskbar, each on its own. One that fails says why, and never changes how
//! an install went.

use crate::{
    book::{App, Folders},
    bookmarks::{self, Bookmark, Browser},
    setup,
    shop::{Card, Places},
    sites::{self, Site},
    taskbar,
    trouble::Trouble,
    walls::Wall,
};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    Defender,
    Bookmarks,
    Shop,
    Websites,
    Clock,
    Icons,
    Wallpaper,
    Pins,
}

impl Which {
    pub fn name(self) -> &'static str {
        match self {
            Which::Defender => "Windows Defender",
            Which::Bookmarks => "Bookmarks",
            Which::Shop => "Shop details",
            Which::Websites => "Desktop websites",
            Which::Clock => "Time zone and clock",
            Which::Icons => "Desktop icons",
            Which::Wallpaper => "Wallpaper",
            Which::Pins => "Taskbar pins",
        }
    }

    pub fn doing(self) -> &'static str {
        match self {
            Which::Defender => "",
            Which::Bookmarks => "Adding them",
            Which::Shop => "Leaving them on this PC",
            Which::Websites => "Adding their shortcuts",
            Which::Clock => "Setting them",
            Which::Icons => "Showing them",
            Which::Wallpaper => "Setting it",
            Which::Pins => "Pinning the apps",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Waiting,
    Working,
    Done,
    Skipped,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub which: Which,
    pub how: How,
    /// What came of it.
    pub said: String,
    /// Why it didn't work out, and what to do about it. `what` is in `said`.
    pub trouble: Option<Trouble>,
    /// Trying again could end differently.
    pub again: bool,
    /// It failed before this try.
    pub retried: bool,
}

impl Step {
    pub fn new(which: Which) -> Step {
        Step { which, how: How::Waiting, said: String::new(), trouble: None, again: false, retried: false }
    }

    pub fn over(&self) -> bool {
        matches!(self.how, How::Done | How::Skipped | How::Failed)
    }

    /// Whether it has a row in its run. Nobody waits for what isn't about an app, so that only gets
    /// one when something went wrong with it.
    pub fn shown(&self) -> bool {
        matches!(self.which, Which::Defender | Which::Pins) || self.how == How::Failed || self.retried
    }

    fn ended(self, how: How, said: impl Into<String>, trouble: Option<Trouble>, again: bool) -> Step {
        Step { how, said: said.into(), trouble, again, ..self }
    }

    pub fn failed(self, trouble: Trouble) -> Step {
        // The exclusion is asked for again by the next install anyway.
        let again = self.which != Which::Defender;
        self.ended(How::Failed, trouble.what.clone(), Some(trouble), again)
    }

    pub fn cancelled(self) -> Step {
        self.ended(How::Skipped, "Cancelled before it started", None, true)
    }

    fn came(self, result: Result<Came, Trouble>) -> Step {
        match result {
            Ok(Came { done, said }) => self.ended(if done { How::Done } else { How::Skipped }, said, None, false),
            Err(why) => self.failed(why),
        }
    }

    fn nothing_installed(self) -> Step {
        self.ended(How::Skipped, "No app was installed", None, false)
    }

    /// Lines for the log. None of them looks like the result of an install.
    pub fn log(&self) -> Vec<String> {
        let word = match self.how {
            How::Failed => "not done",
            How::Skipped => "skipped",
            _ => "done",
        };
        let mut lines = vec![format!("{}: {word}. {}", self.which.name(), self.said)];
        if let Some(trouble) = &self.trouble {
            let rest = Trouble { what: String::new(), ..trouble.clone() }.text();
            lines.extend(rest.lines().map(|l| format!("    {l}")));
        }
        lines
    }
}

/// What came of a step that didn't fail.
#[derive(Debug)]
pub struct Came {
    /// It changed something.
    pub done: bool,
    pub said: String,
}

impl Came {
    pub fn done(said: impl Into<String>) -> Came {
        Came { done: true, said: said.into() }
    }

    /// There was nothing to do.
    pub fn left(said: impl Into<String>) -> Came {
        Came { done: false, said: said.into() }
    }
}

/// What PM Installer did on this PC since it was opened.
#[derive(Default)]
pub struct Session {
    /// Apps it installed, as they are on the list.
    pub installed: Vec<App>,
    /// The ids of those it pinned.
    pinned: Vec<String>,
    /// Browsers that were here before it came and only take bookmarks by hand.
    others: Option<Vec<String>>,
}

/// What a run needs to know for its steps.
#[derive(Clone, Default)]
pub struct Extras {
    /// Empty when nobody gets any.
    pub bookmarks: Vec<Bookmark>,
    pub card: Option<Card>,
    /// Those with a shortcut on the desktop.
    pub sites: Vec<Site>,
    /// The time zone and the clock are put right.
    pub clock: bool,
    /// This PC and Recycle Bin are shown on the desktop.
    pub icons: bool,
    pub wall: Option<Arc<Wall>>,
    /// Every app's id in the order of the list. Empty when nothing gets pinned.
    pub order: Vec<String>,
    /// Why Windows Defender still scans the installer folders.
    pub no_guard: Option<Trouble>,
    pub session: Arc<Mutex<Session>>,
}

impl Extras {
    /// The steps of a run with these apps.
    pub fn plan(&self, apps: &[&App]) -> Vec<Step> {
        if apps.is_empty() {
            return Vec::new();
        }
        let mut all: Vec<Step> = self.no_guard.iter().map(|t| Step::new(Which::Defender).failed(t.clone())).collect();
        let pins = !self.order.is_empty() && apps.iter().any(|a| a.pin);
        let wanted = [
            (Which::Bookmarks, !self.bookmarks.is_empty()),
            (Which::Shop, self.card.is_some()),
            (Which::Websites, !self.sites.is_empty()),
            (Which::Clock, self.clock),
            (Which::Icons, self.icons),
            (Which::Wallpaper, self.wall.is_some()),
            (Which::Pins, pins),
        ];
        for (which, wanted) in wanted {
            if wanted {
                all.push(Step::new(which));
            }
        }
        all
    }

    /// Before anything is installed.
    pub fn look(&self, places: &Places) {
        // The drive may be gone by the time it's needed. If this fails, its step says so.
        _ = self.wall.as_ref().map(|wall| wall.read());
        if !self.bookmarks.is_empty() {
            self.session.lock().unwrap().others.get_or_insert_with(|| bookmarks::others(places));
        }
    }

    /// Apps that were just installed.
    pub fn note(&self, apps: &[App]) {
        let installed = &mut self.session.lock().unwrap().installed;
        for app in apps {
            installed.retain(|a| a.id != app.id);
            installed.push(app.clone());
        }
    }

    /// Does one step after a run that installed `apps`. If it was `cut_short` by someone, the PC
    /// gets everything that isn't about them even without any.
    pub fn go(&self, step: Step, apps: &[App], cut_short: bool, folders: &Folders, places: &Places) -> Step {
        match step.which {
            Which::Defender => step,
            Which::Pins => self.pin(step, apps, folders, places),
            _ if apps.is_empty() && !cut_short => step.nothing_installed(),
            Which::Bookmarks => self.bookmark(step, apps, folders, places),
            Which::Shop => match &self.card {
                Some(card) => match card.put(places) {
                    Ok(()) => step.ended(How::Done, "Left on this PC", None, false),
                    Err(why) => step.failed(Trouble { what: "They couldn't be left on this PC".into(), ..why }),
                },
                None => step,
            },
            Which::Websites => step.came(sites::leave(&self.sites, places).map(|()| Came::done(format!("{} on the desktop", self.sites.len())))),
            Which::Clock => step.came(setup::clock(places)),
            Which::Icons => step.came(setup::icons(places)),
            Which::Wallpaper => match &self.wall {
                Some(wall) => step.came(wall.put(places)),
                None => step,
            },
        }
    }

    fn pin(&self, step: Step, apps: &[App], folders: &Folders, places: &Places) -> Step {
        let mut session = self.session.lock().unwrap();
        let place = |app: &App| self.order.iter().position(|id| *id == app.id);
        let mut wanted: Vec<App> = session.installed.iter().filter(|a| a.pin).cloned().collect();
        wanted.sort_by_key(place);
        if !apps.iter().any(|a| a.pin) {
            return step.ended(How::Skipped, "No app to pin was installed", None, false);
        }
        match taskbar::arrange(&wanted, &mut session.pinned, places, &folders.work) {
            Ok(said) => step.ended(How::Done, said, None, false),
            Err(why) => step.failed(why),
        }
    }

    /// Every browser on this PC gets them, whether this run brought it or not.
    fn bookmark(&self, step: Step, apps: &[App], folders: &Folders, places: &Places) -> Step {
        let file = folders.root.join(bookmarks::FILE);
        let (mut done, mut taken, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for browser in Browser::here(apps, places) {
            match bookmarks::put(browser, &self.bookmarks, places, &folders.work) {
                Ok(true) => done.push(browser.name()),
                Ok(false) => taken.push(browser),
                Err(why) => failed.push((browser.name(), why)),
            }
        }
        if !failed.is_empty() {
            let (_, first) = failed.remove(0);
            let rest: Vec<&str> = failed.iter().map(|(name, _)| *name).collect();
            return step.failed(first.path("Bookmarks", &file).fact("Added to", listed(&done)).fact("Also not added to", listed(&rest)));
        }
        let before = self.session.lock().unwrap().others.clone().unwrap_or_default();
        let others: Vec<String> = bookmarks::others(places).into_iter().filter(|name| !before.contains(name)).collect();

        let mut said = Vec::new();
        if !done.is_empty() {
            said.push(format!("{} added to {}", self.bookmarks.len(), listed(&done)));
        }
        if !taken.is_empty() {
            let names: Vec<&str> = taken.iter().map(|b| b.name()).collect();
            said.push(format!("{} already {} {}", listed(&names), if names.len() == 1 { "has" } else { "have" }, if done.is_empty() { "bookmarks" } else { "some" }));
        }
        if !others.is_empty() {
            said.push(format!("{} only {} them by hand", listed(&others), if others.len() == 1 { "takes" } else { "take" }));
        }
        if said.is_empty() {
            return step.ended(How::Skipped, "There's no browser on this PC", None, false);
        }
        let by_hand = others.first().map(|name| bookmarks::by_hand_in(name)).or(taken.first().map(|b| b.by_hand()));
        let trouble = by_hand.map(|how| Trouble::new("", "", how).path("Bookmarks", &file));
        step.ended(if done.is_empty() { How::Skipped } else { How::Done }, said.join(". "), trouble, false)
    }
}

/// `A, B and C`.
pub fn listed(names: &[impl AsRef<str>]) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match names.as_slice() {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => names.concat(),
    }
}

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;
    use crate::{logs, shop::Shop};
    use std::{fs, path::Path};

    #[test]
    fn each_step_speaks_for_itself() {
        let base = std::env::temp_dir().join(format!("pm installer steps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let folders = Folders { root: base.join("drive"), work: base.join("pc\\PM Installer\\work") };
        let key = format!("Software\\PM Installer Test steps-{}", std::process::id());
        let places = Places::pretend(&base.join("pc"), &key);
        let app = |name: &str, pin: bool| App { id: name.to_lowercase(), name: name.into(), pin, ..App::default() };
        let (chrome, zip) = (app("Chrome", true), app("Zip", false));
        let extras = Extras {
            bookmarks: vec![Bookmark { name: "A".into(), address: "https://a.example/".into(), folder: String::new() }],
            card: Some(Card::new(&Shop { name: "A shop".into(), ..Shop::default() }, &folders)),
            order: vec!["zip".into(), "chrome".into()],
            ..Extras::default()
        };
        let which = |apps: &[&App], extras: &Extras| extras.plan(apps).iter().map(|s| s.which).collect::<Vec<_>>();
        assert_eq!(which(&[&zip, &chrome], &extras), [Which::Bookmarks, Which::Shop, Which::Pins]);
        assert_eq!(which(&[&zip], &Extras { no_guard: Some(Trouble::new("No", "", "")), ..extras.clone() }), [Which::Defender, Which::Bookmarks, Which::Shop]);
        assert_eq!((which(&[], &extras), which(&[&zip, &chrome], &Extras::default())), (vec![], vec![]));

        extras.look(&places);
        let go = |which: Which, apps: &[App]| extras.go(Step::new(which), apps, false, &folders, &places);
        // Nothing of it makes sense when every install failed.
        for which in [Which::Bookmarks, Which::Shop, Which::Websites, Which::Clock, Which::Icons, Which::Pins] {
            let step = go(which, &[]);
            assert!(step.how == How::Skipped && !step.said.is_empty() && !step.again, "{step:?}");
        }
        // When someone cancelled them it does, except for the pins.
        fs::create_dir_all(base.join("pc\\Program Files\\Brave")).unwrap();
        let cut = |which: Which| extras.go(Step::new(which), &[], true, &folders, &places);
        assert_eq!((cut(Which::Bookmarks).said.as_str(), cut(Which::Shop).how, places.used(), cut(Which::Pins).how), ("1 added to Brave", How::Done, true, How::Skipped));
        fs::remove_dir_all(base.join("pc\\Program Files\\Brave")).unwrap();
        places.clear().unwrap();
        assert!(!places.used());
        extras.note(&[chrome.clone(), zip.clone()]);
        let all = [zip.clone(), chrome.clone()];
        assert_eq!(go(Which::Bookmarks, &all).said, "1 added to Chrome");
        assert_eq!((go(Which::Shop, &all).how, places.used()), (How::Done, true));
        let pins = go(Which::Pins, &all);
        assert!(pins.how == How::Failed && pins.again && pins.said == "Chrome couldn't be pinned", "{pins:?}");
        crate::win::shortcuts(Path::new("C:\\Apps\\chrome.exe"), ("", 0), &[base.join("pc\\Start menu\\Chrome.lnk")]).unwrap();
        assert_eq!(go(Which::Pins, &all).said, "1 app pinned");

        // It was opened in the meantime, which is fine until someone saves a bookmark in it.
        let profile = base.join("pc\\Users\\R\\AppData\\Local\\Google\\Chrome\\User Data\\Default");
        fs::create_dir_all(&profile).unwrap();
        fs::write(profile.join("Preferences"), "{}").unwrap();
        assert_eq!(go(Which::Bookmarks, &all).said, "1 added to Chrome");
        let own = r#"{"roots": {"bookmark_bar": {"children": [{"type": "url", "url": "https://own.example/"}]}}}"#;
        fs::write(profile.join("Bookmarks"), own).unwrap();
        let taken = go(Which::Bookmarks, &all);
        assert!(taken.how == How::Skipped && !taken.again && taken.said == "Chrome already has bookmarks", "{taken:?}");
        // One that comes with Windows gets them in any run.
        fs::create_dir_all(base.join("pc\\Program Files\\Edge")).unwrap();
        let both = go(Which::Bookmarks, &[zip.clone()]);
        assert!(both.how == How::Done && both.said == "1 added to Edge. Chrome already has some" && both.trouble.is_some_and(|t| t.fix.starts_with("In Chrome, ")));
        fs::write(profile.join("Bookmarks"), "{").unwrap();
        let odd = go(Which::Bookmarks, &all);
        assert!(odd.how == How::Failed && odd.again && odd.said == "They couldn't be added to Chrome" && odd.trouble.is_some_and(|t| t.detail.contains("Added to: Edge")));
        assert_eq!([&["A"][..], &["A", "B"], &["A", "B", "C"], &[]].map(listed), ["A", "A and B", "A, B and C", ""]);

        // Only pins have a row without a reason. Another try keeps the row it was asked for on.
        let row = |which: Which, how: How, retried: bool| Step { how, retried, ..Step::new(which) }.shown();
        for which in [Which::Bookmarks, Which::Shop, Which::Websites, Which::Clock, Which::Icons, Which::Wallpaper] {
            assert_eq!([How::Waiting, How::Working, How::Done, How::Skipped, How::Failed].map(|how| row(which, how, false)), [false, false, false, false, true]);
            assert!(row(which, How::Working, true) && row(which, How::Done, true));
        }
        assert!(row(Which::Pins, How::Waiting, false) && row(Which::Defender, How::Failed, false));

        // However a step ends, the log doesn't count it as an install.
        let steps = [pins, taken, go(Which::Shop, &all), Step::new(Which::Pins).cancelled()];
        let text = steps.iter().flat_map(Step::log).collect::<Vec<_>>().join("\r\n");
        println!("{text}");
        assert_eq!(logs::count(&text), logs::Count::default());
        assert!(text.contains("Taskbar pins: not done. Chrome couldn't be pinned\r\n    Why: ") && text.contains("Shop details: done. Left on this PC"));
        places.clear().unwrap();

        // The websites and what's put right about Windows, all from one note.
        let site = |name: &str| Site { website: sites::Website { id: name.to_lowercase(), name: name.into(), address: format!("https://{name}.example/") }, ico: None };
        let more = Extras { sites: vec![site("One"), site("Two")], clock: true, icons: true, ..extras.clone() };
        assert_eq!(which(&[&zip], &more), [Which::Bookmarks, Which::Shop, Which::Websites, Which::Clock, Which::Icons]);
        let said: Vec<String> = [Which::Websites, Which::Clock, Which::Icons, Which::Shop].iter().map(|which| more.go(Step::new(*which), &all, false, &folders, &places).said).collect();
        assert!(said[0] == "2 on the desktop" && said[1].starts_with("Set to Dhaka, it was ") && said[2..] == ["This PC and Recycle Bin are on the desktop", "Left on this PC"], "{said:?}");
        let links = ["A shop.lnk", "One.url", "Two.url"].map(|name| base.join("pc\\Desktop").join(name));
        assert!(links.iter().all(|link| link.exists()));
        places.clear().unwrap();
        assert!(!links.iter().any(|link| link.exists()) && !places.used());
        fs::remove_dir_all(&base).unwrap();
        let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(&key);
    }
}
