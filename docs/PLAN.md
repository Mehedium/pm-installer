# Plan after 0.7.0

Agreed with the user on 26-12-2026. One phase per chat, in this order, because most phases change the same files.

| Phase | What | State |
|---|---|---|
| 1 | Quick fixes | Done on 26-12-2026, released in 0.8.0 |
| 2 | Sync between the main PC and the flash drive | Done on 26-12-2026, released in 0.8.0 |
| 3 | Shop and PC setup | Done on 26-12-2026, released in 0.8.0 |
| 4 | Commands and license copying | Done on 26-12-2026, released in 0.8.0 |
| 5 | PC specs and battery | Done on 26-12-2026, released in 0.8.0 |
| 6 | Drivers | Done on 26-12-2026. Saving and putting back was taken out again in phase 8 |
| 7 | Bloat remover and speed | Done on 26-12-2026, released in 0.8.0 |
| 8 | What the user changed after trying it, and Troubleshooting | Done on 26-12-2026, released in 0.8.0 |

The rules for working on it are in [AGENTS.md](../AGENTS.md).

## Phase 1: Quick fixes

1. **Three apps side by side** at the usual window size (1000 wide), in every list that uses `grid` in `src/ui/pages.rs`. Its least tile width is 320 and has to be about 300. Smaller windows keep two. Long names must still be readable beside Edit and the checkbox.
2. **Add app hides what's already on the list** (`starters_page` in `src/ui/starters.rs`). If nothing is left to pick, say so and leave Add by hand.
3. **Save stays grey until something changed**, on all four edit pages: app, command, shop details, bookmarks. `src/ui/work.rs` already knows what's unsaved.
4. **Open Folder** beside Replace on the edit page of an app. It opens the app's own folder in `apps` in Explorer. Files changed there no longer match their stored SHA-256 and would be refused at install, so the page notices added, changed and deleted files when the user comes back, names them, and Save takes them in. Nothing is taken in without Save.
5. **Dates as DD-MM-YYYY and times in 12-hour form** everywhere a person reads them: logs, PC specs, dialogs, the text inside new logs. Names of log files and `stats\installs.csv` stay year first, so they sort and old ones still open. `logs::list` sorts by the text of `when`, so that needs its own sortable value. Durations such as 1:24 stay.
6. **Maintenance cards with a switch** look unbalanced: antivirus, shop details and PM Installer's own version (`antivirus_part`, `shop_part`, `update_part` and `Part` in `src/ui/pages.rs`). The switch hangs in the corner under a much wider button, and the space above and below the row differs. Give all cards one layout with even spacing and one axis for button and switch. Show the user a before and after.
7. **Bookmarks and shop details have no row in a run** unless they fail. Then the row is there with its reason and Try again. While they work, the run says it's almost done. The log still has both. Taskbar pins and Windows Defender keep their rows.
8. **Cancelling still applies bookmarks and shop details.** Cancel all stops the installs, then applies both, then ends. The same when the window is closed during a run. It also happens if no app was installed yet. Pins stay skipped after a cancel. A run with only commands and a test install still do none of it.

What later phases need to know:

- `src/when.rs` turns dates and times into what people read. Anything new that shows one uses it. What has to sort stays year first; a log has `stamp` for that and `when` to show.
- `src/folder.rs` compares an app's folder with its saved files. It touches nothing itself. Phase 2 can use it to see what was changed by hand on one side.
- An app's files only change through Save, an update or the file check's Copy back. Sync has to put the files and their SHA-256 in `apps.toml` in place together, and it has to wait while an edit page has changes that aren't saved (`App::unsaved`).
- What comes after the installs is a `Step` in `src/steps.rs`. `Step::shown` says whether it has a row, and `Extras::go` is told whether the run was cut short. The desktop websites and Windows setup of phase 3 need both decided: probably no row unless they fail, and done after a cancel like the shop details.
- Every card in Maintenance with a switch uses `Part::room` and `Part::switch` in `src/ui/pages.rs`. A new card or switch gets the right layout from those.
- Lists have three columns at the usual size, so a tile is 308 wide. `named` in `src/ui/links.rs` puts a long name on two lines.
- `Dialog::CloseWhileBusy` ends a run through `App::end`. Anything new that goes on after a run has to be over before `Run::over` is set, or closing won't wait for it.
- Only a shop PC can show whether the bookmarks and the contact card really arrive after a cancel and after closing the window, on a fresh Windows.

