# PM Installer requirements

A small Windows app for a repair shop. It runs from a flash drive, and installs the ticked apps on a customer's PC.

## Target PCs

- Windows 10 and 11, 64-bit only.
- Often a fresh Windows install: no graphics driver, no Visual C++ runtime, no internet.
- Mostly weak laptops with 4-8 GB RAM.

The app therefore draws its window with the CPU only, needs nothing installed first, works fully offline, and does no work while idle.

## On the drive

    PM Installer.exe
    apps.toml      the list of apps, commands, bookmarks and settings
    bookmarks.html the bookmarks, for browsers that only take them by hand
    apps\          one folder per app
    logs\          one file per run, sync and report of the tests, plus backups of apps.toml and sync.toml
    shop\          the shop's logo
    websites\      the icon of each website that goes on the desktop
    wallpapers\    one folder per pair of pictures
    stats\         installs.csv, one line per install
    sync.toml      how both sides were at the last sync

One folder, copied anywhere, on any drive letter.

## Apps

1. Tick apps and install them all.
2. Add, edit and delete apps inside the app. An app comes from the ready-made list, from a link or from a file the user picks.
3. Presets such as Home and Office tick a set of apps. One button above the list ticks or unticks all of it.
4. Silent switches are filled in for installer types the app recognises. Anything else opens its own window.
   - An older InstallShield setup, which runs its own script and has no MSI, can only be silent with its answers in a `setup.iss` beside it. Without one it opens its own window.
   - An app that's set to open its own window never gets the silent switches. They stay on record in case it's set back.
   - When a silent install fails, or isn't confirmed and nothing new is in Windows' list, its row has an Own window button after the run. It sets the app to open its own window and installs it again. That never happens by itself, since some small apps install fine without being on that list. It isn't there when the user stopped the install or the file didn't match.
5. By default an app is copied to the PC first, then installed. Any app can be set to install straight from the drive. The app also does that by itself when disk space is low.
6. Test install runs one app and records the name Windows gives it. That name later proves an install worked and marks apps that are already installed. Those show their size like the others.

7. A small globe marks an app with a download link, a small drive one that was only added from a file.
8. An app can have a license number, behind a switch. It can be copied from the edit page and from the app's row in a run, also after the install. The app itself never writes it to a log.
   - Turning that switch on for an app that installs silently sets it to its own window, since someone has to type the number there. Turning it off again goes back. "Silently" can still be picked, for a number that's in the silent switches.
   - A second switch copies it in blocks, split at the hyphens. Each copy takes the next block, and after the last it starts over. Copied blocks have another colour and the next one is marked. A click on a block copies that one.
   - Copying a block turns the window into a small bar that stays on top, with the blocks and a button back to the full window. A click on it doesn't take the focus from the installer. It always opens in the middle of the top edge of the screen, and can be dragged out of the way until it closes.

## Ready-made apps

1. Add app opens a list with icons. Ticked apps are downloaded to the drive one after another, with name, link, silent switches and icon filled in. Adding by hand is one button away.
2. The list is `starter/apps.toml` in the GitHub project. The exe has a copy that's shown at once and used when there's no internet.
3. One that fails stays ticked and says why. The others are added all the same.
4. An app that's on the user's list already isn't shown. If none is left it says so, and one can still be added by hand. Several apps for the same job are fine, and nothing is said about it.
5. AnyDesk is installed with a shortcut on the desktop and in the Start menu, and doesn't start with Windows.

## Zips

1. An app can be one zip instead of an installer. Normal installers stay as they are.
2. When a zip is added, the app looks inside, picks the file to run and lets the user pick another. A zip with a password, a damaged one, one that would write outside its folder, or one with nothing to run is refused with the reason.
3. The zip is read from the drive once. It's hashed and unpacked in the same go, and nothing from it runs unless the whole zip matches its stored hash.
4. A portable app gets a folder in `C:\Portable apps`, two shortcuts and an entry in Windows' list of apps that removes it. A newer version replaces the old one in one step and keeps files the app saved there. If the app is open, nothing changes and the message says to close it.
5. If the unpacked app doesn't fit on the PC, it says so before unpacking.

## Download links

