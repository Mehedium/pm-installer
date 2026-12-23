//! What a run does besides installing: the bookmarks, the shop's details and the taskbar, each on
//! its own. One that fails says why, and never changes how an install went.

use crate::{
    book::{App, Folders},
    bookmarks::{self, Bookmark, Browser},
    shop::{Card, Places},
    taskbar,
    trouble::Trouble,
};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    Defender,
    Bookmarks,
    Shop,
    Pins,
}

impl Which {
    pub fn name(self) -> &'static str {
        match self {
            Which::Defender => "Windows Defender",
            Which::Bookmarks => "Bookmarks",
            Which::Shop => "Shop details",
            Which::Pins => "Taskbar pins",
        }
    }

    pub fn doing(self) -> &'static str {
        match self {
            Which::Defender => "",
            Which::Bookmarks => "Adding them",
            Which::Shop => "Leaving them on this PC",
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
}

impl Step {
    pub fn new(which: Which) -> Step {
        Step { which, how: How::Waiting, said: String::new(), trouble: None, again: false }
    }

    pub fn over(&self) -> bool {
        matches!(self.how, How::Done | How::Skipped | How::Failed)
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

/// What PM Installer did on this PC since it was opened.
#[derive(Default)]
pub struct Session {
    /// Apps it installed, as they are on the list.
    pub installed: Vec<App>,
    /// The ids of those it pinned.
    pinned: Vec<String>,
    /// Browsers that were used before it came.
    used: Option<Vec<Browser>>,
}

/// What a run needs to know for its steps.
#[derive(Clone, Default)]
pub struct Extras {
    /// Empty when nobody gets any.
    pub bookmarks: Vec<Bookmark>,
    pub card: Option<Card>,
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
        for (which, wanted) in [(Which::Bookmarks, !self.bookmarks.is_empty()), (Which::Shop, self.card.is_some()), (Which::Pins, pins)] {
            if wanted {
                all.push(Step::new(which));
            }
        }
        all
    }

    /// Before anything is installed.
    pub fn look(&self, places: &Places) {
        if !self.bookmarks.is_empty() {
            self.session.lock().unwrap().used.get_or_insert_with(|| Browser::ALL.into_iter().filter(|b| b.used(places)).collect());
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

    /// Does one step after a run that installed `apps`.
    pub fn go(&self, step: Step, apps: &[App], folders: &Folders, places: &Places) -> Step {
        match step.which {
            Which::Defender => step,
            Which::Bookmarks => self.bookmark(step, apps, folders, places),
            Which::Shop => match &self.card {
                Some(card) if !apps.is_empty() => match card.put(places) {
                    Ok(()) => step.ended(How::Done, "Left on this PC", None, false),
                    Err(why) => step.failed(Trouble { what: "They couldn't be left on this PC".into(), ..why }),
                },
                _ => step.nothing_installed(),
            },
            Which::Pins => {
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
        }
    }

    fn bookmark(&self, step: Step, apps: &[App], folders: &Folders, places: &Places) -> Step {
        let browsers: Vec<Browser> = Browser::ALL.into_iter().filter(|b| apps.iter().any(|a| Browser::of(a) == Some(*b))).collect();
        if browsers.is_empty() {
            return step.ended(How::Skipped, "No Chrome, Brave or Firefox in this run", None, false);
        }
        let used = self.session.lock().unwrap().used.clone().unwrap_or_default();
        let file = folders.root.join(bookmarks::FILE);
        let (mut done, mut skipped, mut failed) = (Vec::new(), None, None);
        for browser in browsers {
            let name = browser.name();
            if browser.used(places) {
                let what = if used.contains(&browser) { format!("{name} was used on this PC before") } else { format!("{name} was opened before they could be added") };
                let why = "A browser only takes ready-made bookmarks the first time it's opened. Changing them after that could damage what someone saved.";
                skipped = skipped.or(Some(Trouble::new(what, why, browser.by_hand()).path("File", &file)));
                continue;
            }
            match bookmarks::put(browser, &self.bookmarks, places) {
                Ok(()) => done.push(name),
                Err(why) => failed = failed.or(Some(why.path("Bookmarks", &file))),
            }
        }
        let good = done.join(" and ");
        if let Some(why) = failed {
            return step.failed(why.fact("Added to", good));
        }
        if let Some(why) = skipped {
            return step.ended(How::Skipped, why.what.clone(), Some(why.fact("Added to", good)), true);
        }
        let n = self.bookmarks.len();
        step.ended(How::Done, format!("{n} for {good}, there when it's first opened"), None, false)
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
        let go = |which: Which, apps: &[App]| extras.go(Step::new(which), apps, &folders, &places);
        // Nothing of it makes sense when nothing was installed.
        for which in [Which::Bookmarks, Which::Shop, Which::Pins] {
            let step = go(which, &[]);
            assert!(step.how == How::Skipped && !step.said.is_empty() && !step.again, "{step:?}");
        }
        extras.note(&[chrome.clone(), zip.clone()]);
        let all = [zip.clone(), chrome.clone()];
        assert_eq!(go(Which::Bookmarks, &all).said, "1 for Chrome, there when it's first opened");
        assert_eq!((go(Which::Shop, &all).how, places.used()), (How::Done, true));
        let pins = go(Which::Pins, &all);
        assert!(pins.how == How::Failed && pins.again && pins.said == "Chrome couldn't be pinned", "{pins:?}");
        crate::win::shortcuts(Path::new("C:\\Apps\\chrome.exe"), ("", 0), &[base.join("pc\\Start menu\\Chrome.lnk")]).unwrap();
        assert_eq!(go(Which::Pins, &all).said, "1 app pinned");

        // It was opened in the meantime, by whoever set the PC up.
        let data = base.join("pc\\Users\\R\\AppData\\Local\\Google\\Chrome\\User Data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("Local State"), "").unwrap();
        let late = go(Which::Bookmarks, &all);
        assert!(late.how == How::Skipped && late.again && late.said == "Chrome was opened before they could be added", "{late:?}");
        let before = Extras { session: Arc::default(), ..extras.clone() };
        before.look(&places);
        assert_eq!(before.go(Step::new(Which::Bookmarks), &all, &folders, &places).said, "Chrome was used on this PC before");

        // However a step ends, the log doesn't count it as an install.
        let steps = [pins, late, go(Which::Shop, &all), Step::new(Which::Pins).cancelled()];
        let text = steps.iter().flat_map(Step::log).collect::<Vec<_>>().join("\r\n");
        println!("{text}");
        assert_eq!(logs::count(&text), logs::Count::default());
        assert!(text.contains("Taskbar pins: not done. Chrome couldn't be pinned\r\n    Why: ") && text.contains("Shop details: done. Left on this PC"));
        places.clear().unwrap();
        fs::remove_dir_all(&base).unwrap();
        let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(&key);
    }
}