## Phase 2: Sync

How it's used: the user edits apps almost only on the main PC, and there's one flash drive. Logs, install data and learned times come from the flash drive.

1. A **Sync** button in Maintenance on the main PC, when a flash drive with PM Installer on it is plugged in. The app finds the drive by itself, whatever its letter.
2. Both copies keep a record of how things were at the last sync. Each side is compared with that, never by clock, because the clocks of customer PCs are often wrong.
3. **Logs and install data:** both sides end up with all of them. A log that was deleted on one side since the last sync goes on the other too.
4. **Apps with their files, commands, bookmarks, shop details and settings:** a change on one side goes to the other. If the same item changed on both, the user picks one.
5. What a run learns by itself (usual times, names in Windows' app list, drive speed) is merged quietly and never counts as an edit.
6. The first sync has nothing to compare with. The main PC's version counts, and anything that's only on the drive is listed to keep or drop.
7. Before it starts, it shows what will be copied and deleted, and how large it is. Files are copied beside the old ones, checked by SHA-256, then swapped. A drive pulled out halfway leaves both sides usable.
8. A newer version of the program goes to the other side as well.
9. It's built so that data added in later phases is carried along without extra work.

Until this is on both sides, in a release: edit apps only on the main PC, and don't delete logs on either side.

What later phases need to know:

- `src/sync.rs` compares and copies, `src/ui/sync.rs` is the card and the page. It reads `apps.toml` as plain TOML, so most new data needs nothing from it:
  - **A list whose entries have an `id`** (`[[wallpaper]]`) is compared entry by entry. If an entry has `files` with `path`, `size` and `sha256`, those lie in a folder named after the list with an s, then the id: `wallpapers\<id>`. The hashes are stored, so nothing large is read again to compare it.
  - **Any other table or list** is compared as one thing, together with all files in the folder of the same name. Their files are read each time, so keep it small. Nothing uses this yet.
  - **A setting** in `[settings]` counts by itself.
  - Anything outside of that, such as another file beside `apps.toml`, isn't synced.
- What a run learns by itself has to be named in `LEARNED` in `src/sync.rs`, and a setting that belongs to one side only in `OWN`. Otherwise it counts as a change.
- New fields show as plain words in the page through `called` in `src/sync.rs`, and new kinds of items get their picture in `picture` in `src/ui/sync.rs`.
- The password of phase 3 lies in `apps.toml`, so it goes along by itself.
- `sync::mend_all` runs when the app opens and puts right what a pulled out drive left halfway: folders ending in `.new` or `.old`. Don't use those endings for anything else.
- `App::syncing` is true while it copies. Everything that asks `App::wait` waits for it.
- Tests and demos never look for real drives. They get a pretend one from `PM_INSTALLER_FLASH`, or set `App::sync.found`.
- Only the real flash drive can show: that it's found and noticed when it's plugged in or pulled out, how long the first sync takes, what happens when it's pulled out halfway, and that the program on it is replaced.

## Phase 3: Shop and PC setup

1. **Lock.** Shop details, the desktop websites and the wallpapers are behind a password. It's kept in `apps.toml` on the user's drive, not in the program, since others use the program too. Empty means no lock. The user types it in once. Entering it unlocks until the app closes. It's a light lock on purpose: plain text is fine.
2. **Desktop websites.** A list on the shop details page, each with a name and address. Every PC gets an icon on the desktop that opens the site in the default browser. The site's own icon is fetched when it's added and kept on the drive, so it works offline later. Without one it gets a plain icon.
3. **Windows setup during a run.** Each had a switch. Since phase 8 both always happen:
   - the time zone is set to Dhaka (`Bangladesh Standard Time`), and the clock is synced if the PC is online. One shop PC was exactly 14 hours behind, which fits Windows' US Pacific zone. A wrong BIOS clock can only be put right online, so the log says what the clock shows.
   - This PC and Recycle Bin are shown on the desktop. If the PC belongs to another account than the administrator's, this is left alone, as with pins.
4. **Wallpapers.** A set of pairs, each with one picture for the desktop and one for the lock screen. Every PC gets one pair, picked at random. One pair is enough. The switch starts off. The pictures come from the user.
   - The desktop also works on Windows that isn't activated.
   - The lock screen is uncertain on Home, Pro and PCs that aren't activated, and the usual way may stop the customer from changing it. Test it on a shop PC first. If it can't be done without locking the setting, tell the user before building it in.
5. All of it can be removed again with Remove from this PC, like the shop details today.

What later phases need to know:

- `src/setup.rs` puts Windows right, `src/sites.rs` does the websites, `src/walls.rs` the wallpapers, `src/pictures.rs` reads any picture at any size. Their pages and the lock are in `src/ui/shop.rs`.
- What was there before is written down on the PC through `Places::note_down` in `src/shop.rs`, and `Places::clear` puts it back. Anything new that changes a customer's Windows does the same, so Remove from this PC covers it. The speed switches of phase 7 need this.
- `Places::mine` is false when the PC is used by another account than the administrator's. Whatever is personal, such as the desktop, is left alone then. `Places::personal` opens that account's part of the registry, and a pretend one in tests.
- A new step after the installs is a `Which` with a function that gives back `Came`: done, or nothing to do, each with a line for the log.
- The clock can be put right with `setup::clock`. The command "sync the clock" of phase 4 can use it instead of a script.
- A page or switch behind the password goes through `App::enter` with its own `Behind`.
- Websites and wallpapers are lists with an `id`, so sync takes them along like apps.
- The time zone and the desktop icons are on for everyone who uses the public program, and since phase 8 there's no switch. The README says so.
- The lock screen is set the way Settings does it, never through the policy that locks it. Only a shop PC can show whether Windows accepts that on Home, on Pro and when it isn't activated. If it doesn't, ask the user whether to keep the lock screen picture at all.
- Only a shop PC can show the rest too: the time zone and a clock that's far off, both icons without a restart, a website in the default browser, the desktop picture after a restart, and that Remove from this PC brings everything back.

## Phase 4: Commands and license copying

1. **From click to the command's own window faster.** That's the delay the user means: press Run, then wait until the cmd window appears. Measure first, on the user's slow command, how much is PowerShell starting and how much is the command itself.
   - The app does almost nothing before PowerShell starts. On the dev PC, PowerShell takes about 0.22 s and cmd about 0.02 s. Weak PCs need much longer.
   - Keep one PowerShell ready in the background from the moment the Commands page opens, and end it when it isn't needed. It must use no processor time while it waits.
   - A command can be of type cmd, which skips PowerShell.
   - What a command downloads before it opens its window can't be made faster by this. Say so if that's most of it.
2. **Show output while a command runs**, not only at the end (`run_command` in `src/queue.rs`).
3. **Ready-made commands** to pick from, like the ready-made apps:
   - Repair: Windows files, disk check, Windows Update reset, network reset, stuck printer queue
   - Check: BitLocker status, the Windows key stored in the BIOS, recent blue screens, startup apps
   - Do: restart into BIOS, memory test at the next start, free up space, sync the clock
4. **License number in blocks.** A switch beside the license number of an app: copy in blocks. `3627-73387-38383` becomes three blocks.
   - Copy takes the next block each time. Blocks that were copied have another colour, and the next one is marked. After the last it starts over.
   - A click on a block copies that one.
   - Copying shrinks the app to a small bar that stays on top, with the blocks and a button back to the full window. The user agreed to this instead of minimizing.
   - Without the switch the whole number is copied, as now.

Added by the user while it was built: only the time from the click until the command's own window opens counts. How long someone then sits in that window is up to them and appears nowhere.

What was measured on the dev PC:

- An empty cmd takes 0.04 s and an empty PowerShell 0.25 s. The first download inside PowerShell needs another 0.1 s for loading what it uses.
- With a PowerShell that was kept ready, a script begins 5 ms after the click, and that first 0.1 s is mostly gone too. It holds about 65 MB while the Commands page is open and uses no processor time.
- The user's slow command downloads a script and runs it, which then opens a cmd window. It was at 8 to 17 seconds and more in the shop's data, though that included the user's time in the window. PowerShell's start is a small part of it, so most of the wait is probably the download, which nothing here can shorten. From this version on the log splits the two: "Its window opened after 6.2 s. PowerShell needed 0.4 s of that to start".

What later phases need to know:

- `shell::command` runs a script with PowerShell or cmd and tells what it prints on the way. `shell::Ready` is the PowerShell that's kept ready; `App::keep_ready` starts and ends it. A page of phase 6 or 7 that needs PowerShell at once can use the same.
- `Program::start_with` in `src/win.rs` gives a program only its own output and no keyboard, so a script with `pause` doesn't hang. `Program::opened` says whether it has a window of its own.
- Exit code 3010 from a command means that the PC has to restart. The run then says so at the end, as after an installer.
- Ready-made commands are in `starter/commands.toml`, only inside the app and never fetched, since they run with administrator rights. The user asked for all of them on the list from the start, and for more troubleshooting ones than planned. Since phase 8 only two are left there, and the scripts of the others are in `starter/diagnostics.toml`. `starter::stock` puts them there once, and `ready_made` in the settings says that it did. One that's added to the file later only shows up behind Add command. In a demo `demo::harmless` replaces their scripts. A new one needs a pretend script there too, or it does nothing in the demo.
- `eta` ignores commands that never ran before and those with their own window, so a run shows no time left while one of them is at work.
- `src/ui/license.rs` has the blocks and the bar. `App::is_bar` turns the window into the bar, and `Host::reshape` in `src/main.rs` does it. Anything that opens a dialog brings the full window back by itself.
- Two items in one row of the edit page of an app depend on what's before them (`before` in `edit_app_page`), so that a switch never moves away under the mouse. Keep that when adding something there.
- Only a shop PC can show: how long the user's slow command takes until its window opens now, what each of the ready-made repairs does (on the dev PC they only ran against stand-ins for Windows' tools), the BIOS key and BitLocker on a laptop that has them, and the bar above a real installer.