1. An app can have a link: any address of a GitHub project, a direct link to its installer, or a download page whose links lead to installers. On such a page the newest one for 64-bit Windows counts. A new app can be added from a link alone.
2. Update downloads the newest installer and puts it in place of the stored one. It never installs anything, and never happens without a click. The next install uses the new one.
3. The name, presets, silent switches and other files of the app stay as they are. The switches only change if the installer is of another type than before.
4. From a GitHub release, only files for these PCs are offered: exe, MSI, MSIX and zip, not ARM, other systems or debugging files. If several are left the user picks one, and after that the same kind of file is recognised by its name. If none looks like it any more, the user picks again. It never switches by itself.
5. A download lands on the PC first. It has to be complete, really be an installer, and match GitHub's SHA-256 if there is one. Until then the stored installer isn't touched. Cancel works at any time.
6. If the newest one is stored already, nothing is replaced, and it's not even downloaded if the server can tell.
7. GitHub answers 60 questions an hour for each internet connection. After that its web page is read instead.
8. Only encrypted addresses are used, also after a redirect.
9. One page under Maintenance updates every app that has a link. One that fails doesn't stop the others.
10. The page can be left while that's going on. Apps can be edited meanwhile, and an update doesn't undo what was changed.

## While something is going on

1. Installs, downloads, an app being saved and the file check go on without their page. No page keeps anyone waiting.
2. Every other page then has one line at the bottom with what it is and how far, as a solid bar that fills up. A click opens its page, and the arrow there leads back to where the user was.
3. One thing at a time. Whatever would start another one, or delete an app, says what to wait for instead. Only an install can start during a file check, because the check only reads.
4. When it ends, someone on another page stays there. A result that needs a look stays in that line until it's opened.
5. A page that was left with something unsaved on it stays in that line too, and keeps what was typed. A new app that was downloaded but not saved yet outlasts a run.
6. Save stays grey until there's something to save.
7. Closing the window during a run asks first. Then it cancels what isn't finished, does what Cancel all does, and closes by itself. Closing it once more doesn't wait for that.

## Long lists

1. A list can hold hundreds of apps. Only what's in view is drawn.
2. The scroll bar is in sight whenever there's more than fits. Page Up, Page Down, Home and End work too.
3. A run keeps the install that's going on in view. When it ends, whatever needs attention comes first.
4. Going back to a list returns to the same place in it.

## One click

1. Install does everything without a question: apps, commands, bookmarks, shop details, desktop websites, Windows setup, wallpaper, then taskbar pins. The one exception: on battery with less than 30% left it asks first, because apps may be left broken if it runs out.
2. Pins have a row that ends as done, skipped or failed, with the reason and what to do. Everything else on that list only gets a row if it fails. While they're at work, the run says it's almost done. One that could end differently can be tried again alone.
3. All of it is in the log. None of it changes how an install is counted.
4. A run with only commands and a test install do none of it.
5. Cancel all stops the installs, then still does all of it apart from the pins, even if no app was installed yet. Without a cancel, a run in which every install failed does none of it.
6. An installed app without a shortcut in the Start menu gets one before the pins, also in a test install: the one from the desktop, or one to its program if it's clear which that is. The log says which got one and which didn't.

## Bookmarks

1. One list of names, addresses and folders for every customer, kept on the drive. It can be typed or imported from a file that a browser exported. One switch turns it off.
2. After a run that installed something, every browser on the PC gets it, with the bookmark bar on: Edge, Chrome, Brave, Opera, Opera GX, Vivaldi and Firefox, whether it was there before or came with the run. They're normal bookmarks.
3. A profile in which someone saved a bookmark is left alone, and the log says so and how to import the list by hand. Bookmarks that a browser came with don't count. If a profile can't be read, nothing in it is changed.
   - A browser that was opened but has no bookmarks still gets them. What Firefox's own installer and updater leave behind doesn't count as opened.
   - An open window is never closed. Its row asks to close it and try again. A browser that only runs in the background is ended.
   - Any other browser that came with the run is named, with how to do it by hand.
   - Newer browsers keep a second, encrypted copy. If there's more in it than in the plain one, the profile counts as one that can't be read. Otherwise it's kept under the name of the browser's spare copy, never deleted.
4. Settings that a browser came with stay. If they can't be read, nothing is written.

## Taskbar pins

1. Every app has a Pin to taskbar switch. File Explorer comes first, then the apps in the order of the list.
2. The pins of Edge and the Microsoft Store are removed, and both stay installed. Pins that a person added are never removed or moved. If it isn't clear who added one, it stays.
3. Windows' protection of its pin list is never written around or turned off. Pins go through Windows' own list, and on Windows 11, where that's no longer enough, through its layout policy for the moment it takes. A policy that's there already is left alone.
4. It only counts as done when Windows' list says so afterwards.
5. If the PC is used by another account than the administrator's, nothing is changed and the row says so.

