<img src="branding/png/pm-installer-app-1024.png" width="96" alt="">

# PM Installer

Tick the apps, press Install, and it sets up a Windows PC from a flash drive. No installers are included: it downloads the ones you pick from their makers, or takes your own.

Windows 10 and 11, 64-bit. One exe, about 9 MB, and nothing to install first.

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

- **One click.** Install does everything without questions: the apps, then bookmarks, your shop's details, the time zone, desktop icons, a wallpaper and taskbar pins.
- **Ready-made apps.** Tick them in a list and they're downloaded with the link and the silent switches filled in.
- **Silent installs.** It recognises Inno Setup, NSIS, MSI, WiX Burn, InstallShield, Squirrel and MSIX, and fills in the silent switches. Anything else opens its own window.
- **License numbers.** An app can have one. It's on its row during an install, with a button that copies it, whole or block by block.
- **Zips.** An app can also be a zip, with an installer or a portable app inside. It's unpacked while it's copied.
- **Download links.** An app can have a link to its GitHub project or its installer. Update then puts the newest installer on the drive, without installing anything.
- **A queue that knows Windows.** Installers that are safe together run side by side, the rest take turns. How many depends on the PC's memory and disk. Apps that open their own window come last.
- **Elapsed and estimated time,** shown before you press Install as well. Estimates come from how long each app took before, adjusted to the PC's processor, memory and disk. Any install can be cancelled.
- **Nothing keeps you waiting.** Installs and downloads go on while you use the rest of the app. A line at the bottom shows how far they are and opens their page.
- **Errors with reasons.** Exit codes are turned into what happened, why, and what to do, with the command, Windows' own message and the end of the installer's log ready to copy.
- **Proof that it worked.** An app counts as installed when Windows lists it, not only when its installer says so.
- **Presets** such as Home and Office tick a set of apps. Select all ticks the whole list.
- **Commands** for PowerShell or cmd can be saved and run after the apps. 27 ready-made ones repair Windows, check the PC and more. What they print is shown while they run.
- **PC specs** on one page, in the same order on every PC: processor, memory, disks, graphics, screen, Windows, serial number, battery and network. Simple shows what matters, Detailed shows everything. Problems such as a missing driver stand out. Copy puts all the details on the clipboard as text.
- **Drivers.** Save a PC's drivers before you wipe it and put them back after, without internet. The rest comes from Windows Update.
- **Clean up.** Tick preinstalled apps and trial antivirus programs to remove them, and make a weak PC faster with a few switches that can all be turned back.
- **Disk and battery health** as a bar with three zones: bad, caution and good. It comes from the wear of an SSD, the bad sectors of a hard disk, and what a battery still holds.
- **File checks.** Every file's SHA-256 is stored when you add it and checked again right before it runs. A file that changed doesn't run. To change one yourself, press Open folder on the app's edit page, then Save.
- **Sync.** Keep a copy on your own PC, plug in the flash drive and press Sync. Apps you changed go to the drive, logs and install data come back.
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

Keep one copy of the folder on your own PC, where adding and changing apps is quick, and one on the flash drive. When the drive is plugged in, Maintenance on your PC has a Sync button. It finds the drive by itself, right on it or one folder deep.

Before anything happens it shows what goes where, what will be deleted and how large it is. Then:

- **Apps, commands, bookmarks, shop details, wallpapers, saved drivers and settings** that changed on one side go to the other, deleted ones too. If the same thing changed on both, you pick the one that counts.
- **Logs and install data** end up on both. A log you deleted on one side goes on the other as well.
- **PM Installer itself** goes to the drive if your PC has a newer version. If the drive has the newer one, your PC takes that first.

The first time there's nothing to compare with, so your PC's version counts, and you decide about each thing that's only on the drive.

Clocks don't matter, since both sides remember how things were at the last sync. Files are copied beside the old ones and checked before they take their place, so pulling out the drive halfway breaks nothing. Sync again and it goes on from there.

The main folder for copying files back, and how fast the drive is, stay different on each side.

## Installers that ask questions

A silent install asks nothing and takes the installer's own default choices. To make a different choice every time, add it to the silent switches, such as `/COMPONENTS=` for Inno Setup or a property for an MSI. Its maker's site lists what it accepts.

To choose on the spot, set the app to install "In its own window". Its normal window opens and waits for the answer. These apps come after all the silent ones, one at a time, so nothing else is held up by a question. Commands, bookmarks and pins follow once the last window is done.

### License numbers

A silent install can't ask for a license number. Depending on its maker, the app installs without it and asks when it's first opened, or the install fails. So set such an app to install "In its own window", switch on License number and type it in. Copy license on the app's row then copies it, to paste into the installer or the app.

If the installer has a separate box for each part of the number, turn on Copy in blocks. `1234-5678-9012` becomes three blocks, and each copy takes the next one. PM Installer shrinks to a small bar that stays on top of the installer meanwhile. Click a block to copy it again, and Full window to go back.

Some installers take the number as a silent switch instead. Its maker's site says so.

The number is kept as plain text in `apps.toml` and its backup on the drive, so whoever has the drive can read it. One that's in the silent switches also ends up in the log if that install fails.

## Commands

These are on the list from the start. Nothing runs until you press Run, or tick it and press Install.