## Phase 5: PC specs and battery

Start with a mock-up for the user, then build.

1. **Fixed order**, the same on every PC: processor, memory, disks, graphics, screen, Windows, PC, battery, network. What's missing leaves no gap. Today each tile goes to the shortest column (`specs_page` in `src/ui/pages.rs`), which is why they move around.
2. **One card per disk**, all with the same layout: name and kind, model, health, space. The disk with Windows first, then other SSDs, hard disks, USB drives.
3. **Simple view and detailed view**, with a switch. Simple is the default: the name, the few facts that matter and what's wrong. Keep the themed look.
4. **Health bar** with three zones, Bad, Caution and Good, and a marker for where this one is. SSDs from their wear. Hard disks report no percentage, so theirs comes from bad, waiting and unreadable sectors. A disk that doesn't report gets no bar and says so.
5. **Battery:** health bar, capacity when new and now, charge cycles, watts in or out, voltage, time left, maker, type, and its date where it gives one. What a battery doesn't tell is left out.
6. Copy gives the same order and all details.

Decided by the user: built like the mock-up. A USB flash drive is highlighted, since it's only plugged in for now and mostly there to install software from.

What later phases need to know:

- `src/health.rs` turns the counters of disks and batteries into sections like those of `src/specs.ps1`; `win::smart` and `win::batteries` ask for them. Neither needs administrator rights or changes anything. `blocks` in `src/specs.rs` puts everything in words, order and zones.
- Each disk is asked in its own thread, and one that hangs is left out 5 seconds after the script is done.
- A new kind of card is another `add` in `blocks`, in the place where it belongs. `brief` is its line in the simple view, and `Row::matters` says which rows are there too.
- `kit::zones` draws the health bar and `kit::CAUTION` is the yellow. Phase 6 and 7 can use both.
- For phase 6: a graphics card without a driver is already found through its Device Manager code (28 for none), and network adapters without one are simply missing. For phase 7: what's needed to say that an SSD or more memory would help is in `disk` and `ram`.
- On the dev PC the real numbers of two NVMe SSDs and two hard disks were read. It has no battery and no SATA SSD.
- Only a shop PC can show: everything about a real battery, on the charger and off it; the life of SATA SSDs by maker (Samsung, Crucial and Kingston are the common ones), compared with a tool such as CrystalDiskInfo; a hard disk that really has bad sectors; and laptops whose disk is behind Intel's RAID controller.