## Install queue

1. Inno Setup and NSIS installers, which are known to be safe together, run side by side. MSI, installers that may contain an MSI, and installers that open a window run one at a time.
   - Those that open a window come after all the silent ones, in the order of the list. Commands and the steps after the installs wait for them.
2. At most 1 install at a time with 4 GB RAM, a hard disk or eMMC storage, 2 with 8 GB, 4 above that.
3. If Windows reports another install running (1618), wait and retry.
4. Success needs a good exit code and the app showing up in Windows' list of installed apps. When that can't be checked, the result says so.
5. Every app shows its icon, its elapsed time and an estimate, never an invented percentage. The whole run shows the same, and its estimate is there before it starts.
   - Estimates come from how long each app took before. Those times are kept as what a good PC would need, so a time from a slow laptop doesn't spoil the next estimate.
   - What this PC needs depends on its processor, memory and the disk Windows is on.
6. Installers are told not to restart the PC. One "restart needed" notice at the end.
7. Every install has a Cancel button, and the whole run has one too. Stopping one doesn't lose the rest. If it's an installer that Windows may not undo cleanly, the app asks first.

## Errors

1. Every failure, wait and workaround says what happened, why, and what to do next.
2. The technical details (exit code, Windows' message, command, file, the end of the installer's log) are one click away and can be copied.
3. A crash writes a log of its own and says so.

## Logs

1. Maintenance opens a list of all runs, syncs and reports, newest first, with the PC, the time and how it went. Each log can be read and copied.
2. Logs older than a number of days the user types can be deleted. It never happens by itself, and it asks first, with the number of logs.
3. Runs whose drive was gone at the end leave their log on the PC. Those are in the list too.
4. Dates are shown as DD-MM-YYYY and times with AM and PM, here and everywhere else someone reads them, also inside a log. The names of log files and `stats\installs.csv` have the year first, so they sort.

## Commands

1. A command is a script for PowerShell or cmd. It's saved once with a name, then run with a click, or ticked to run after the apps.
2. What it prints is shown while it runs. The result shows all of it, and the real exit code if it failed. Exit code 3010 means that it worked and the PC has to restart.
3. The time from the click until its own window opens is as short as possible, and the only time that counts. How long that window stays open appears nowhere: not in the row, the estimate, the log or the install data.
   - One PowerShell is kept ready while the Commands page is open. It uses no processor time and ends when the page is left. Commands for cmd don't need PowerShell at all.
   - The log says how much of that time PowerShell needed to start.
4. Two ready-made ones, What fills the disk and Free up space, are put on the list the first time the app opens. One that's deleted doesn't come back by itself. Add command offers those that aren't on the list, with writing one by hand a button away, and opens that directly if there are none.
   - What to know before running one is under its name until its script is changed.
   - Earlier versions had more of them. Those that are still as they came are taken off the list, since they're tests and steps under Troubleshooting now. One that the user rewrote is theirs and stays.
   - They come with the app and are never fetched, because they run with administrator rights.
   - Tests and the demo never run the real ones.

## PC specs

1. The first entry on the Commands page shows what's in the PC: processor, memory, disks, graphics, screen, Windows, make and serial number, battery and network.
   - They're always in this order, from left to right, and what a PC doesn't have leaves no gap. Each disk, graphics card and battery has a card of its own.
   - Disks: the one with Windows first, then other SSDs, hard disks, and USB drives last. A USB drive is only there for now, so its card is lighter and its icon is blue.
2. It only reads, works without internet, and answers in a few seconds. A disk that doesn't answer doesn't hold up the rest.
3. What Windows doesn't know is left out. What's wrong is in red: a disk that's nearly full or failing, a missing driver, Windows not activated.
4. A switch changes between two views. Simple is the first one each time the app opens: the name, the few facts that matter, the health and what's wrong. Detailed has everything.
5. Disks and batteries have a health bar with three zones and a marker for where this one is. One that doesn't report its health has no bar and says so.

   | | Good | Caution | Bad |
   |---|---|---|---|
   | SSD, life left | 30% or more | 10 to 29% | under 10% |
   | Battery, compared with new | 80% or more | 50 to 79% | under 50% |
   | Hard disk | no bad sectors | any | 100 bad, or 10 waiting or unreadable |

   - A warning from Windows or from the disk itself counts for more than good numbers.
   - What an SSD has left is only taken from where its maker is known to put it, never guessed.
