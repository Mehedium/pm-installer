//! The tests that need someone: pressing, looking, listening and plugging in. Nothing of them goes
//! on once their page is left.

use super::{
    App, Area, Msg, View,
    kit::{self, ACCENT, DANGER, DIM, Look, ON_ACCENT, TEXT, body, glass, line},
    links::two_lines,
    pages::{PAD, TOP, grid, plural, row, scroll},
};
use crate::{
    check::{
        self, Outcome, Part, Verdict, camera, pad,
        plug::{self, Plugged},
        sound::{self, End, Side},
    },
    specs::Glyph,
    win,
};
use egui::{Align2, Color32, ColorImage, Event, Id, Key, Pos2, Rect, TextureHandle, TextureOptions, TouchPhase, Ui, pos2, vec2};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use winit::keyboard::KeyCode;

/// The same key or button again after this many milliseconds: no finger is that fast.
const TOO_FAST: u32 = 32;
/// Down for this long, it's most likely stuck.
const STUCK: Duration = Duration::from_secs(8);

/// Cells across and down that the touchpad and the screen are divided into.
const CELLS: [usize; 2] = [16, 9];

/// What a test gets to know on the way. The number tells which visit to the page it's from.
pub(super) enum News {
    Absent(Option<Outcome>),
    Plugged(Vec<Plugged>),
    /// Names of screens or drives.
    Seen(Vec<String>),
    /// What sound can come out of or go into, and whether something is in its socket now.
    Ends(Vec<End>),
    Played(io::Result<()>),
    /// How loud the microphone is.
    Loud(f32),
    /// The loudest it heard, once that's being played back.
    Heard(io::Result<f32>),
    PlayedBack,
    /// Why there's no picture.
    Blind(io::Error),
    Bright(Result<(), String>),
    Power(bool),
}

/// What's shown over the whole screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Full {
    Colour(usize),
    Touch,
}

/// The colours a broken pixel stands out from.
const COLOURS: [Color32; 5] = [Color32::from_rgb(255, 0, 0), Color32::from_rgb(0, 255, 0), Color32::from_rgb(0, 0, 255), Color32::WHITE, Color32::BLACK];

#[derive(Default)]
pub(super) struct Presses {
    down: HashMap<KeyCode, Instant>,
    /// When it was last let go, in milliseconds.
    up: HashMap<KeyCode, u32>,
    pub seen: HashSet<KeyCode>,
    /// Those that came twice from one press.
    pub twice: BTreeSet<KeyCode>,
    pub stuck: BTreeSet<KeyCode>,
}

#[derive(Default)]
pub(super) struct Clicks {
    /// Left, right, middle, back and forward.
    pub count: [u32; 5],
    up: [Option<u32>; 5],
    pub twice: [bool; 5],
    pub wheel: [bool; 2],
}

/// How the recording goes.
#[derive(Default)]
pub(super) enum Voice {
    #[default]
    Idle,
    Listening(f32),
    PlayingBack(f32),
    Over(f32),
    Failed(String),
}

#[derive(Default)]
pub(super) struct Hands {
    /// The part it was started for.
    pub part: Option<Part>,
    /// Goes up with every visit.
    visit: u32,
    /// Ends whatever the visit has started.
    stop: Arc<AtomicBool>,
    /// None until it's known whether there's something to test.
    pub ready: Option<bool>,
    pub keys: Presses,
    pub clicks: Clicks,
    /// Where on the page clicks count.
    zone: Option<Rect>,
    /// The touchpad tells where fingers are.
    pub precise: bool,
    pub cells: Vec<bool>,
    fingers: Arc<Mutex<Vec<[f32; 2]>>>,
    pub moved: bool,
    pub full: Option<Full>,
    pub saw: BTreeSet<&'static str>,
    /// What was in the ports when the page was opened.
    before: Option<Vec<Plugged>>,
    /// Everything that was plugged in since.
    pub ports: Vec<Plugged>,
    pub seen: Vec<String>,
    pub ends: Vec<End>,
    /// How many things were in the sockets at first.
    sockets: Option<u32>,
    pub playing: Option<Side>,
    pub wrong: String,
    pub voice: Voice,
    slot: Arc<Mutex<Option<camera::Picture>>>,
    pub picture: Option<TextureHandle>,
    pub dark: bool,
    pub bright: bool,
    /// How often the power went while someone wiggled the plug, and whether it's there now.
    pub rattle: Option<(usize, bool)>,
}

impl Hands {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if self.precise {
            pad::stop();
        }
        *self = Hands { visit: self.visit + 1, ..Hands::default() };
    }

    /// Whether something is in a socket now that wasn't before, or was at first.
    pub fn jack(&self) -> bool {
        self.ends.iter().any(|e| matches!(e.form, 3 | 5) && e.ready) || self.sockets.is_some_and(|s| self.ends.iter().map(|e| e.plugged).sum::<u32>() > s)
    }

    /// What it found itself. It goes with what the person says about it.
    pub fn facts(&self, part: Part) -> String {
        match part {
            Part::Keyboard => {
                let list = |all: &BTreeSet<KeyCode>| all.iter().map(|k| called(*k)).collect::<Vec<_>>().join(", ");
                let twice = (!self.keys.twice.is_empty()).then(|| format!("Types twice: {}", list(&self.keys.twice)));
                let stuck = (!self.keys.stuck.is_empty()).then(|| format!("Stuck: {}", list(&self.keys.stuck)));
                [twice, stuck].into_iter().flatten().collect::<Vec<_>>().join(". ")
            }
            Part::Mouse | Part::Touchpad if self.clicks.twice.contains(&true) => {
                let names = BUTTONS.iter().zip(self.clicks.twice).filter(|(_, t)| *t).map(|(n, _)| n.to_lowercase()).collect::<Vec<_>>();
                format!("One click counts as two: {}", names.join(", "))
            }
            Part::Usb if !self.ports.is_empty() => plural(self.ports.len(), "port"),
            Part::Hdmi | Part::Card => self.seen.join(", "),
            _ => String::new(),
        }
    }
}