## Phase 6: Drivers

A page listed devices without a working driver, saved drivers before a wipe, put them back after, and asked Windows Update for the rest. The user tried it and won't use the saving part, so phase 8 took it out completely, with the library, the zips and the reader for `.inf` files. It was never released. Don't bring it back.

What stayed is now the part "Drivers" under Troubleshooting:

- `src/devices.rs` lists devices and says what's wrong with each. `src/drivers.rs` asks Windows Update. The page is `src/ui/drivers.rs`.
- A development build refuses to install any driver on a real PC. Tests and the demo use a folder that stands in for one, `Pretend`.
- Drivers must never be on the list of what Clean up removes.
- Only a shop PC can show: Find online after a wipe, and USB tethering on a fresh Windows.

## Phase 7: Bloat remover and speed

1. **A page to tick what to remove.** Nothing goes by itself or during a run. Preinstalled apps go for this user and for new ones. Trial antivirus goes through its own uninstaller. Store, Defender, drivers and what Windows needs are never on the list.
2. **Speed:** startup apps, visual effects and disk space, each with a switch and a way back.
3. No registry cleaning, and Windows Update, Defender and services stay on.
4. If the PC has a hard disk or 4 GB of memory, the page says that an SSD or more memory would help most.

What to know:

- `src/bloat.rs` has the list of what can be removed, `KNOWN` for packages and `SECURITY` for makers of antivirus programs. `src/speed.rs` has the switches. The page is `src/ui/cleanup.rs`, the second entry in `BUILT_IN`.
- Anything that isn't on `KNOWN` never shows up. A test holds the packages that have to stay. HP Support Assistant and Dell SupportAssist were left out because they also bring drivers.
- What a switch changes goes through `Places::note_down` first, so Remove from this PC covers it. A note with nothing left in it is deleted.
- Cancel puts a file in the work folder that the script looks for between two apps. The script is never ended in the middle of one.
- A development build only starts uninstallers from the folder of the pretend PC, and only changes that PC's part of the registry.
- `cargo test --features dev -- --ignored --nocapture what_this_pc` prints what a real PC would be offered. It only reads.
- Only a shop PC can show: that the apps really go on Windows 10 and 11 and stay away for a new account; the uninstallers of McAfee and Norton; that the taskbar and open windows take on fewer effects without signing out; that a startup app that was turned off stays off after a restart and shows the same in Task Manager; the smaller hibernation file on a desktop; and all of it with an ordinary account signed in.