6. Copy takes all details as text, in the same order, whichever view is open.
7. The detailed view also says which drives BitLocker locks, and shows the Windows key that's stored in the BIOS.
8. The battery's card follows what goes in and out while the page is open:
   - charging with so many watts; full and running on the charger; plugged in and not charging; plugged in while the battery still drains, which means that the charger is too weak; on battery, with what it uses.
   - The speed is only judged below 80%, by what a full battery holds: a quarter of that per hour or more is normal, less is slow, under a tenth very slow. For 40 Wh that's 10 W and 4 W. If a battery reports no watts, it goes by how fast the charge rises.
   - Not charging at 55 to 63% or 77 to 86% is probably a limit set by the maker, and is called that.

## Troubleshooting

1. One tab lists the parts of a PC, each with a test and a fix. A part ends as Good, Caution, Bad or Not tested. One without its driver says "No driver", never that it's broken.
2. Nothing of it runs or is loaded when the app opens. What a test needs from Windows is loaded when the test starts. If this Windows doesn't have it, only that test says so.
3. There are 12 parts: drivers, internet, Wi-Fi, network cable, Bluetooth, battery and charging, disk, memory, slow PC, Windows, Windows Update and shutting down. All of them are tested without anyone doing something. The user decided on 27-12-2026 that nothing in here needs a person, so there are no tests for a keyboard, touchpad, mouse, screen, sound, microphone, camera, USB, HDMI, headphone jack or card reader.
4. A result says how good it is, what was found, what that means and what to do, in plain words and with something to compare a number to: "Caution. Reads 92 MB/s. That's normal for a hard disk, but slow for Windows. An SSD would help most." Caution and Bad always have something to do.
5. Slow PC looks at everything that usually slows one down: two minutes of load for heat, the disk Windows is on, free space, memory, and how many apps start with Windows. The worst one is the result, and the others are named after it.
6. The report has every part with what was found, and the step that fixed it. It's saved beside the logs and can be copied.
7. Fix goes from the gentlest step to the strongest, tests after each and stops as soon as the part works. If nothing helps, it says what's probably the reason.
   - Any step can be run by itself.
   - It asks before anything that restarts the PC or deletes something, such as fixed network addresses or rules of the firewall.
   - A disk that's failing is never repaired. The app says to copy the files first.
   - A device that PM Installer's own drive or Windows' disk hangs on is never restarted. If it can't tell which ones those are, none is.
8. The battery is watched for two minutes, to see whether the charge really rises.
9. Windows 11 hides Wi-Fi networks until Location is on. The page says so and opens the setting. It's never switched on silently.
10. The temperature of the processor and the speed of the fan aren't shown, because Windows only gives them to a driver.
11. Tests, the demo and any development build change nothing on the PC they run on. They have a pretend PC with pretend faults.

### Drivers

1. This part lists the devices of this PC that don't work, by name and maker, and says why. Before it has a driver, a device is named by its numbers. A name that isn't certain is left out.
2. Nothing depends on a brand or a model. Each device tells its own numbers, and Windows makes the final choice.
3. Find online asks Windows Update for the devices that don't work, and only for those. Drivers with terms to agree to are left to the user. Nothing else is a source of drivers, and none are kept on the drive.
4. While the PC is offline and has no working Wi-Fi, the page says how to use an Android phone with a USB cable.
5. When Windows Update has none, the page says so, with the number to look for. It also tells apart a device that's turned off, needs a restart, waits for another device, or may be broken.

## Clean up

1. The second entry on the Commands page removes what came with the PC and has the switches for speed. Nothing on it is ticked or switched by itself, and a run does none of it.
2. Only apps on a list inside the program can be removed. The Store, Get Help, Windows Defender, drivers with their panels, the parts of Xbox that games sign in with, and small tools such as Photos and Calculator are never on it. A new app has to be added to that list by its exact package name.
3. A preinstalled app goes for the account that's signed in and for new ones, new ones first. One that Windows won't remove stays, with the reason, and doesn't stop the rest.
4. An antivirus only goes through its own uninstaller, whose window the user follows. It counts as removed when it's gone from Windows' list of apps. "Select all" leaves these out.
5. It asks before anything is removed. Cancel finishes the app it's at, because half an app is worse than a whole one. An uninstaller that's open stays open.
6. Every switch does what Windows' own settings or Task Manager would do. What was there before is noted on the PC first. Turning the switch back brings exactly that back, and so does removing everything from the PC, unless someone changed it since.
   - Fewer effects: no animations and no transparency. Smooth letters and thumbnails stay.
   - Monthly clean-up: Windows' own Storage Sense, for temporary files and what has been in the recycle bin for 30 days. Never the downloads.
   - Smaller hibernation file: only on a PC without a battery that has a full one.
   - Startup apps: one switch for each program, however many places it starts from. Security programs, and those for the touchpad, sound, graphics and special keys, aren't shown.
