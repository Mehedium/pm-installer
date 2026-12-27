# PM Installer, for whoever works on it next

A Windows app for a repair shop. It runs from a flash drive on a customer's PC, installs the ticked apps with one click, and sets up, tests and cleans the PC. One exe in Rust, drawn by the processor, for Windows 10 and 11.

The PCs are often freshly installed, offline and weak: no graphics driver, no runtimes, 4 GB of memory, a slow stick. Everything has to work there, not only here.

"The user" in these files is the person who owns the project and the shop. They aren't a programmer, so talk to them in plain words.

## Read this first

| Before you | Read |
|---|---|
| do anything | this file |
| change what the app does | [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md), the rules it follows |
| touch a screen, a button, an error, any text | [docs/UI.md](docs/UI.md), with every control and how to use it |
| touch any code | [docs/CODE.md](docs/CODE.md), with a map of the files and recipes for the usual changes |
| start something new | the end of [docs/PLAN.md](docs/PLAN.md): what's next, why things are as they are, what isn't proven yet |

[README.md](README.md) is for people who use the app.

## Commands

You need Rust with the MSVC tools and a Windows SDK.

| | |
|---|---|
| `cargo build --features dev` | Build for development. The first one takes minutes |
| `cargo test --features dev` | All tests. Always with `dev`, or they'd be about the real PC |
| `.\demo.ps1` | Build, and open the app with dummy data |
| `cargo build --release` | What users get |

Pictures of every screen, without opening a window: [docs/CODE.md](docs/CODE.md#pictures-of-every-screen).

## Rules

**The PC this is made on, and those of customers**

- Tests, the demo and development builds never change this PC: not its desktop, wallpaper, time zone, taskbar, browsers, drivers, antivirus or apps. Never start a build without `dev` to try something.
- What changes a customer's PC notes down what was there and can put it back: [docs/CODE.md](docs/CODE.md#what-changes-a-pc).
- Say what's proven and what isn't. Much of this only shows on a real PC, and `docs/PLAN.md` lists it.

**The project is public**

- No passwords, email addresses, paths of this PC, names of customers or real shop details in it, also not in tests, pictures or commit messages.
- Commit, push and release only when the user says so. Each of them is its own yes. A release reaches every copy of the app.
- No code from projects with another licence than MIT or one that fits with it, such as GPL.

**How to work**

- Collect all changes first, then build once and push once. The user doesn't want a build after each small edit.
- Look at a picture of every screen you changed, at the usual size and a small one, and read every word on it before you say it's done. Don't wait for the user to find it.
- After a change to the app, open it with `demo.ps1`. Leave it open and say what to try. Don't move the mouse or open windows on the desktop while the user may be trying it.

**Code**

- Short comments in plain sentences that say why. Names say what it is in everyday words, as the ones that are there.
- Reuse what's there. A new crate needs a good reason.
- Nothing slow on the thread of the window, and no work while the app is idle.

## The last step of every change

The user asked for this on 27-12-2026. A change isn't done until what's new about it is written down, however small it was. Go through what you did and what the user said, compare it with this table, and write down whatever isn't there yet:

| New | Goes into |
|---|---|
| A rule for what the app does | `docs/REQUIREMENTS.md` |
| A control, a colour, a layout, a way to say something, a new kind of message | `docs/UI.md` |
| A file, a message between threads, a recipe, a variable, a trap that cost you time | `docs/CODE.md` |
| Something users see or can do | `README.md` |
| Something finished, planned, or not proven on a real PC | `docs/PLAN.md` |
| A decision or a wish of the user, also a no | the file it's about, or this one if it's about how to work |
| Where the project stands | the end of this file |

Correct what isn't true any more, and don't write the same thing in two files. Then tell the user in a line what you wrote down. If there was nothing new, say that.

## The five rules of the screens

All of them are in [docs/UI.md](docs/UI.md#rules). These are the ones that get broken first:

1. Nothing is said twice on one screen, and nothing explains what's obvious.
2. Buttons in a row are equally wide. The affirmative one is on the right, Cancel directly left of it, Delete at the far left.
3. Every colour, size and control comes from `src/ui/kit.rs`.
4. An error says what happened, why, and what to do: a `Trouble`, shown with `self.complain`. A toast is never an error.
5. Dark only, plain cards, full width, and a background that never moves.

## Where things stand

On 28-12-2026:

- 0.8.0 is out since 26-12-2026, with all eight phases of `docs/PLAN.md`. Most of what's new in it hasn't run on a real shop PC yet. If the user brings a log or a photo from one, compare it with what's unproven in there and take off what it settles.
- What the user asked for on 27-12-2026 is built on the branch `phases-1-2` and not released: tests that explain themselves and need nobody, a sync without gaps that says when it's needed, a bar at the bottom, and own window after a silent install that failed. It only ran against pretend PCs and drives. What's in it and what's unproven is in `docs/PLAN.md`.
- **Next:** what's left of choosing between silent and own window, at the end of `docs/PLAN.md`. The user didn't ask for it yet.
- `stats\installs.csv` on the user's drive has how long installs really took. When the user brings it, compare it with the estimates in `src/eta.rs`.
- Open since 0.6.0: SumatraPDF wasn't pinned to the taskbar on a shop PC. Only that run's log can say why, so don't guess.

**The user has decided against these. Don't bring them up again:** saving drivers and putting them back, lower estimates for apps that were never timed, a "Save changes?" question when an edit page is left, tests that need someone (keyboard, screen, sound, camera, USB and the like), and the temperature of the processor or the speed of the fan.