## Phase 8: After trying it

The user tried the demo of all seven phases on 26-12-2026 and went through this list point by point.

1. **Small changes.** A hard disk and an SSD have different icons. Four ready-made commands are gone: printer queue, search index, clock, restart into the BIOS. Startup apps is only under Clean up now, and BitLocker and the Windows key are in PC specs.
2. **Time zone, clock, This PC and Recycle Bin** always happen in a run, without a switch.
3. **Shop details and wallpapers** share one card and one page, with one Save. The password is asked once.
4. **No driver backups**, see phase 6.
5. **Four tabs:** Apps, Commands, Troubleshooting, Maintenance.
6. **Troubleshooting:** 23 parts, each with a test and a fix. The other ready-made commands became steps and tests there. 11 of the parts went again on 28-12-2026.
7. **Charging:** live in PC specs, a full test under Troubleshooting, and a question before an install on a low battery.

What to know:

- `src/check/mod.rs` has the parts and their tests, `src/check/fix.rs` the steps, `starter/diagnostics.toml` their scripts. `plug.rs`, `radio.rs` and `strain.rs` ask Windows for one thing each. `src/check/pretend.rs` stands in for all of it in tests and the demo.
- `src/ui/parts.rs` is the list, the page of a part and the chain of a fix.
- `Here(None)` is this PC, `Here(Some(folder))` a pretend one. In a development build `Step::run` never reaches the real step, whichever it is.
- Windows' libraries for a test are opened through `win::Library` when it starts. Don't link one that an N edition or an old Windows 10 may not have.
- Troubleshooting made the release exe 0.2 MB larger, 11.8 MB in all, and the launch no slower: 47 ms, with the same libraries as before. Keep it that way.
- `Did::idle` is a step that had nothing to change. It goes on to the next one without asking.
- `starter::retire` takes unchanged old ready-made commands off existing lists.
- What a charger is judged by was chosen here, not by the user: below 80% only, a quarter of the battery's size per hour is normal, under a tenth very slow (`src/power.rs`). So is the 30% for the question before an install.
- The processor's temperature and the fan are out for good: both need a driver in Windows' kernel.
- Only a real laptop can show: every fix that changes something, since here they only ran against stand-ins; Wi-Fi with Location off on Windows 11 24H2; Bluetooth; a real battery and its watts; and a disk that's failing.

## To talk about with the user after the last phase

- **Old InstallShield installers that pretend to work.** On a shop PC with 0.7.0, Photoshop CS and Illustrator 10 were set to install silently, ended after 1.6 seconds with a success code and installed nothing. The run said "Not confirmed". Discussed and built on 2026-12-26: both are older InstallShield setups without an MSI, which need a recorded `setup.iss` to be silent. "In its own window" failed too, because the app still passed the silent switches. Now it never does, and such setups are recognised when they're added and open their own window. Still to be proven with both on a shop PC.