7. With a hard disk or 4 GB of memory, the page says that an SSD or more memory would help most.
8. The registry is never cleaned. Services, Windows Update and Windows Defender are never turned off.
9. If the PC is used by another account than the administrator's, only the startup apps that all accounts share have a switch, and the page says so.
10. Tests, the demo and any development build only ever change a pretend PC.

## Install data

1. Every install and command adds one line to `stats\installs.csv`: what kind of PC, where the app went, how long it took against the estimate, and how it ended. A command that opens a window of its own only counts until then.
2. It's only ever copied between the main PC and the flash drive, by a sync, and holds no names of people or PCs, no serial numbers and no addresses.
3. If the drive is gone when a run ends, the lines are written once it's back, as long as the app is still open.

## Sync

1. Maintenance has a Sync card while the other side is there. On the main PC that's a flash drive with PM Installer on it, found by itself whatever its letter. In the copy that runs from the flash drive it's the main PC, once a version newer than 0.8.0 has synced the two there. On a customer's PC there's nothing to sync with, so nothing about it appears.
   - With several drives plugged in, the card has a choice of them. Each keeps its own record.
   - When something isn't the same, every other page has a bright line that says how much, and Sync is the blue button. For that the two are compared in the background, which changes nothing on either side. What a sync can't do anything about doesn't call for one.
2. Both sides keep `sync.toml`, which says how things were at the last sync. Each side is compared with that and never by date or clock.
3. A change on one side goes to the other, and so does something that was deleted. If the same item changed on both, nothing starts until the user has picked one. The same change on both is none. The order of apps and commands counts as well, and there the main PC wins if both changed it.
   - An installer that's missing on one side, or has another size than its record, is copied over from the other. One that was damaged without changing its size is only found by the file check.
