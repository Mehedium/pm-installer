<img src="branding/png/pm-installer-app-1024.png" width="96" alt="">

# PM Installer

Tick the apps, press Install, and it sets up a Windows PC from a flash drive. No installers are included: it downloads the ones you pick from their makers, or takes your own.

Windows 10 and 11, 64-bit. One exe, about 12 MB, and nothing to install first.

| | |
|---|---|
| ![The app list](docs/screenshots/apps.png) | ![A run in progress](docs/screenshots/installing.png) |
| ![A finished run with an error explained](docs/screenshots/finished.png) | ![What is in the PC](docs/screenshots/specs.png) |

## Start

1. Download `PMInstaller.exe` from [the latest release](https://github.com/Mehedium/pm-installer/releases/latest) and put it in its own folder on a flash drive.
2. Open it, press Add app and tick the apps you want. They're downloaded into that folder. You can also add your own installers by hand.
3. On another PC, open it from the drive, tick what you want and press Install.

Windows asks for administrator rights each time, because installers need them. The exe isn't signed, so SmartScreen may warn about it the first time: choose More info, then Run anyway. Each release lists its SHA-256 in `latest.toml`.

## What it does

- **One click.** Install does everything without questions: the apps, then bookmarks, your shop's details, the time zone, desktop icons, a wallpaper and taskbar pins. It only asks first if the PC runs on a battery that's nearly empty.
- **Ready-made apps.** Tick them in a list and they're downloaded with the link and the silent switches filled in.
- **Silent installs.** It recognises Inno Setup, NSIS, MSI, WiX Burn, InstallShield, Squirrel and MSIX, and fills in the silent switches. Anything else opens its own window, and so do older InstallShield setups without a recorded `setup.iss`. When a silent install fails, Own window on its row tries it that way.
- **License numbers.** An app can have one. It's on its row during an install, with a button that copies it, whole or block by block.
- **Zips.** An app can also be a zip, with an installer or a portable app inside. It's unpacked while it's copied.
- **Download links.** An app can have a link to its GitHub project or its installer. Update then puts the newest installer on the drive, without installing anything.
- **A queue that knows Windows.** Installers that are safe together run side by side, the rest take turns. How many depends on the PC's memory and disk. Apps that open their own window come last.
- **Elapsed and estimated time,** shown before you press Install as well. Estimates come from how long each app took before, adjusted to the PC's processor, memory and disk. Any install can be cancelled.
- **Nothing keeps you waiting.** Installs and downloads go on while you use the rest of the app. A bar at the bottom shows how far they are and opens their page.
- **Errors with reasons.** Exit codes are turned into what happened, why, and what to do, with the command, Windows' own message and the end of the installer's log ready to copy.
- **Proof that it worked.** An app counts as installed when Windows lists it, not only when its installer says so.
- **Presets** such as Home and Office tick a set of apps. Select all ticks the whole list.
- **Commands** for PowerShell or cmd can be saved and run after the apps. What they print is shown while they run.
- **PC specs** on one page, in the same order on every PC: processor, memory, disks, graphics, screen, Windows, serial number, battery and network. Simple shows what matters, Detailed shows everything. Problems such as a missing driver stand out. Copy puts all the details on the clipboard as text.
- **Troubleshooting.** 12 parts of a PC, from the disk to the internet, each with a test and a fix. Each result says how good it is, what that means and what to do. The report can be copied and is saved on the drive.
- **Clean up.** Tick preinstalled apps and trial antivirus programs to remove them, and make a weak PC faster with a few switches that can all be turned back.
- **Disk and battery health** as a bar with three zones: bad, caution and good. It comes from the wear of an SSD, the bad sectors of a hard disk, and what a battery still holds.
- **Charging.** PC specs shows live whether the battery really charges, with how many watts, and whether that's slow.
- **File checks.** Every file's SHA-256 is stored when you add it and checked again right before it runs. A file that changed doesn't run. To change one yourself, press Open folder on the app's edit page, then Save.
- **Sync.** Keep a copy on your own PC, plug in the flash drive and press Sync. Apps you changed go to the drive, logs and install data come back. A blue line on every page tells you when one is needed.
- **Logs** of every run can be read under Maintenance. Ones older than the number of days you type can be deleted there.
- **Any screen.** On a small one everything gets smaller to fit, and the window follows when the resolution or scaling changes.

## Ready-made apps

Add app shows the ones you don't have yet from this list: 7-Zip, AnyDesk, Everything, Firefox, PdfCraft, PotPlayer, Prism Download Manager, qBittorrent, Steam, SumatraPDF and VLC media player. Tick some and press Add. Each is downloaded from its maker's site or GitHub project to the drive. Nothing is installed.

The list is [starter/apps.toml](starter/apps.toml) in this project, so new apps show up without a new version. A copy of it is inside the exe, for when there's no internet.

On the list of apps, a globe means the app has a download link, and a drive that it was only added from a file. The names and icons belong to the apps' makers. AnyDesk's free version is for personal use only.

## Apps in a zip

Add the zip like any installer. The app looks inside and picks the file to run; if there are several, Change lets you pick another one.

- **An installer** is unpacked on the PC and installed as usual, silently if it can be.
- **A portable app** gets its own folder in `C:\Portable apps`, shortcuts on the desktop and in the Start menu, and an entry in Windows' list of apps that removes it again. Installing a newer version keeps the settings it saved in its folder.

A zip saves a lot of time for an app with thousands of small files, which flash drives are slow at. A single installer gains nothing from it, since installers are compressed already. Zips with a password can't be used.

## Keeping installers up to date

Paste a link into an app's Download link and press Download, or Update if the app is already on the list. It can be:

- **a GitHub project,** such as `github.com/ip7z/7zip`. The newest release is used. If it has several files for Windows, you pick one, and later updates take the same kind of file.
- **a direct link to an installer** that stays the same for every version, such as `https://download.anydesk.com/AnyDesk.exe`. A link with a version number in it keeps giving that version, so it has to be replaced by hand.
- **a download page** whose links lead straight to the installers, such as VideoLAN's. The newest one for 64-bit Windows is used.

Update only replaces the installer on the drive. The next install uses it. The app's name, presets, silent switches and the other files in its folder stay. The old installer stays too until the new one has arrived completely, and if there's nothing newer, nothing changes. On GitHub the file's SHA-256 is checked as well.

Maintenance, App updates lists every app that has a link and updates one or all of them. You can leave that page and edit apps meanwhile, but installs wait until it's done. A page that only starts its download in a browser doesn't work.

## Your PC and the flash drive

Keep one copy of the folder on your own PC, where adding and changing apps is quick, and one on the flash drive. When the drive is plugged in, Maintenance on your PC has a Sync button. It finds the drive by itself, right on it or one folder deep. If something isn't the same, a blue line on every page says so. After the first sync the copy on the drive does the same while it runs on your PC. On other PCs it says nothing.

Before anything happens it shows what goes where, what will be deleted and how large it is. Then:

- **Apps, commands, bookmarks, shop details, wallpapers and settings** that changed on one side go to the other, deleted ones too. If the same thing changed on both, you pick the one that counts.
- **Logs and install data** end up on both. A log you deleted on one side goes on the other as well. If all of them are gone from one side, it asks first.
- **Missing or cut-off installers** are copied over from the side that still has them.
- **PM Installer itself** goes to the drive if your PC has a newer version. If the drive has the newer one, your PC takes that first.

The first time there's nothing to compare with, so you pick which one counts for each thing that isn't the same, and decide about each thing that's only on the drive.

Clocks don't matter, since both sides remember how things were at the last sync. Files are copied beside the old ones and read back before they take their place, so pulling out the drive halfway breaks nothing. Sync again and it goes on from there. A file that's in use or too large for the drive is left out and named, and the rest is synced. Each sync leaves a log on both sides.

You can use several drives. Each has its own record, and with two plugged in you choose one.

The main folder for copying files back, and how fast the drive is, stay different on each side.

## Installers that ask questions

A silent install asks nothing and takes the installer's own default choices. To make a different choice every time, add it to the silent switches, such as `/COMPONENTS=` for Inno Setup or a property for an MSI. Its maker's site lists what it accepts.

To choose on the spot, set the app to install "In its own window". Its normal window opens and waits for the answer. The silent switches aren't used then. These apps come after all the silent ones, one at a time, so nothing else is held up by a question. Commands, bookmarks and pins follow once the last window is done.

### License numbers

A silent install can't ask for a license number. Depending on its maker, the app installs without it and asks when it's first opened, or the install fails. So switch on License number and type it in. That also sets the app to install "In its own window". Copy license on the app's row then copies it, to paste into the installer or the app.

If the installer has a separate box for each part of the number, turn on Copy in blocks. `1234-5678-9012` becomes three blocks, and each copy takes the next one. PM Installer shrinks to a small bar at the top of the screen meanwhile, which stays above the installer. Click a block to copy it again, and Full window to go back.

Some installers take the number as a silent switch instead. Its maker's site says so. Pick "Silently" again for those.

The number is kept as plain text in `apps.toml` and its backup on the drive, so whoever has the drive can read it. One that's in the silent switches also ends up in the log if that install fails.

## Commands

PC specs, Clean up, What fills the disk and Free up space are on the list from the start, and your own commands come after them. Nothing runs until you press Run, or tick it and press Install. Free up space deletes temporary files older than a day.

Add command takes any script for PowerShell or cmd. Choose cmd for one that doesn't need PowerShell, since it starts sooner. Commands can't ask for anything in the app, so one with questions has to open its own window. Its time only counts until then. Everything runs with administrator rights.

What a command prints also goes into the log on the drive.

## Troubleshooting

Press Test or Fix beside a part, or Test everything. Nobody has to do anything while it runs. There are 12 parts: drivers, internet, Wi-Fi, network cable, Bluetooth, battery and charging, disk, memory, slow PC, Windows, Windows Update and shutting down.

Each ends as Good, Caution, Bad or Not tested, with what that means and what to do about it. Slow PC looks for the reason: heat, the disk, free space, memory, or too many apps that start with Windows. A part without its driver says "No driver", because that doesn't mean it's broken.

**Fix** starts with the gentlest step, tests again and stops as soon as it works. Each step can also be run alone, such as Repair Windows files under Windows. Whatever restarts the PC or deletes something asks first. A disk that's failing is never repaired, since that can finish it off. Copy the files first.

Drivers come from Windows Update only. For a device it has no driver for, the page shows the number to search for. Without Wi-Fi and cable, it says how to get online with an Android phone and a USB cable.

On Windows 11 24H2 and later, Windows hides the list of Wi-Fi networks until Location is on. The page says so and has a button that opens that setting.

It can't show the temperature of the processor or the speed of the fan, because that needs a driver of its own. Slow PC says instead whether it slows down under load.

## Clean up

Commands, Clean up has two views. Nothing in them happens by itself or during an install.

**Remove** lists the preinstalled apps and antivirus programs this PC has, with nothing ticked. Preinstalled apps go for the account that's signed in and for new ones. An antivirus opens its own uninstaller, and you follow its window. What can be removed is on a fixed list, so the Store, Windows Defender, drivers and what Windows needs never show up.

**Speed** has a switch for each of these:

- **Fewer effects** turns off Windows' animations and transparency.
- **Monthly clean-up** has Windows delete temporary files and what has been in the recycle bin for 30 days. It leaves the downloads alone.
- **Smaller hibernation file** frees a fifth of the memory's size on the disk. Fast startup still works, Hibernate doesn't. It's only offered on PCs without a battery.
- **Starts with Windows** lists the programs that do, as Task Manager does. Security programs and those for the touchpad, sound and graphics aren't on it.

Turning a switch back brings back what was there before. On a PC with a hard disk or 4 GB of memory the page also says that an SSD or more memory would help most, because no switch comes close to that.

It doesn't clean the registry, and it never turns off services, Windows Update or Windows Defender.

## Bookmarks

Under Maintenance, Bookmarks, write down the websites every customer should get, with folders if you like, or import a file that a browser exported. After a run they're on the bookmark bar of every browser on the PC: Edge, Chrome, Brave, Opera, Opera GX, Vivaldi and Firefox, whether it was there before or came with the run. They're normal bookmarks that the customer can change or delete.

A browser in which someone saved a bookmark of their own is left alone, and the log says how to import `bookmarks.html` from the drive by hand. The same goes for browsers that aren't on the list. A browser has to be closed to take them: one that only runs in the background is ended, and one with an open window is left alone until you close it and click Try again. One switch turns bookmarks off.

## Start menu

If an app's installer leaves no shortcut in the Start menu, the app gets one after the install, so Windows' search finds it and it can be pinned. The log lists what was added and which apps nothing was found for.

## Taskbar pins

Turn on Pin to taskbar for an app and it's pinned after the install: File Explorer first, then your apps in the order of the list. Edge and the Microsoft Store lose their pins but stay installed. Pins that a person added are never removed.

Newer versions of Windows only let their own programs change pins directly. On Windows 11 the app then uses Windows' own setting for companies for a moment and takes it back, and the desktop blinks while Windows reads it. If Windows doesn't go along, the run says so and what to do by hand.

## When something goes wrong

Pins have a row of their own at the end of a run: done, skipped or failed, with the reason, what to do and a button to try just that again. Everything else that comes after the apps only gets one if it fails. It's all in the log. None of it changes whether an app counts as installed.

Cancel all stops the installs and still does the rest, such as the bookmarks and your shop's details. So does closing the window during a run. Only pins are skipped then.

## Your shop's details

<img src="docs/screenshots/contact.png" width="420" alt="The contact card a customer sees">

Fill in the name, phone, website and logo under Maintenance, Shop details. After an install, each PC then gets:

- a contact card with your logo, on the desktop and in the Start menu. It's one web page in `C:\ProgramData\Shop details` that opens without internet.
- your name, phone, hours and website in Windows, under Settings, System, About. If the PC's maker already filled those in, theirs stay.
- a shortcut on the desktop for each website you add on the same page. It opens in the customer's usual browser and has the site's own icon, which is kept on the drive so it works offline.

Nothing runs in the background. "Try on this PC" shows what a customer gets. "Remove from this PC" takes all of it away, and also puts back the time zone, the desktop icons and the wallpaper from the next two sections, and the switches under Clean up.

A password at the bottom of that page keeps it and the wallpapers closed until someone types it. It's asked once, until the app closes. It's a light lock against curious hands: it's plain text in `apps.toml` on the drive. If you forget it, delete the line that starts with `password` there.

## Windows setup

After an install each PC also gets:

- the time zone of Dhaka, and the right time if it's online. Without internet the clock stays as it is, and the log says what it shows.
- This PC and Recycle Bin on the desktop.

**This is made for a shop in Bangladesh, and there's no switch for the time zone.** Elsewhere, set the right one after an install, or change `DHAKA` in `src/setup.rs` and build it yourself.

## Wallpapers

Under Maintenance, Shop details, Edit, choose Wallpapers and add pairs of pictures: one for the desktop, one for the lock screen. Turn on "Give each PC a wallpaper" and every PC gets one of the pairs, picked at random. The customer can change both afterwards. A Windows that isn't activated may refuse the lock screen picture. The run then says so.

## Install data

Every install adds a line to `stats\installs.csv` on the drive, which Excel can open. It holds:

- the PC's make, model, processor, memory, kind of disk and Windows version
- the app, its installer type and size, and the folder it was installed to
- the estimate, the real copy and install times, and the result with its exit code

It's there to make estimates and installs better later. Only a sync copies it, between your own PC and the drive. It isn't sent anywhere. Names of people and PCs, serial numbers and network addresses are left out. To start over, delete the file, on both sides if you sync.

## Antivirus

Antivirus programs sometimes delete installers from the drive or in the middle of a copy. PM Installer can exclude its own `apps` folder and its copy folder from Windows Defender. It does that by itself when you press Install, and takes the exclusion out again when it closes, unless you choose to keep it. A sync does the same for as long as it copies installers. Files in an excluded folder aren't scanned at all, so only add installers you trust. To have them scanned, turn off "Exclude during installs" under Maintenance, Antivirus. That's kept on the drive, so it counts for every PC.

## Updates

It looks for a newer release when it opens, downloads it quietly and starts using it the next time it opens. Only the exe is replaced; your apps, lists, pictures, logs and settings are never touched. It waits while anything is installing, and without internet it carries on as it is. This can be turned off under Maintenance.

It goes online for that, for the ready-made list when you press Add app, for the downloads you start yourself, for the icon of a website you add to your shop's details, to ask a time server what time it is on a PC it sets up, to ask Windows Update when you look for a driver, and for the tests of the internet and Windows Update under Troubleshooting. PM Installer sends nothing about you or the PC. Windows Update is told which devices are in it, as always.

## What's in the folder

    PMInstaller.exe
    apps.toml      your apps, commands, bookmarks and settings
    bookmarks.html your bookmarks, to import by hand
    apps\          your installers
    logs\          one file per run and sync, the reports of tests, and backups of apps.toml and sync.toml
    shop\          your logo, if you added one
    websites\      the icons of your desktop websites
    wallpapers\    your pictures for the desktop and the lock screen
    stats\         a line for every install
    sync.toml      how things were at the last sync

To move to another drive, copy the folder.

## Build

You need [Rust](https://rustup.rs) with the MSVC tools and a Windows SDK.

    cargo build --release

`demo.ps1` opens it with dummy data: the installers, antivirus and restart are all pretend. `cargo test --features dev` runs the tests. The rules the app follows are in [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md). To work on it, begin with [AGENTS.md](AGENTS.md).

To release, set the version in `Cargo.toml`, then push a tag such as `v0.9.0`. A workflow tests, builds and publishes it.

## Licence

[MIT](LICENSE). The Inter font has [its own licence](assets/fonts/LICENSE-inter.txt). The app icons in `starter\icons` belong to their makers.