const BUTTONS: [&str; 5] = ["Left", "Right", "Middle", "Back", "Forward"];

// ───────────────────────────────────────────────────────────── the keys

type Cap = (&'static str, KeyCode, f32, f32, f32, f32);

/// Every key with its place and size, counted in keys.
fn caps() -> Vec<Cap> {
    use KeyCode::*;
    let mut all: Vec<Cap> = Vec::new();
    let mut line = |x: f32, y: f32, keys: &[(&'static str, KeyCode, f32)]| {
        let mut at = x;
        for (name, code, wide) in keys {
            all.push((name, *code, at, y, *wide, 1.0));
            at += wide;
        }
    };
    line(0.0, 0.0, &[("Esc", Escape, 1.0)]);
    line(2.0, 0.0, &[("F1", F1, 1.0), ("F2", F2, 1.0), ("F3", F3, 1.0), ("F4", F4, 1.0)]);
    line(6.5, 0.0, &[("F5", F5, 1.0), ("F6", F6, 1.0), ("F7", F7, 1.0), ("F8", F8, 1.0)]);
    line(11.0, 0.0, &[("F9", F9, 1.0), ("F10", F10, 1.0), ("F11", F11, 1.0), ("F12", F12, 1.0)]);
    line(15.25, 0.0, &[("Prt", PrintScreen, 1.0), ("Scr", ScrollLock, 1.0), ("Pau", Pause, 1.0)]);
    line(0.0, 1.25, &[("`", Backquote, 1.0), ("1", Digit1, 1.0), ("2", Digit2, 1.0), ("3", Digit3, 1.0), ("4", Digit4, 1.0), ("5", Digit5, 1.0), ("6", Digit6, 1.0), ("7", Digit7, 1.0), ("8", Digit8, 1.0), ("9", Digit9, 1.0), ("0", Digit0, 1.0), ("-", Minus, 1.0), ("=", Equal, 1.0), ("Backspace", Backspace, 2.0)]);
    line(15.25, 1.25, &[("Ins", Insert, 1.0), ("Hom", Home, 1.0), ("PgU", PageUp, 1.0)]);
    line(18.5, 1.25, &[("Num", NumLock, 1.0), ("/", NumpadDivide, 1.0), ("*", NumpadMultiply, 1.0), ("-", NumpadSubtract, 1.0)]);
    line(0.0, 2.25, &[("Tab", Tab, 1.5), ("Q", KeyQ, 1.0), ("W", KeyW, 1.0), ("E", KeyE, 1.0), ("R", KeyR, 1.0), ("T", KeyT, 1.0), ("Y", KeyY, 1.0), ("U", KeyU, 1.0), ("I", KeyI, 1.0), ("O", KeyO, 1.0), ("P", KeyP, 1.0), ("[", BracketLeft, 1.0), ("]", BracketRight, 1.0), ("\\", Backslash, 1.5)]);
    line(15.25, 2.25, &[("Del", Delete, 1.0), ("End", End, 1.0), ("PgD", PageDown, 1.0)]);
    line(18.5, 2.25, &[("7", Numpad7, 1.0), ("8", Numpad8, 1.0), ("9", Numpad9, 1.0)]);
    line(0.0, 3.25, &[("Caps", CapsLock, 1.75), ("A", KeyA, 1.0), ("S", KeyS, 1.0), ("D", KeyD, 1.0), ("F", KeyF, 1.0), ("G", KeyG, 1.0), ("H", KeyH, 1.0), ("J", KeyJ, 1.0), ("K", KeyK, 1.0), ("L", KeyL, 1.0), (";", Semicolon, 1.0), ("'", Quote, 1.0), ("Enter", Enter, 2.25)]);
    line(18.5, 3.25, &[("4", Numpad4, 1.0), ("5", Numpad5, 1.0), ("6", Numpad6, 1.0)]);
    line(0.0, 4.25, &[("Shift", ShiftLeft, 2.25), ("Z", KeyZ, 1.0), ("X", KeyX, 1.0), ("C", KeyC, 1.0), ("V", KeyV, 1.0), ("B", KeyB, 1.0), ("N", KeyN, 1.0), ("M", KeyM, 1.0), (",", Comma, 1.0), (".", Period, 1.0), ("/", Slash, 1.0), ("Shift", ShiftRight, 2.75)]);
    line(16.25, 4.25, &[("↑", ArrowUp, 1.0)]);
    line(18.5, 4.25, &[("1", Numpad1, 1.0), ("2", Numpad2, 1.0), ("3", Numpad3, 1.0)]);
    line(0.0, 5.25, &[("Ctrl", ControlLeft, 1.25), ("Win", SuperLeft, 1.25), ("Alt", AltLeft, 1.25), ("Space", Space, 6.25), ("Alt", AltRight, 1.25), ("Win", SuperRight, 1.25), ("Menu", ContextMenu, 1.25), ("Ctrl", ControlRight, 1.25)]);
    line(15.25, 5.25, &[("←", ArrowLeft, 1.0), ("↓", ArrowDown, 1.0), ("→", ArrowRight, 1.0)]);
    line(18.5, 5.25, &[("0", Numpad0, 2.0), (".", NumpadDecimal, 1.0)]);
    all.push(("+", NumpadAdd, 21.5, 2.25, 1.0, 2.0));
    all.push(("Ent", NumpadEnter, 21.5, 4.25, 1.0, 2.0));
    all
}

/// How many keys it is wide and tall.
const BOARD: [f32; 2] = [22.5, 6.25];

fn called(code: KeyCode) -> String {
    caps().iter().find(|c| c.1 == code).map_or_else(|| format!("{code:?}"), |c| c.0.to_owned())
}

/// Something that lights up once it was used.
fn cap(ui: &Ui, rect: Rect, name: &str, on: bool, down: bool, bad: bool) {
    let (fill, ink) = match () {
        _ if bad => (DANGER, ON_ACCENT),
        _ if down => (TEXT, ON_ACCENT),
        _ if on => (ACCENT, ON_ACCENT),
        _ => (glass(0.08), DIM),
    };
    ui.painter().rect_filled(rect, 5.0, fill);
    let wide = kit::galley(ui.painter(), name, body(12.0), ink).size().x;
    line(ui, rect.center(), Align2::CENTER_CENTER, name, body((12.0 * (rect.width() - 3.0) / wide).clamp(8.0, 12.0)), ink, rect.width());
}

/// A few of them in a row, in the middle.
fn caps_row(ui: &Ui, centre: Pos2, all: &[(String, bool, bool)]) {
    const WIDE: f32 = 104.0;
    let left = centre.x - (all.len() as f32 * (WIDE + 8.0) - 8.0) / 2.0;
    for (i, (name, on, bad)) in all.iter().enumerate() {
        cap(ui, Rect::from_min_size(pos2(left + i as f32 * (WIDE + 8.0), centre.y - 18.0), vec2(WIDE, 36.0)), name, *on, false, *bad);
    }
}

/// Cells that light up, and which one a place is in.
fn cells(ui: &Ui, rect: Rect, on: &[bool]) {
    let size = vec2(rect.width() / CELLS[0] as f32, rect.height() / CELLS[1] as f32);
    for y in 0..CELLS[1] {
        for x in 0..CELLS[0] {
            let lit = on.get(y * CELLS[0] + x) == Some(&true);
            ui.painter().rect_filled(Rect::from_min_size(rect.min + size * vec2(x as f32, y as f32), size).shrink(1.5), 3.0, if lit { ACCENT } else { glass(0.07) });
        }
    }
}

fn cell([x, y]: [f32; 2]) -> usize {
    let at = |v: f32, n: usize| ((v * n as f32) as usize).min(n - 1);
    at(y, CELLS[1]) * CELLS[0] + at(x, CELLS[0])
}

fn light(cells: &mut Vec<bool>, at: usize) {
    cells.resize(CELLS[0] * CELLS[1], false);
    cells[at] = true;
}

// ───────────────────────────────────────────────────────────── what the window hears

impl App {
    /// The keyboard is being tested, so its keys do nothing else.
    pub fn wants_keys(&self) -> bool {
        self.view == View::Part && self.checkup.hands.part == Some(Part::Keyboard) && self.checkup.hands.ready == Some(true) && self.dialog.is_none()
    }

    /// Something has to be shown over the whole screen.
    pub fn fills_screen(&self) -> bool {
        self.checkup.hands.full.is_some()
    }

    /// `time` is when it happened, in milliseconds. One that's `made_up` comes from Windows when the
    /// window loses the keyboard.
    pub fn key(&mut self, code: KeyCode, pressed: bool, repeat: bool, made_up: bool, time: u32) {
        let keys = &mut self.checkup.hands.keys;
        if made_up {
            keys.down.clear();
            return;
        }
        if pressed && !repeat {
            if keys.up.get(&code).is_some_and(|up| time.wrapping_sub(*up) < TOO_FAST) {
                keys.twice.insert(code);
            }
            keys.down.insert(code, Instant::now());
        } else if !pressed {
            keys.up.insert(code, time);
            keys.down.remove(&code);
        }
        // Some keys, such as Print, only tell when they're let go.
        keys.seen.insert(code);
        if pressed && !repeat && matches!(code, KeyCode::SuperLeft | KeyCode::SuperRight) {
            win::only_a_key();
        }
        self.ctx.request_repaint();
    }

    /// The same for a button of the mouse or the touchpad.
    pub fn button(&mut self, button: usize, pressed: bool, time: u32) {
        let hands = &mut self.checkup.hands;
        let inside = self.ctx.input(|i| i.pointer.latest_pos()).zip(hands.zone).is_some_and(|(at, zone)| zone.contains(at));
        if self.view != View::Part || !inside || button >= BUTTONS.len() {
            return;
        }
        let clicks = &mut hands.clicks;
        if pressed {
            clicks.count[button] += 1;
            clicks.twice[button] |= clicks.up[button].is_some_and(|up| time.wrapping_sub(up) < TOO_FAST);
        } else {
            clicks.up[button] = Some(time);
        }
    }

    /// The page can only be left this way while every key is being tested.
    pub(super) fn held_escape(&mut self) -> bool {
        let keys = &mut self.checkup.hands.keys;
        for (code, since) in &keys.down {
            if since.elapsed() > STUCK {
                keys.stuck.insert(*code);
            }
        }
        if !keys.down.is_empty() {
            self.ctx.request_repaint_after(Duration::from_millis(200));
        }
        keys.down.get(&KeyCode::Escape).is_some_and(|since| since.elapsed() > Duration::from_millis(1500))
    }

    // ───────────────────────────────────────────────────────── starting

    fn tell_hands(&self, work: impl FnOnce(&dyn Fn(News), &AtomicBool) + Send + 'static) {
        let (visit, stop) = (self.checkup.hands.visit, self.checkup.hands.stop.clone());
        self.spawn(move |send| work(&|news| send(Msg::Hands(visit, news)), &stop));
    }

    pub(super) fn begin_hands(&mut self, part: Part) {
        self.checkup.hands.stop();
        self.checkup.hands.part = Some(part);
        let here = self.checkup.here.clone();
        self.tell_hands(move |tell, _| tell(News::Absent(check::absent(part, &here))));
    }

    /// There's something to test, so it can start.
    fn go_on(&mut self, part: Part) {
        let pretend = cfg!(feature = "dev") && self.checkup.here.0.is_some();
        match part {
            Part::Touchpad => {
                let (slot, ctx) = (self.checkup.hands.fingers.clone(), self.ctx.clone());
                // The pretend one is felt with the mouse.
                self.checkup.hands.precise = pretend || pad::there() && pad::listen(move |fingers| {
                    slot.lock().unwrap_or_else(PoisonError::into_inner).extend(fingers);
                    ctx.request_repaint();
                }).is_ok();
            }
            Part::Usb | Part::Hdmi | Part::Card | Part::Sound | Part::Microphone | Part::Jack if !cfg!(test) => self.tell_hands(move |tell, stop| watch(part, tell, stop)),
            Part::Camera => {
                let (slot, ctx) = (self.checkup.hands.slot.clone(), self.ctx.clone());
                self.tell_hands(move |tell, stop| {
                    let mut show = |picture| {
                        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(picture);
                        ctx.request_repaint();
                    };
                    #[cfg(feature = "dev")]
                    if pretend {
                        let since = Instant::now();
                        while !stop.load(Ordering::Relaxed) {
                            show(camera::pretend(since.elapsed().as_secs_f32()));
                            thread::sleep(Duration::from_millis(66));
                        }
                        return;
                    }
                    if let Err(e) = camera::watch(stop, &mut show) {
                        tell(News::Blind(e));
                    }
                });
            }
            _ => {}
        }
        let _ = pretend;
    }

    pub(super) fn hands_heard(&mut self, visit: u32, news: News) {
        if visit != self.checkup.hands.visit {
            return;
        }
        let Some(part) = self.checkup.hands.part else { return };
        let hands = &mut self.checkup.hands;
        match news {
            News::Absent(None) => {
                hands.ready = Some(true);
                self.go_on(part);
            }
            News::Absent(Some(why)) => {
                hands.ready = Some(false);
                self.note(part, why);
                if !self.checkup.walk.is_empty() {
                    self.next_in_walk();
                }
            }
            News::Plugged(now) => {
                let before = hands.before.get_or_insert_with(|| now.clone());
                for one in now {
                    // The same one in another port is what this is about.
                    let known = before.iter().any(|p| p.port == one.port && p.name == one.name);
                    match hands.ports.iter_mut().find(|p| p.port == one.port) {
                        Some(old) => *old = one,
                        None if !known => hands.ports.push(one),
                        None => {}
                    }
                }
            }
            News::Seen(names) => {
                for name in names {
                    if !hands.seen.contains(&name) {
                        hands.seen.push(name);
                    }
                }
            }
            News::Ends(ends) => {
                hands.sockets.get_or_insert_with(|| ends.iter().map(|e| e.plugged).sum());
                hands.ends = ends;
            }
            News::Played(result) => {
                hands.playing = None;
                hands.wrong = result.err().map(|_| "Windows can't play it".to_owned()).unwrap_or_default();
            }
            News::Loud(loud) => hands.voice = Voice::Listening(loud),
            News::Heard(Ok(most)) => hands.voice = Voice::PlayingBack(most),
            News::Heard(Err(e)) => {
                hands.voice = Voice::Failed(match e.kind() {
                    io::ErrorKind::NotFound => "Windows finds no microphone".into(),
                    io::ErrorKind::ResourceBusy => "Another program uses it".into(),
                    io::ErrorKind::PermissionDenied => "Windows doesn't let apps use it".into(),
                    _ => e.to_string(),
                });
            }
            News::PlayedBack => {
                if let Voice::PlayingBack(most) = hands.voice {
                    hands.voice = Voice::Over(most);
                }
            }
            News::Blind(e) => {
                hands.wrong = match e.raw_os_error().map(|c| c as u32) {
                    Some(0x8007_0005) => "Windows doesn't let apps use it".into(),
                    Some(0xc00d_3704 | 0xc00d_3e85) => "Another program uses it".into(),
                    _ if e.kind() == io::ErrorKind::NotFound => "Windows finds no camera, or can't show its picture".into(),
                    _ => format!("No picture. {e}"),
                };
            }
            News::Bright(Ok(())) => {
                hands.bright = false;
                hands.saw.insert("bright");
            }
            News::Bright(Err(why)) => (hands.bright, hands.wrong) = (false, why),
            News::Power(on) => {
                if let Some((drops, was)) = &mut hands.rattle {
                    *drops += (*was && !on) as usize;
                    *was = on;
                }
            }
        }
    }

    // ───────────────────────────────────────────────────────── the page

    pub(super) fn hands_side(&mut self, ui: &mut Ui, area: Area, part: Part) {
        if self.checkup.hands.part != Some(part) {
            // Someone came back to it.
            self.begin_hands(part);
        }
        let wide = area.right - area.left;
        self.checkup.hands.zone = None;
        match self.checkup.hands.ready {
            None => kit::wave(ui, area.full.center() - vec2(99.0, 0.0), 198.0, 0),
            Some(false) => {
                let said = self.checkup.results.get(&part).map(|o| o.said.clone()).unwrap_or_default();
                kit::lines(ui, area.full.center(), Align2::CENTER_CENTER, &said, body(15.0), DIM, wide, 2);
            }
            Some(true) => match part {
                Part::Keyboard => self.keyboard(ui, area),
                Part::Mouse => self.mouse(ui, area),
                Part::Touchpad => self.touchpad(ui, area),
                Part::Screen => self.screen(ui, area),
                Part::Sound => self.sound(ui, area),
                Part::Microphone => self.microphone(ui, area),
                Part::Camera => self.camera(ui, area),
                Part::Usb => {
                    let all: Vec<(String, String)> = self.checkup.hands.ports.iter().map(|p| (p.name.clone(), p.speed.to_owned())).collect();
                    found(ui, area, Glyph::Usb, &all, "Plug something into every port, one after another", self.opened);
                }
                Part::Hdmi | Part::Card => {
                    let all: Vec<(String, String)> = self.checkup.hands.seen.iter().map(|s| s.rsplit_once(", ").map_or((s.clone(), String::new()), |(a, b)| (a.to_owned(), b.to_owned()))).collect();
                    found(ui, area, part.glyph(), &all, if part == Part::Hdmi { "Plug in a screen" } else { "Put in a memory card" }, self.opened);
                }
                Part::Jack => self.jack(ui, area),
                _ => {}
            },
        }
        let (there, none) = (self.checkup.hands.ready == Some(true), self.checkup.hands.ready == Some(false));
        let walking = !self.checkup.walk.is_empty();
        let mut row = Vec::new();
        if walking {
            row.push(("Skip", Look::Glass, true));
        }
        if !none {
            row.extend([("Doesn't work", Look::Glass, there), ("Works", Look::Primary, there)]);
        }
        if row.is_empty() {
            return;
        }
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &row);
        let n = row.len();
        if there && (clicked[n - 1] || clicked[n - 2]) {
            let facts = self.checkup.hands.facts(part);
            let outcome = if clicked[n - 1] { Outcome::works(facts) } else { Outcome::problem(facts) };
            let bad = outcome.verdict == Verdict::Problem;
            self.note(part, outcome);
            if walking {
                self.next_in_walk();
            } else if bad {
                self.open_part(part, true);
            } else {
                self.close_part();
                self.back(View::Parts);
            }
        } else if walking && clicked[0] {
            self.next_in_walk();
        }
    }

    fn keyboard(&mut self, ui: &mut Ui, area: Area) {
        let keys = &self.checkup.hands.keys;
        let unit = ((area.right - area.left) / BOARD[0]).min((area.foot - TOP - 60.0) / BOARD[1]);
        let from = pos2(area.full.center().x - unit * BOARD[0] / 2.0, TOP);
        let all = caps();
        for (name, code, x, y, w, h) in &all {
            let rect = Rect::from_min_size(from + vec2(*x, *y) * unit, vec2(*w, *h) * unit).shrink(1.5);
            let bad = keys.twice.contains(code) || keys.stuck.contains(code);
            cap(ui, rect, name, keys.seen.contains(code), keys.down.contains_key(code), bad);
        }
        let mid = pos2(area.full.center().x, (from.y + unit * BOARD[1] + area.foot) / 2.0);
        let facts = self.checkup.hands.facts(Part::Keyboard);
        let mut others: Vec<String> = keys.seen.iter().filter(|k| !all.iter().any(|c| c.1 == **k)).map(|k| format!("{k:?}")).collect();
        others.sort();
        let (said, ink) = match (facts.is_empty(), others.is_empty()) {
            (false, _) => (facts, DANGER),
            (_, false) => (format!("Also pressed: {}", others.join(", ")), DIM),
            _ => ("Hold Esc to go back".to_owned(), DIM),
        };
        line(ui, mid, Align2::CENTER_CENTER, &said, body(14.0), ink, area.right - area.left);
    }

    /// Takes note of the wheel, while the mouse is where it counts.
    fn wheel(&mut self, ui: &Ui, zone: Rect) {
        self.checkup.hands.zone = Some(zone);
        if ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| zone.contains(p)) {
            let turned = ui.input(|i| i.events.iter().filter_map(|e| if let Event::MouseWheel { delta, .. } = e { Some(delta.y) } else { None }).collect::<Vec<_>>());
            let wheel = &mut self.checkup.hands.clicks.wheel;
            wheel[0] |= turned.iter().any(|d| *d > 0.0);
            wheel[1] |= turned.iter().any(|d| *d < 0.0);
        }
    }

    fn mouse(&mut self, ui: &mut Ui, area: Area) {
        let zone = Rect::from_min_max(pos2(area.left, TOP), pos2(area.right, area.foot - 20.0));
        kit::tile(ui, zone, 0.0);
        self.wheel(ui, zone);
        let clicks = &self.checkup.hands.clicks;
        let name = |i: usize| if clicks.count[i] > 1 { format!("{} {}", BUTTONS[i], clicks.count[i]) } else { BUTTONS[i].to_owned() };
        let button = |i: usize| (name(i), clicks.count[i] > 0, clicks.twice[i]);
        let c = zone.center();
        caps_row(ui, c - vec2(0.0, 48.0), &[button(0), button(2), button(1)]);
        caps_row(ui, c, &[("Wheel up".into(), clicks.wheel[0], false), ("Wheel down".into(), clicks.wheel[1], false)]);
        // Not every mouse has these.
        if clicks.count[3] + clicks.count[4] > 0 {
            caps_row(ui, c + vec2(0.0, 48.0), &[button(3), button(4)]);
        }
        let facts = self.checkup.hands.facts(Part::Mouse);
        let (said, ink) = if facts.is_empty() { ("Click here slowly, a few times with each button".to_owned(), DIM) } else { (facts, DANGER) };
        line(ui, pos2(c.x, zone.bottom() - 28.0), Align2::CENTER_CENTER, &said, body(14.0), ink, zone.width() - 32.0);
    }

    fn touchpad(&mut self, ui: &mut Ui, area: Area) {
        let zone = Rect::from_min_max(pos2(area.left, TOP), pos2(area.right, area.foot - 20.0));
        self.wheel(ui, zone);
        let tall = (zone.height() - 60.0).min(zone.width() * 0.56);
        let pad = Rect::from_center_size(pos2(zone.center().x, zone.top() + tall / 2.0), vec2(tall / 0.56, tall));
        let hands = &mut self.checkup.hands;
        let pointer = ui.input(|i| i.pointer.latest_pos());
        for at in hands.fingers.lock().unwrap_or_else(PoisonError::into_inner).drain(..) {
            light(&mut hands.cells, cell(at));
        }
        #[cfg(feature = "dev")]
        if self.checkup.here.0.is_some()
            && let Some(at) = pointer.filter(|p| pad.contains(*p))
        {
            light(&mut hands.cells, cell([(at.x - pad.left()) / pad.width(), (at.y - pad.top()) / pad.height()]));
        }
        hands.moved |= pointer.is_some_and(|p| pad.contains(p)) && ui.input(|i| i.pointer.velocity().length() > 1.0);
        if hands.precise {
            cells(ui, pad, &hands.cells);
        } else {
            kit::tile(ui, pad, 0.0);
            line(ui, pad.center(), Align2::CENTER_CENTER, "This one doesn't tell where fingers are", body(14.0), DIM, pad.width() - 32.0);
        }
        let clicks = &hands.clicks;
        let mut all = vec![("Left click".to_owned(), clicks.count[0] > 0, clicks.twice[0]), ("Right click".to_owned(), clicks.count[1] > 0, clicks.twice[1]), ("Scroll".to_owned(), clicks.wheel.contains(&true), false)];
        if !hands.precise {
            all.insert(0, ("Move".into(), hands.moved, false));
        }
        caps_row(ui, pos2(zone.center().x, (pad.bottom() + zone.bottom()) / 2.0 + 8.0), &all);
    }

    fn screen(&mut self, ui: &mut Ui, area: Area) {
        let touch = win::touch_screen() || cfg!(feature = "dev") && self.checkup.here.0.is_some();
        let hands = &self.checkup.hands;
        let cells = hands.cells.iter().filter(|c| **c).count();
        let mut all = vec![("Colours", "Look for dots that stay dark or bright", "colours"), ("Brightness", if hands.wrong.is_empty() { "" } else { &hands.wrong }, "bright")];
        if touch {
            all.push(("Touch", if cells > 0 { "" } else { "Wipe over all of it with a finger" }, "touch"));
        }
        let (opened, mut show) = (self.opened, None);
        scroll(ui, area, "screen", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, all.len(), 60.0, opened, |ui, i, rect| {
                let (name, said, key) = all[i];
                if action(ui, rect, Glyph::Screen, name, said, DIM, if key == "bright" { "Try" } else { "Show" }, !hands.bright, hands.saw.contains(key)) {
                    show = Some(key);
                }
            });
        });
        match show {
            Some("bright") => self.sweep(),
            Some(key) => {
                self.checkup.hands.full = Some(if key == "touch" { Full::Touch } else { Full::Colour(0) });
                self.checkup.hands.cells.clear();
                self.checkup.hands.saw.insert(if key == "touch" { "touch" } else { "colours" });
            }
            None => {}
        }
    }

    /// Makes the screen darker and brighter, and leaves it as it was.
    fn sweep(&mut self) {
        (self.checkup.hands.bright, self.checkup.hands.wrong) = (true, String::new());
        let work = self.folders.work.clone();
        self.tell_hands(move |tell, stop| {
            #[cfg(feature = "dev")]
            {
                let _ = (&work, stop);
                thread::sleep(Duration::from_secs(1));
                tell(News::Bright(Ok(())));
            }
            #[cfg(not(feature = "dev"))]
            tell(News::Bright(match check::bright(&work, stop) {
                Ok(true) => Ok(()),
                _ => Err("Windows can't change it on this screen".into()),
            }));
        });
    }

    /// The colours, or the cells for fingers, over the whole screen.
    pub(super) fn full_page(&mut self, ui: &mut Ui) {
        let full = ui.ctx().viewport_rect();
        let end = ui.input(|i| i.key_pressed(Key::Escape));
        let click = ui.interact(full, Id::unique("full screen"), egui::Sense::click()).clicked() || ui.input(|i| i.key_pressed(Key::Space) || i.key_pressed(Key::Enter));
        let hands = &mut self.checkup.hands;
        match hands.full {
            Some(Full::Colour(i)) => {
                ui.painter().rect_filled(full, 0.0, COLOURS[i]);
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                if click {
                    hands.full = (i + 1 < COLOURS.len()).then_some(Full::Colour(i + 1));
                }
            }
            Some(Full::Touch) => {
                ui.painter().rect_filled(full, 0.0, ON_ACCENT);
                let touched = ui.input(|i| i.events.iter().filter_map(|e| if let Event::Touch { pos, phase: TouchPhase::Start | TouchPhase::Move, .. } = e { Some(*pos) } else { None }).collect::<Vec<_>>());
                #[cfg(feature = "dev")]
                let touched = if self.checkup.here.0.is_some() { touched.into_iter().chain(ui.input(|i| i.pointer.latest_pos())).collect() } else { touched };
                for at in touched.into_iter().filter(|p| full.contains(*p)) {
                    light(&mut hands.cells, cell([at.x / full.width(), at.y / full.height()]));
                }
                cells(ui, full, &hands.cells);
                // Once all of them are lit there's nothing left to do.
                if hands.cells.len() == CELLS[0] * CELLS[1] && hands.cells.iter().all(|c| *c) {
                    hands.full = None;
                }
                line(ui, full.center(), Align2::CENTER_CENTER, "Esc ends it", body(14.0), DIM, full.width());
            }
            None => {}
        }
        if end {
            hands.full = None;
        }
        ui.ctx().request_repaint();
    }

    fn sound(&mut self, ui: &mut Ui, area: Area) {
        let hands = &self.checkup.hands;
        let used = hands.ends.iter().find(|e| e.used);
        let (said, ink) = match used {
            _ if !hands.wrong.is_empty() => (hands.wrong.clone(), DANGER),
            Some(e) if e.muted => (format!("{} is muted", e.name), DANGER),
            Some(e) => (format!("{}, at {:.0}%", e.name, e.volume * 100.0), DIM),
            None => (String::new(), DIM),
        };
        let opened = self.opened;
        let mut play = None;
        scroll(ui, area, "sound", TOP, area.foot - 12.0, |ui| {
            if !said.is_empty() {
                let head = row(ui, area, 34.0);
                line(ui, pos2(area.left, head.top() + 10.0), Align2::LEFT_CENTER, &said, body(14.0), ink, area.right - area.left);
            }
            grid(ui, area, 2, 60.0, opened, |ui, i, rect| {
                let side = [Side::Left, Side::Right][i];
                if action(ui, rect, Glyph::Speaker, ["Left side", "Right side"][i], if hands.playing == Some(side) { "Playing" } else { "" }, DIM, "Play", hands.playing.is_none(), hands.saw.contains(["left", "right"][i])) {
                    play = Some(side);
                }
            });
        });
        if let Some(side) = play {
            self.play(side);
        }
    }

    fn play(&mut self, side: Side) {
        self.checkup.hands.playing = Some(side);
        self.checkup.hands.saw.insert(if side == Side::Left { "left" } else { "right" });
        self.tell_hands(move |tell, _| tell(News::Played(if cfg!(test) { Ok(()) } else { sound::play(side) })));
    }

    fn microphone(&mut self, ui: &mut Ui, area: Area) {
        let hands = &self.checkup.hands;
        let idle = !matches!(hands.voice, Voice::Listening(_) | Voice::PlayingBack(_));
        let used = hands.ends.iter().find(|e| e.used);
        let name = used.map_or("Microphone", |e| e.name.as_str());
        let (said, ink) = match &hands.voice {
            Voice::Listening(_) => ("Say something", TEXT),
            Voice::PlayingBack(most) | Voice::Over(most) if *most < 0.004 => ("It heard nothing", DANGER),
            Voice::PlayingBack(_) => ("Playing it back", TEXT),
            Voice::Failed(why) => (why.as_str(), DANGER),
            _ if used.is_some_and(|e| e.muted) => ("It's muted", DANGER),
            _ => ("", DIM),
        };
        let (opened, mut start) = (self.opened, false);
        scroll(ui, area, "microphone", TOP, area.foot - 12.0, |ui| {
            let space = row(ui, area, 70.0);
            let rect = Rect::from_min_size(space.min, vec2(area.right - area.left, 60.0)).translate(vec2(0.0, kit::arrive(ui, opened, 0)));
            start = action(ui, rect, Glyph::Microphone, name, said, ink, "Record", idle, matches!(hands.voice, Voice::Over(m) if m >= 0.004));
            if let Voice::Listening(loud) = hands.voice {
                let wide = (rect.width() * 0.4).min(300.0);
                kit::dots(ui, pos2(rect.right() - PAD - wide, rect.center().y), wide, (loud * 4.0).min(1.0));
            }
        });
        if start {
            self.checkup.hands.voice = Voice::Listening(0.0);
            self.tell_hands(|tell, stop| {
                match sound::record(Duration::from_secs(4), stop, &mut |loud| tell(News::Loud(loud))) {
                    Ok(voice) if !stop.load(Ordering::Relaxed) => {
                        tell(News::Heard(Ok(sound::loudest(&voice))));
                        _ = sound::play_back(&voice);
                        tell(News::PlayedBack);
                    }
                    Ok(_) => {}
                    Err(e) => tell(News::Heard(Err(e))),
                }
            });
        }
    }

    fn camera(&mut self, ui: &mut Ui, area: Area) {
        let new = self.checkup.hands.slot.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(new) = new {
            let hands = &mut self.checkup.hands;
            hands.dark = new.dark();
            let image = ColorImage::from_rgb(new.size, &new.rgb);
            match &mut hands.picture {
                Some(old) => old.set(image, TextureOptions::LINEAR),
                None => hands.picture = Some(self.ctx.load_texture("camera", image, TextureOptions::LINEAR)),
            }
        }
        let hands = &self.checkup.hands;
        let room = Rect::from_min_max(pos2(area.left, TOP), pos2(area.right, area.foot - 20.0));
        match &hands.picture {
            _ if !hands.wrong.is_empty() => _ = line(ui, area.full.center(), Align2::CENTER_CENTER, &hands.wrong, body(15.0), DANGER, room.width()),
            Some(picture) => {
                let size = picture.resolution_vec2();
                let rect = Rect::from_center_size(room.center(), size * (room.width() / size.x).min(room.height() / size.y));
                ui.painter().image(picture.id(), rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                if hands.dark {
                    line(ui, rect.center(), Align2::CENTER_CENTER, "It's all black. Is something over the lens?", body(15.0), TEXT, rect.width());
                }
            }
            None => kit::wave(ui, area.full.center() - vec2(99.0, 0.0), 198.0, 0),
        }
    }

    fn jack(&mut self, ui: &mut Ui, area: Area) {
        let hands = &self.checkup.hands;
        let there = hands.jack();
        let (opened, mut play) = (self.opened, false);
        scroll(ui, area, "jack", TOP, area.foot - 12.0, |ui| {
            let space = row(ui, area, 70.0);
            let rect = Rect::from_min_size(space.min, vec2(area.right - area.left, 60.0)).translate(vec2(0.0, kit::arrive(ui, opened, 0)));
            play = action(ui, rect, Glyph::Headphones, "Headphones", if there { "Plugged in" } else { "Plug them in" }, DIM, "Play", hands.playing.is_none(), there);
        });
        if play {
            self.play(Side::Left);
            self.tell_hands(|_, _| {
                if !cfg!(test) {
                    thread::sleep(Duration::from_millis(950));
                    _ = sound::play(Side::Right);
                }
            });
        }
    }

    // ───────────────────────────────────────────────────────── the plug of the charger

    pub(super) fn begin_rattle(&mut self) {
        self.checkup.hands.stop();
        let here = self.checkup.here.clone();
        self.checkup.hands.rattle = Some((0, check::plugged(&here)));
        self.checkup.hands.part = Some(Part::Battery);
        self.tell_hands(move |tell, stop| {
            let mut last = None;
            while !stop.load(Ordering::Relaxed) {
                let now = check::plugged(&here);
                if last.replace(now) != Some(now) {
                    tell(News::Power(now));
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
    }

    pub(super) fn rattle_side(&mut self, ui: &mut Ui, area: Area) {
        let Some((drops, on)) = self.checkup.hands.rattle else { return };
        let rect = Rect::from_min_size(pos2(area.left, TOP), vec2(area.right - area.left, 60.0));
        kit::tile(ui, rect, 0.0);
        kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), Glyph::Power);
        let said = match drops {
            0 => "Wiggle the plug".to_owned(),
            1 => "The power went once".into(),
            n => format!("The power went {n} times"),
        };
        two_lines(ui, rect, rect.left() + 62.0, rect.right() - PAD, if on { "Plugged in" } else { "No power" }, &said, if drops > 0 { DANGER } else { DIM });
        if kit::spread(ui, area.left, area.right, area.foot, &[("Done", Look::Primary, true)])[0] {
            self.checkup.hands.stop();
            if drops > 0 {
                let known = self.checkup.results.get(&Part::Battery).map(|o| o.more.clone()).unwrap_or_default();
                self.note(Part::Battery, Outcome { more: known, ..Outcome::problem(format!("The plug is loose. {said} while it was moved")) });
            }
        }
    }
}

/// A tile with something to try, and a tick once it was. Returns whether that was pressed.
#[allow(clippy::too_many_arguments)]
fn action(ui: &Ui, rect: Rect, glyph: Glyph, name: &str, said: &str, ink: Color32, does: &str, enabled: bool, done: bool) -> bool {
    kit::tile(ui, rect, 0.0);
    let mid = rect.center().y;
    kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, mid), glyph);
    let mut right = rect.right() - PAD;
    let mut pressed = false;
    if enabled {
        let (go, edge) = kit::link(ui, pos2(right + 8.0, mid), Id::unique(("try", name)), does, 1.0);
        (pressed, right) = (go.clicked(), edge - 4.0);
    }
    if done {
        kit::tick(ui.painter(), pos2(right - 8.0, mid), TEXT);
        right -= 24.0;
    }
    two_lines(ui, rect, rect.left() + 62.0, right, name, said, ink);
    pressed
}