4. Both sides get all logs and all lines of install data. A log that was deleted on one side is deleted on the other. If all of them are gone from one side, the user is asked first. Lines of install data are never deleted by a sync.
5. What a run learns by itself (usual times, names in Windows' list of apps) goes along and never counts as a change. The main PC's folder and the speed of the drive belong to the side they're on and stay there.
6. At the first sync, or when both records are lost, nobody knows which side is newer. So the user is asked about everything that isn't the same, unless one side's own older record shows that it only stayed behind. What's only on the main PC goes to the drive. What's only on the drive is listed to keep or delete, and is kept unless the user says otherwise.
   - A side whose list or logs are lost altogether never empties the other. The other one counts.
   - A list that can't be read comes back from its backup by itself. The damaged one is kept as `logs\apps.damaged.toml`.
7. The page shows what goes where, what will be deleted and how large it is, before anything happens. What can't be copied is said there too, such as a file over 4 GB for a drive with FAT32.
8. Files are copied beside the old ones, checked by SHA-256, read back from the drive itself, and swapped together with the list. What was cut short is put right at the next start or the next sync. A file that doesn't match its stored hash is left out, with the reason.
   - One file that's in use or can't be read is left out alone. Everything else is synced.
   - Whatever was left out is named at the end, also when the sync was cancelled or ended early. The card then doesn't say that the two were synced.
   - While installers are copied, their folder is excluded from Windows Defender, unless "Exclude during installs" is off. Only what the sync excluded is taken out again.
9. A newer PM Installer goes to the flash drive. If the drive has the newer one, the main PC takes that before anything is compared.
10. It only syncs when nothing else is going on and no edit page has changes that aren't saved. If either list changed after the two were compared, nothing is done.
11. Every sync that did something leaves a log on both sides, with what went where and what was left out.

## Shop details

1. The shop's name, phone, website, email, address, hours and logo are filled in once and kept on the drive.
2. After a run that installed an app, or that was cancelled, the PC gets a contact card that works offline, with a shortcut on the desktop and in the Start menu, and the support lines under Settings, System, About. One switch turns this off. The card in Maintenance has a second one for the wallpapers, and one page edits both, with one Save.
3. Support lines filled in by the PC's maker are never replaced.
4. Websites on the same page, each with a name and an address, get a shortcut on the desktop that opens them in the default browser. A site's own icon is fetched when it's added and kept on the drive. Without one the shortcut has a plain icon. The switch for the shop's details counts for these too.
5. A password can keep the shop's details, the websites and the wallpapers closed, with the switches that belong to them. It's typed once and unlocks them until the app closes. Empty means none. It's kept as plain text on the drive and never in the program, because it only has to stop a curious hand.
6. Nothing runs in the background. All of it can be removed from the same page, and so can Windows setup, the wallpaper and the switches for speed. What was there before comes back, unless someone changed it since. Only the clock stays right. A test install leaves nothing.

## Windows setup

1. The time zone is set to Dhaka. The clock is compared with a time server and put right if the PC is online, however far off it is. The log says what the zone was, what the clock shows, and whether it could be checked.
2. This PC and Recycle Bin are shown on the desktop. One that someone hid again after an earlier visit stays hidden.
3. Both always happen, without a switch. A test install does neither.
4. If the PC is used by another account than the administrator's, its desktop is left alone.

## Wallpapers

1. A pair is a picture for the desktop and one for the lock screen. One of the two is enough. The pictures come from the user and are kept on the drive.
2. With the switch on, each PC gets one pair, picked at random, and only once. The switch starts off.
3. The lock screen is set the way Settings does it, for the account that's signed in. The policy that would stop the customer from choosing another picture is never used. If Windows refuses, the row says so and where the picture is.
4. Windows' own picture of the day is turned off for the lock screen, because it would cover the new one.

## File protection

1. Every file's SHA-256 is stored when it is added, and checked right before that file runs. A mismatch blocks the install.
2. The file check compares every app file and saved command with its stored hash. It only runs when clicked.
3. Missing or changed files can be copied back from the main PC's folder.
   - Open folder on an app's edit page opens its folder, to change files by hand. The page names what was added, changed or deleted there, and only Save takes it in. Until then those files count as changed.
   - Another installer in the place of the old one is recognised as with an update. If none is left, or it isn't clear which one it is, the page says so and nothing can be saved.
4. An install excludes the apps folder and the copy folder from Windows Defender by itself. A setting on the drive turns that off. The exclusion is removed when the app closes, or at the next start if it was cut short. On the main shop PC it can be kept. If Windows refuses it, the install goes on and has a row that says so.
5. Other antivirus programs have to be set by hand. The app names the one that is active and shows the folder to add.

An exclusion doesn't protect files an installer unpacks elsewhere, and it lets a real threat through as well as a false alarm.

## Updates

1. It looks for a newer GitHub release when it opens, unless that's turned off, and when asked.
2. Without internet it carries on: no message, no wait.
3. A new version is downloaded beside the exe and its SHA-256 is checked. It takes over when the app closes, or right away with Update now.
4. Only the exe is ever replaced. Nothing is downloaded or replaced during an install.
5. Apart from this, the app only goes online for the ready-made list, the download links, the icon of a website that's added to the shop's details, to ask a time server on a PC it sets up, to ask Windows Update for drivers when someone presses Find online, and for the tests of the internet and Windows Update. A command someone runs may go online by itself.

## Trying it out

`demo.ps1` opens the app with dummy data. Its installers, antivirus and restart are all pretend, and closing it deletes everything it made.

## Any screen

1. The window opens at a size that fits the screen, and stays in view when the resolution, the scaling, the screens or the taskbar change.
2. Every page needs 760 x 560 points. A smaller window shows everything smaller instead of cutting it off. A larger one never goes beyond Windows' own scaling. Only the bar with a license number is smaller, at Windows' scaling.

## Look

One dark theme on every screen, built on the Rust APP Playbook.

- Content uses the whole width of the window. Lists have three columns at the usual size, two in a small window, and more in a wide one.
- The still halftone artwork lies behind it, the same on the left and right, and dim in the middle.
- Buttons are translucent glass. In a row they're all the same width, and the one that goes ahead is always on the right. Cancel is directly left of it, and Delete is at the far left.
- Every page behind the four main ones has a round arrow at the top left that goes back. Escape does the same.
- Nothing is said twice on one screen.
- Accent `#47C6FF`, text `#E8F6FC`, controls are white at low opacity, font Inter.
- Running installs show a moving row of halftone dots.
- The app icon comes from `branding\ico`. The taskbar icon turns to the "done" or "failed" version when a run ends.