- **Repair:** Windows files, the disk, Windows Update, the network, the firewall, the printer queue, the sound, the taskbar, the search index, and a quick virus scan
- **Check:** the internet, BitLocker, the Windows key in the BIOS, blue screens, sudden shutdowns, disk errors, app crashes, updates, startup apps, the busiest programs, what fills the disk
- **Do:** free up space, sync the clock, turn off fast startup, test the memory, open the startup options, restart into the BIOS

Edit or delete them as you like. Deleted ones don't come back by themselves, but Add command still offers them. Resetting the network also clears addresses that were set by hand, and Free up space deletes temporary files older than a day. Everything runs with administrator rights.

Add command takes any script for PowerShell or cmd. Choose cmd for one that doesn't need PowerShell, since it starts sooner. Commands can't ask for anything in the app, so one with questions has to open its own window. Its time only counts until then.

What a command prints also goes into the log on the drive. That includes the Windows key if you run the command that shows it.

## Drivers

Commands, Drivers shows every device that doesn't work, and why.

- **Save drivers** before you wipe a PC. They go to the drive in one zip per model, usually a few hundred MB.
- **Put back** installs them on the fresh Windows, without internet. For a device that still has no driver it also looks through what you saved from other models, so a Wi-Fi driver from one laptop can help another.
- **Find online** asks Windows Update for whatever is left.

It works by the numbers that every device and every driver carries, not by a list of brands, and Windows decides in the end. So it's the same for laptops and desktops of any make. What it can't do is find a driver that's neither on your drive nor in Windows Update. It then says so and shows the number to search for.

Without Wi-Fi and cable, the page says how to get online with an Android phone and a USB cable.

For a backup of your own, download network drivers from their makers and add them under Saved, Add drivers. It takes a zip or an .inf file, but not a setup program. PM Installer comes without any, because the makers don't let others hand them out.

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

A password at the bottom of that page keeps it and the wallpapers closed until someone types it. It's a light lock against curious hands: it's plain text in `apps.toml` on the drive. If you forget it, delete the line that starts with `password` there.

## Windows setup

After an install each PC also gets, unless you turn it off under Maintenance:

- the time zone of Dhaka, and the right time if it's online. Without internet the clock stays as it is, and the log says what it shows.
- This PC and Recycle Bin on the desktop.

If you aren't in Bangladesh, turn off "Set the time zone to Dhaka and check the clock".

## Wallpapers

Under Maintenance, Wallpapers, add pairs of pictures: one for the desktop, one for the lock screen. Turn on "Give each PC one after an install" and every PC gets one of the pairs, picked at random. The customer can change both afterwards. A Windows that isn't activated may refuse the lock screen picture. The run then says so.

## Install data

Every install adds a line to `stats\installs.csv` on the drive, which Excel can open. It holds:

- the PC's make, model, processor, memory, kind of disk and Windows version
- the app, its installer type and size, and the folder it was installed to
- the estimate, the real copy and install times, and the result with its exit code

It's there to make estimates and installs better later. Only a sync copies it, between your own PC and the drive. It isn't sent anywhere. Names of people and PCs, serial numbers and network addresses are left out. To start over, delete the file, on both sides if you sync.

## Antivirus

Antivirus programs sometimes delete installers from the drive or in the middle of a copy. PM Installer can exclude its own `apps` folder and its copy folder from Windows Defender. It does that by itself when you press Install, and takes the exclusion out again when it closes, unless you choose to keep it. Files in an excluded folder aren't scanned at all, so only add installers you trust. To have them scanned, turn off "Exclude during installs" under Maintenance, Antivirus. That's kept on the drive, so it counts for every PC.

## Updates

It looks for a newer release when it opens, downloads it quietly and starts using it the next time it opens. Only the exe is replaced; your apps, lists, pictures, logs and settings are never touched. It waits while anything is installing, and without internet it carries on as it is. This can be turned off under Maintenance.

It goes online for that, for the ready-made list when you press Add app, for the downloads you start yourself, for the icon of a website you add to your shop's details, to ask a time server what time it is on a PC it sets up, and to ask Windows Update when you press Find online. Commands such as Internet check go online when you run them. PM Installer sends nothing about you or the PC. Windows Update is told which devices are in it, as always.

## What's in the folder

    PMInstaller.exe
    apps.toml      your apps, commands, bookmarks and settings
    bookmarks.html your bookmarks, to import by hand
    apps\          your installers
    logs\          one file per run, and a backup of apps.toml
    shop\          your logo, if you added one
    websites\      the icons of your desktop websites
    wallpapers\    your pictures for the desktop and the lock screen
    drivers\       the drivers you saved, one folder per model
    stats\         a line for every install
    sync.toml      how things were at the last sync

To move to another drive, copy the folder.

## Build

You need [Rust](https://rustup.rs) with the MSVC tools and a Windows SDK.

    cargo build --release

`demo.ps1` opens it with dummy data: the installers, antivirus and restart are all pretend. `cargo test --features dev` runs the tests. The rules the app follows are in [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md).

To release, set the version in `Cargo.toml`, then push a tag such as `v0.7.0`. A workflow tests, builds and publishes it.

## Licence

[MIT](LICENSE). The Inter font has [its own licence](assets/fonts/LICENSE-inter.txt). The app icons in `starter\icons` belong to their makers.