/// What was plugged in, each with a tick, or what to do as long as there's nothing.
fn found(ui: &mut Ui, area: Area, glyph: Glyph, all: &[(String, String)], ask: &str, opened: f64) {
    if all.is_empty() {
        line(ui, area.full.center(), Align2::CENTER_CENTER, ask, body(15.0), DIM, area.right - area.left);
    }
    scroll(ui, area, "found", TOP, area.foot - 12.0, |ui| {
        grid(ui, area, all.len(), 60.0, opened, |ui, i, rect| {
            kit::tile(ui, rect, 0.0);
            kit::part_icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), glyph);
            kit::tick(ui.painter(), pos2(rect.right() - PAD - 8.0, rect.center().y), TEXT);
            two_lines(ui, rect, rect.left() + 62.0, rect.right() - PAD - 24.0, &all[i].0, &all[i].1, DIM);
        });
    });
}

/// Looks every second for what someone plugs in.
fn watch(part: Part, tell: &dyn Fn(News), stop: &AtomicBool) {
    let mut last = None;
    let first: BTreeMap<String, bool> = plug::cards().into_iter().map(|c| (c.drive, c.slot)).collect();
    while !stop.load(Ordering::Relaxed) {
        let (key, news) = match part {
            Part::Usb => {
                let all = plug::usb();
                (format!("{all:?}"), News::Plugged(all))
            }
            Part::Hdmi => {
                let all: Vec<String> = plug::screens().into_iter().filter(|s| !s.by.is_empty()).map(|s| format!("{}, {}", s.name, s.by)).collect();
                (all.join("|"), News::Seen(all))
            }
            Part::Card => {
                // A drive that was there already only counts if it's certainly a card.
                let all: Vec<String> = plug::cards().into_iter().filter(|c| c.slot || !first.contains_key(&c.drive)).map(|c| format!("{}, {}", c.drive, crate::files::size_text(c.bytes))).collect();
                (all.join("|"), News::Seen(all))
            }
            _ => {
                let all = match part {
                    // Headphones with a microphone can only show up there.
                    Part::Jack => [false, true].into_iter().filter_map(|input| sound::ends(input).ok()).flatten().collect(),
                    _ => sound::ends(part == Part::Microphone).unwrap_or_default(),
                };
                (format!("{all:?}"), News::Ends(all))
            }
        };
        if last.as_ref() != Some(&key) {
            last = Some(key);
            tell(news);
        }
        for _ in 0..10 {
            if !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_its_own_place() {
        let all = caps();
        assert_eq!(all.len(), 104);
        assert_eq!(all.iter().map(|c| c.1).collect::<HashSet<_>>().len(), 104);
        for (i, a) in all.iter().enumerate() {
            let place = |c: &Cap| Rect::from_min_size(pos2(c.2, c.3), vec2(c.4, c.5)).shrink(0.01);
            assert!(place(a).right() <= BOARD[0] && place(a).bottom() <= BOARD[1]);
            assert!(all[i + 1..].iter().all(|b| !place(a).intersects(place(b))), "{}", a.0);
        }
        assert_eq!((called(KeyCode::KeyA), called(KeyCode::AudioVolumeUp)), ("A".into(), "AudioVolumeUp".into()));
    }

    #[test]
    fn divides_a_surface_into_cells() {
        assert_eq!((cell([0.0, 0.0]), cell([1.0, 1.0]), cell([0.5, 0.0])), (0, CELLS[0] * CELLS[1] - 1, CELLS[0] / 2));
        let mut on = Vec::new();
        light(&mut on, 3);
        assert_eq!((on.len(), on.iter().filter(|c| **c).count()), (CELLS[0] * CELLS[1], 1));
    }

    #[test]
    fn says_what_it_found_itself() {
        let mut hands = Hands::default();
        assert_eq!(hands.facts(Part::Keyboard), "");
        hands.keys.twice.insert(KeyCode::KeyE);
        hands.keys.stuck.insert(KeyCode::KeyA);
        assert_eq!(hands.facts(Part::Keyboard), "Types twice: E. Stuck: A");
        hands.clicks.twice[0] = true;
        assert_eq!(hands.facts(Part::Mouse), "One click counts as two: left");
        let end = |form: u32, plugged: u32| End { form, plugged, ready: true, ..End::default() };
        (hands.sockets, hands.ends) = (Some(1), vec![end(1, 1)]);
        assert!(!hands.jack(), "the speakers were in there all along");
        hands.ends = vec![end(1, 2)];
        assert!(hands.jack());
    }
}