## Asked for on 27-12-2026, built on 28-12-2026, released in 0.9.0

1. **No tests that need someone.** Keyboard, Touchpad, Mouse, Screen, Sound, Microphone, Camera, USB, HDMI, Headphone jack and Card reader are gone with their fixes, and so is "Check the plug". The other 12 parts stay.
2. **A result says what it means,** how good or bad it is and what to do.
3. **Slow PC finds the reason:** heat, disk, free space, memory or startup apps.
4. **Sync covers what was found missing:** emptied logs, installers that are missing or cut off, several drives, a damaged record or list, a file in use, what's left out, the order of the apps, reading back, Windows Defender, FAT32, and a log of every sync.
5. **A sync that's waiting gets attention,** also in the copy on the flash drive while it runs on the main PC.
6. **The line at the bottom is a solid bar.**
7. **Own window** on the row of an app that failed silently.
8. **License number** sets an app to its own window.

Chosen here, not by the user: what counts as Caution or Bad in `src/check/mod.rs` and `slow.rs`, such as 200 MB/s for an SSD, 50% for Wi-Fi, 250 ms for the internet, 6 startup apps and a tenth of free space.

Only proven with pretend drives and PCs. What a real one has to show:

- The blue line when a drive is plugged in, and how long comparing takes on a slow stick.
- The copy on the drive finding the main PC. It needs one sync with this version first, started on the PC.
- Reading back from a real stick, how much longer a sync takes with it, and the exclusion in Windows Defender while installers are copied.
- The size limit of a real FAT32 drive, and two real drives at once.
- Slow PC on a PC that's really slow, and results of real disks, batteries and networks.
- Own window after a silent install that really failed.

## Next: a better first guess between silent and own window

The app chooses by the type of installer when one is added. The user saved four ideas for more on 26-12-2026. Learning from a failed install and going by the license number are built, see above. These two are left:

1. **Recognise more types**, such as Advanced Installer and Wise.
2. **Look it up in winget's catalog**, which lists silent switches for many apps. It needs the internet when an app is added, and won't know very old ones.

## To try in the demo after the last phase

Asked for on 27-12-2026:

- Every page has the blue line, because the pretend flash drive isn't the same. Click it, pick one for each thing in both, then Sync. The line is gone afterwards.
- Troubleshooting, Disk, Slow PC or Internet: Test, and read what the result means.
- Install Adobe Reader (fails), then press Own window on its row.
- Edit an app that installs silently and turn on License number. It goes to its own window, and back when it's turned off.
- While something installs, open another tab and look at the bar at the bottom.

Phase 4:

- Commands: run "Opens its own window". Its row stops counting when the window opens, however long that stays open.
- Delete What fills the disk, then press Add command: it's offered again.
- Add command with nothing deleted: write one for cmd.
- Apps, AnyDesk, Edit: "Copy in blocks" beside the license number.
- Install AnyDesk and press Copy next on its row. The window turns into the bar: copy the next block, click one that was copied, drag the bar elsewhere, then Full window. It always opens at the top of the screen, in the middle.

Phase 5:

- Commands, PC specs: this PC's own disks with their health bars, in the simple view.
- Switch to Detailed and back. The order stays the same.
- Plug in a flash drive and press Read again: its card is last among the disks, lighter and with a blue icon.
- Press Copy in the simple view and paste it somewhere: all details are there.

Phase 7:

- Commands, Clean up: nothing is ticked. Tick a few apps and People, then Remove. People can't be removed and says why.
- Press Cancel while it removes several: the one it's at is finished first.
- Speed: use every switch, turn some back, leave the page and open it again.
- Leave some switched, then Maintenance, Shop details, Remove from this PC. All switches are back as they were.

Phase 8. The demo is a pretend laptop with faults:

- Troubleshooting, Test everything: it runs by itself. Then Copy report, and paste it somewhere.
- Internet, Fix: it stops at the proxy, the step that helps. Bluetooth, Fix: it's turned on.
- Windows Update, Fix: it asks before the reset.
- Drivers, Find online: one driver is found, one fails, and one has none to find.
- Commands, PC specs: the battery charges slowly, and its numbers move while the page is open.
- Maintenance, Shop details: Details and Wallpapers, with one Save.
