# How the code hangs together

Where everything is, how the parts talk to each other, and what to touch for the usual kinds of changes. How a screen is made is in [UI.md](UI.md).

1. [In short](#in-short)
2. [Which file does what](#which-file-does-what)
3. [One frame](#one-frame)
4. [Threads and messages](#threads-and-messages)
5. [What's kept on the drive](#whats-kept-on-the-drive)
6. [How a run goes](#how-a-run-goes)
7. [What changes a PC](#what-changes-a-pc)
8. [Recipes](#recipes)
9. [Tests](#tests)
10. [Pictures of every screen](#pictures-of-every-screen)
11. [The demo](#the-demo)
12. [Variables for development](#variables-for-development)
13. [Releases](#releases)

## In short

- One exe in Rust, `PMInstaller.exe`, with nothing beside it that it needs. The C runtime is inside (`.cargo/config.toml`).
- The window is `winit`, the controls are `egui`, and the pixels come from our own code on the processor (`src/raster.rs`), because a fresh Windows has no graphics driver.
- Everything about Windows goes through `windows-sys`, `winreg`, or a PowerShell script that's inside the exe. There's no async runtime and no network library.
- All data is in the folder of the exe. Settings and lists are in one file, `apps.toml`.
- With the feature `dev` it's another program: no administrator rights, a pretend PC, the demo and the pictures. A build with `dev` is never given to anyone.

A new crate needs a good reason. Every one makes the exe larger and is another thing to trust on a customer's PC. Look at what Windows has first.

## Which file does what

Each file begins with a few lines about itself. Read those before changing one.

**The window and the drawing**

| File | What |
|---|---|
| `main.rs` | The window, its events, file dialogs (`answer`), the log of a crash |
| `raster.rs`, `art.rs` | Draws egui's triangles, and the halftone background |
| `screen.rs` | Fits the window on any screen |

**The screens,** in `src/ui`

| File | What |
|---|---|
| `mod.rs` | `App` with all state, `View`, `Msg`, `Dialog`, `receive`, and `ui`, which picks the page |
| `kit.rs` | Colours, fonts and every control |
| `pages.rs` | Apps, Commands, PC specs, Maintenance, logs, a run, both edit pages, and the helpers for layout |
| `work.rs` | What goes on in the background, the line at the bottom, going from page to page |
| `links.rs` | Download links and the page App updates |
| `starters.rs`, `commands.rs` | Add app, Add command |
| `parts.rs`, `drivers.rs` | Troubleshooting: the list, the tests and fixes, drivers |
| `cleanup.rs` | Clean up and speed |
| `shop.rs`, `bookmarks.rs` | Shop details with websites, wallpapers and the password, and bookmarks |
| `sync.rs` | The Sync card, its page, and what the line on the other pages says |
| `license.rs` | License numbers in blocks, and the small bar |
| `shots.rs` | Pictures of every screen, and the tests that click through the app |

**Apps and runs**

| File | What |
|---|---|
| `book.rs` | `apps.toml`: `Book`, `App`, `Command`, `Settings`, and `Folders` |
| `queue.rs` | The run itself |
| `steps.rs` | What comes after the installs |
| `installer.rs` | Kinds of installers, silent switches, exit codes, Windows' list of apps |
| `tasks.rs` | Adds an app, checks all files, copies them back |
| `files.rs`, `zips.rs`, `folder.rs` | Copying with SHA-256 and reading back, zips, files that were changed by hand |
| `portable.rs`, `startmenu.rs`, `taskbar.rs` | Portable apps, shortcuts, pins |
| `eta.rs`, `pc.rs`, `stats.rs` | How long it takes, how strong the PC is, `installs.csv` |
| `guard.rs` | Antivirus and the exclusion in Windows Defender |
| `source.rs`, `net.rs`, `starter.rs`, `update.rs` | Download links, HTTPS, the ready-made lists, new versions of this app |
| `shell.rs` | Runs PowerShell and cmd |
| `logs.rs`, `trouble.rs`, `when.rs` | Logs, errors in plain words, dates |
| `sync.rs` | Makes the main PC and the flash drive the same |

**The customer's PC**

| File | What |
|---|---|
| `shop.rs` | The contact card, and `Places`: where things go on a PC and how they come off again |
| `bookmarks.rs`, `profiles.rs`, `sites.rs`, `walls.rs`, `setup.rs` | Bookmarks, websites on the desktop, wallpapers, time zone and icons |
| `bloat.rs`, `speed.rs` | What can be removed, and the switches for speed |
| `specs.rs`, `specs.ps1`, `health.rs`, `power.rs` | PC specs, health of disks and batteries, charging |
| `devices.rs`, `drivers.rs` | Devices without a driver, and Windows Update |
| `check/` | Troubleshooting: `mod.rs` has the parts, the tests and what a result means, `slow.rs` why a PC is slow, `fix.rs` the steps, the others one kind of hardware each |
| `win.rs`, `icons.rs`, `pictures.rs` | Calls to Windows, icons of installers, pictures |

**Beside the code**

| | |
|---|---|
| `starter/apps.toml` | The ready-made apps. The app also reads it from GitHub, so a change on `main` reaches everyone without a release |
| `starter/commands.toml` | The ready-made commands. Only inside the exe, because they run as administrator |
| `starter/diagnostics.toml` | Scripts for tests and fixes. Only inside the exe too |
| `starter/icons` | One `.ico` for each ready-made app |
| `branding` | The user's icons for the program |
| `assets` | The font, and the halftone as data |
| `build.rs` | Puts icons, version and manifest into the exe |

## One frame

1. Something happens: the mouse, a key, a message from a thread, or a time egui asked for.
2. `Host::frame` in `main.rs` runs `App::ui`. That takes in messages (`receive`), then draws the page, the line at the bottom, a question and a toast.
3. egui's shapes become triangles, `Painter::paint` copies the background and draws them on it.

If nothing happens, nothing is drawn and the app uses no processor time. It's never more than 60 frames a second. egui is immediate: every frame builds the whole page from the state in `App`, so there's nothing to keep in step. Change the state, and the next frame shows it.

## Threads and messages

The thread of the window never waits for a file, the network or Windows. Work goes to a thread and comes back as a message:

```
App::spawn(|send| …)  →  send(Msg::Thing(result))  →  App::receive  →  changes the state
```

- `Msg` in `src/ui/mod.rs` has one variant for each kind of news. `send` also asks for a new frame.
- What can fail sends a `Result<_, Trouble>`.
- What can be cancelled gets an `Arc<AtomicBool>`, looks at it often, and stops.
- If an old answer could arrive after a new question, send a number along and compare it. `Msg::Compared` and `Msg::Glanced` do.
- Threads don't end in the order they were started in. Two that write the same file need a number too, so the older one can't take the place of the newer: see `saves` in `src/ui/parts.rs`.
- A run is the exception. It has its own thread and a `Run` behind a lock that the page reads. Hold that lock only for a moment, or the page stutters.

## What's kept on the drive

`Folders` in `book.rs` knows two places: `root`, the folder of the exe, and `work`, `C:\ProgramData\PM Installer\work`, for copies that are deleted again. What's in `root` is listed in [REQUIREMENTS.md](REQUIREMENTS.md#on-the-drive).

- `apps.toml` is `Book`. Every file and script on it has its SHA-256, which is compared right before it runs.
- An older version has to be able to read a newer list, and the other way round. So every field that's added has `#[serde(default)]`, and `skip_serializing_if` when it's usually empty.
- A switch that's usually on is stored by its opposite, such as `no_auto_update` and `scan`. So a list without it means the usual thing.
- Something that's shown to people has the day first. File names and `installs.csv` have the year first, so they sort.
- Sync reads `apps.toml` as plain TOML, and takes along whatever is in there. Another file beside it isn't synced. The rules are at the top of `src/sync.rs`.
- `sync.toml` is `Past`: the list as it was, the logs both had, the order of each list, and where the main PC keeps its folder. A second copy is in `logs\sync.toml.bak`.

## How a sync goes

1. `sync::others` finds the other side: flash drives, or the main PC for a copy that runs from a drive. `Msg::Drives` brings them.
2. `App::glance` compares the two in the background with `sync::look(…, touch: false)`, which must not change anything on either side. `Msg::Glanced` brings a `Waiting`. It runs again when a page opens after a `save()`.
3. The page compares with `touch: true`. That puts right what an earlier sync left halfway and a list that can't be read, and writes the records if there's nothing to do.
4. `Plan` has one `Item` for each thing that isn't the same. `why` says whether someone has to pick, `from` is the side that counts, and `trouble()` why it can't be copied.
5. `Plan::run` first makes sure that both lists are still the ones that were compared. Then it does one item after another. `Halt::Failed` ends it, and what only concerns one item goes into `left_out`.
6. `write_log` and `record` come last. What isn't the same on both sides by then stays in the record as it was before, so the next sync still sees who changed it.

Traps:

- Windows keeps what it just wrote in memory, so reading a file again proves nothing about the drive. `files::reread` goes past that.
- An item with a trouble still counts in `items`. `Plan::waits` leaves it out, or the blue line would ask for a sync that can't help.
- Exclusions for a sync go through `guard::exclude_too` and `include_these`, which leave alone what the user or a run has excluded.

## How a run goes

`App::install` checks the battery, `install_for_sure` the antivirus, then `Queue::start` does the rest on its own threads:

1. Copies each app from the drive to `work` and hashes it on the way. The files stay locked, so nothing can change them before they run.
2. Installs. `Kind::runs_beside_others` says which can go side by side, and `Pc::limit` how many. Those with their own window come last.
3. Looks at the exit code and at Windows' list of apps. Without proof the app is "Not confirmed".
4. Runs the commands.
5. Does the steps in `steps.rs`: bookmarks, shop details, websites, clock, icons, wallpaper, pins. One that fails never changes how an install went. After a cancel they still happen, apart from the pins.
6. Writes the log and `installs.csv`.

A test install from the edit page is only about that app: no steps, no pins.

## What changes a PC

This is the part where mistakes hurt a customer.

- Everything that's put on a PC or changed there goes through `Places` in `src/shop.rs`. It knows the folders and the registry, and in a development build it's a pretend PC in a folder.
- Before something is changed, what was there is written down with `Places::note_down`. `Places::clear` puts it back, which is what Remove from this PC does.
- What belongs to a person, such as the desktop, is only touched if `Places::mine` is true. Otherwise the PC is used by another account than the administrator's.
- Troubleshooting asks `Here` in `src/drivers.rs` about the hardware, which is a pretend one too.
- Something new that changes Windows has to follow both, or a test would change the PC it runs on.

## Recipes

**A setting.** A field in `Settings` in `book.rs` with `serde(default)` and `skip_serializing_if`, a switch on its card ([UI.md](UI.md#cards-in-maintenance)), and `self.save()`. Sync takes it along. Give it a name for people in `name` in `src/sync.rs`. If it's about one side only, add it to `OWN` there.

**A field of an app.** In `App` in `book.rs`, with a default. On the edit page in `edit_app_page`. A word for it in `called` in `src/sync.rs`. If a run finds it out by itself, name it in `LEARNED`.

**A list of things.** Each entry has an `id` from `book::new_id`, and its files are in `<list>s\<id>`. Then sync works without a change. Give it a picture in `picture` in `src/ui/sync.rs`.

**A ready-made app.** An entry in `starter/apps.toml` and an icon in `starter/icons`. The link always has to give the newest installer from its maker. Try the silent switches on a real PC first. No release needed.

**A ready-made command.** An entry in `starter/commands.toml`. It runs as administrator on customers' PCs, so it has to say what it does, end with a proper exit code, and be safe to run twice. Exit code 3010 means that the PC has to restart. If one is dropped, add it to `RETIRED` in `src/starter.rs`, so it leaves the lists it's on.

**An installer nobody recognises.** `Kind` in `installer.rs`: its name, how `detect` finds it, its switches, `runs_beside_others`, and what its exit codes mean in `exit_code` in `trouble.rs`. If you aren't sure that it can be silent, let it open its window.

**An exit code or a Windows error without words.** One line in `trouble.rs`.

**A step after the installs.**
1. A variant of `Which` in `steps.rs`, with its name and what it says while it works.
2. What it needs in `Extras`, filled in `install_for_sure` in `src/ui/mod.rs`.
3. Its place in `Extras::plan`, and what it does in `Extras::go`. It gives back `Came::done` or `Came::left`, or a `Trouble`.
4. Its icon in `Entry::step` in `pages.rs`.
5. `Step::shown` decides if it has a row. Usually only when it failed, because nobody waits for it.
6. How it's undone, in `Places::clear`.

**A part of the PC in Troubleshooting.**
1. A variant of `Part` in `src/check/mod.rs`, in `ALL` and `ORDER`, with its name, icon and `owns`, which tells its devices. It has to work without anyone doing something.
2. Its test in `check::run`. It only looks, and gives back `Outcome::good`, `caution`, `bad` or `untested` with what was found, in a few words that fit a tile. `.so(means, todo)` adds what that means and what to do, without a full stop at the end. `.with(lines)` adds what was measured.
3. Judge in a function of its own that gets the numbers, such as `one_disk`, so a test can try all of them. `explains` in the tests checks that none is left unexplained.
4. What helps in `fix::steps`, gentlest first. A step that loses something has a question in `ask`. Then `after` and `hopeless`.
5. What it says on the pretend PC, in `src/check/pretend.rs`, and in `check::sample` for the pictures.

**An app that Clean up can remove.** Its exact package name in the list in `src/bloat.rs`. What's never on it is in [REQUIREMENTS.md](REQUIREMENTS.md#clean-up).

**A page, a card, a question, an error.** [UI.md](UI.md).

## Tests

    cargo test --features dev

Always with `dev`. Without it the tests of the screens aren't there, and `Places` is the real PC.

- They run side by side, so each has its own folder in the temp folder, with the number of the process in its name.
- They share Windows' list of apps, because `PM_INSTALLER_UNINSTALL_KEY` counts for the whole process. A test that adds to it, or looks at what's new in it, takes `queue::tests::LIST` first.
- GitHub runs all of them in one process, so do that before a release too. Running them in parts hides tests that disturb each other.
- They never change the PC they run on: not its desktop, wallpaper, time zone, taskbar, browsers, drivers, Defender or apps. They never go online either. `demo::web` stands in for websites.
- Don't write a file that's named like one of Windows' own programs. A test that wrote an `explorer.exe` was frozen, most likely by the antivirus.
- On a PC with an antivirus, `updates_only_the_installer` fails now and then, because an `INSTALLER.NEW.tmp` that the app doesn't make is there for a moment. `a_drive_pulled_out_in_the_middle_is_put_right` failed once because something held on to a file in `one.old` for longer than `files::clear` waits, which the app puts right at its next start. With less than about 2 GB free on Windows' disk `a_whole_run` fails, because installs then run straight from the drive. Neither happens on GitHub.
- Don't start the tests twice at the same time. `one_click_does_everything` uses the pretend PC of development builds, and there's only one of it.
- GitHub's PC has four cores, so other tests run beside each other there. `--test-threads 4` comes close to it.
- Those marked `ignore` look at the real PC, and only look.
- Tests are named like sentences: `save_waits_for_a_change`.

**Clicking through the app** is at the end of `src/ui/shots.rs`. `Hand` is a mouse for an app without a window, always at 1000 x 680:

```rust
let (mut app, mut hand, _) = long_app("things");
app.go(View::Commands);
hand.wait(&mut app);                 // until everything has moved into place
hand.click(&mut app, 892.0, FOOT);   // the right button at the bottom
hand.press(&mut app, Key::Escape);
hand.answer(&mut app, 595.0);        // the right button of a question, 404 is the left one
until(&mut app, &mut hand, &|a| a.queue.is_some());
```

The places are real points on the page. A change to a layout can break a click somewhere, so take the new place from a picture.

## Pictures of every screen

There's one of every screen in every state, drawn without a window. Look at them instead of opening the app.

```powershell
cargo build --features dev
$env:PM_INSTALLER_SHOTS = "$PWD\target\shots"
$env:PM_INSTALLER_ONLY = '01,25'
Start-Process target\debug\PMInstaller.exe -Wait
Remove-Item Env:PM_INSTALLER_SHOTS, Env:PM_INSTALLER_ONLY
```

Or in a Unix shell:

```bash
cargo build --features dev
PM_INSTALLER_SHOTS=target/shots PM_INSTALLER_ONLY=01,25 ./target/debug/PMInstaller.exe
```

- `PM_INSTALLER_ONLY` takes the beginnings of the names. Without it all of them are drawn.
- `PM_INSTALLER_SIZE=760x560@1` draws them at another size and scaling.
- In a Unix shell it also prints how long a frame takes. A page should stay at a few milliseconds.

| Names | What |
|---|---|
| 01 to 67 | Apps, commands, runs, questions, errors, maintenance, specs, zips, logs |
| 68 to 86 | Links, updates, ready-made apps |
| 87 to 99 | Bookmarks, steps after a run, small windows |
| A, H | License numbers, whole and in blocks |
| B | What's shown while something else goes on |
| C | Folders changed by hand, closing |
| E | Sync |
| F | Shop details, wallpapers, password |
| G | Commands |
| I | Drivers |
| J | Clean up and speed |
| K, L | Troubleshooting: the list and the fixes, and what results look like |

A new screen gets its own, in `save_all`. Give each state that looks different one, and one at 760 x 560 and at 456 x 900:

```rust
shoot(dir, "M0-things", normal, 1.0, None, f, |a| a.view = View::Commands);
shoot(dir, "M1-tiny-things", (456, 900), 1.0, None, f, |a| a.view = View::Commands);
```

The last part puts the app in the state for it. In place of the `None` before `f`, a mouse can be somewhere: `Some(Pos2::new(200.0, 250.0))`.

The pictures in `docs/screenshots` are for the README. Nothing on them may be about a real person, shop or PC.

## The demo

`demo.ps1` builds with `dev` and opens the app with a pretend drive, PC, flash drive, antivirus and GitHub (`src/demo.rs`). Some of its apps fail on purpose. Closing it deletes everything it made.

A new feature that someone has to try needs something to try in there.

## Variables for development

Only a build with `dev` looks at these.

| | |
|---|---|
| `PM_INSTALLER_SHOTS` | Draw the pictures into this folder and end |
| `PM_INSTALLER_ONLY`, `PM_INSTALLER_SIZE` | Which pictures, and how large |
| `PM_INSTALLER_ROOT` and `PM_INSTALLER_WORK` | Both together: the folder with `apps.toml`, and the one for copies |
| `PM_INSTALLER_PC` | The folder that stands in for the PC |
| `PM_INSTALLER_FLASH` | The folder that stands in for the flash drive. Several are split by `;` |
| `PM_INSTALLER_UNINSTALL_KEY` | The registry key that stands in for Windows' list of apps |
| `PM_INSTALLER_UPDATE_FROM` | Another address for new versions |
| `PM_INSTALLER_SCREEN` | Pretend the screen has this size, such as `800x560` |
| `PM_INSTALLER_OWN_ICONS` | The demo shows no app under the icon of another |

## Releases

Only when the user says so.

1. Set the version in `Cargo.toml` and build once, so `Cargo.lock` has it too.
2. Commit to `main` and push.
3. When the tests on GitHub have passed, push a tag with the same number: `v0.9.0`. `.github/workflows/release.yml` compares the two, tests, builds and publishes `PMInstaller.exe` with `latest.toml`.

Every copy of the app that's online finds the release by itself and takes it the next time it's closed. So a broken one reaches customers' PCs, and can only be replaced by a newer one.
