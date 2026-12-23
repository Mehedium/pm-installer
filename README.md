<img src="branding/png/pm-installer-app-1024.png" width="96" alt="">

# PM Installer

Tick the apps, press Install, and it sets up a Windows PC from a flash drive. You bring the installers; none are included.

Windows 10 and 11, 64-bit. One exe, about 8 MB, and nothing to install first.

| | |
|---|---|
| ![The app list](docs/screenshots/apps.png) | ![A run in progress](docs/screenshots/installing.png) |
| ![A finished run with an error explained](docs/screenshots/finished.png) | ![What is in the PC](docs/screenshots/specs.png) |

## Start

1. Download `PMInstaller.exe` from [the latest release](https://github.com/Mehedium/pm-installer/releases/latest) and put it in its own folder on a flash drive.
2. Open it and add your installers. It copies them into that folder.
3. On another PC, open it from the drive, tick what you want and press Install.

Windows asks for administrator rights each time, because installers need them. The exe isn't signed, so SmartScreen may warn about it the first time: choose More info, then Run anyway. Each release lists its SHA-256 in `latest.toml`.

## What it does

- **Silent installs.** It recognises Inno Setup, NSIS, MSI, WiX Burn, InstallShield, Squirrel and MSIX, and fills in the silent switches. Anything else opens its own window.
- **Zips.** An app can also be a zip, with an installer or a portable app inside. It's unpacked while it's copied.
- **Download links.** An app can have a link to its GitHub project or its installer. Update then puts the newest installer on the drive, without installing anything.
- **A queue that knows Windows.** Installers that are safe together run side by side, the rest take turns. How many depends on the PC's memory and disk.
- **Elapsed and estimated time,** shown before you press Install as well. Estimates come from how long each app took before, adjusted to the PC's processor, memory and disk. Any install can be cancelled.
- **Errors with reasons.** Exit codes are turned into what happened, why, and what to do, with the command, Windows' own message and the end of the installer's log ready to copy.
- **Proof that it worked.** An app counts as installed when Windows lists it, not only when its installer says so.
- **Presets** such as Home and Office tick a set of apps. Select all ticks the whole list.
- **PowerShell commands** can be saved and run after the apps.
- **PC specs** on one page: processor, memory, each disk with its health and free space, graphics, Windows, serial number, battery wear and network. Problems such as a missing driver or a failing disk stand out. Copy puts it all on the clipboard as text.
- **File checks.** Every file's SHA-256 is stored when you add it and checked again right before it runs. A file that changed doesn't run.
- **Logs** of every run can be read under Maintenance. Ones older than the number of days you type can be deleted there.
- **Any screen.** On a small one everything gets smaller to fit, and the window follows when the resolution or scaling changes.

## Apps in a zip

Add the zip like any installer. The app looks inside and picks the file to run; if there are several, Change lets you pick another one.

- **An installer** is unpacked on the PC and installed as usual, silently if it can be.
- **A portable app** gets its own folder in `C:\Portable apps`, shortcuts on the desktop and in the Start menu, and an entry in Windows' list of apps that removes it again. Installing a newer version keeps the settings it saved in its folder.

A zip saves a lot of time for an app with thousands of small files, which flash drives are slow at. A single installer gains nothing from it, since installers are compressed already. Zips with a password can't be used.

## Keeping installers up to date

Paste a link into an app's Download link and press Download, or Update if the app is already on the list. It can be:

- **a GitHub project,** such as `github.com/ip7z/7zip`. The newest release is used. If it has several files for Windows, you pick one, and later updates take the same kind of file.
- **a direct link to an installer** that stays the same for every version, such as `https://download.anydesk.com/AnyDesk.exe`. A link with a version number in it keeps giving that version, so it has to be replaced by hand.

Update only replaces the installer on the drive. The next install uses it. The app's name, presets, silent switches and the other files in its folder stay. The old installer stays too until the new one has arrived completely, and if there's nothing newer, nothing changes. On GitHub the file's SHA-256 is checked as well.

Maintenance, App updates lists every app that has a link and updates one or all of them. Links that open a web page don't work, because the installer has to come straight from the link.

## Installers that ask questions

A silent install asks nothing and takes the installer's own default choices. To make a different choice every time, add it to the silent switches, such as `/COMPONENTS=` for Inno Setup or a property for an MSI. Its maker's site lists what it accepts.

To choose on the spot, set the app to install "In its own window". Its normal window opens and the queue waits for the answer. Silent Inno Setup and NSIS installs carry on in the meantime.

## Your shop's details

<img src="docs/screenshots/contact.png" width="420" alt="The contact card a customer sees">

Fill in the name, phone, website and logo under Maintenance, Shop details. After an install, each PC then gets:

- a contact card with your logo, on the desktop and in the Start menu. It's one web page in `C:\ProgramData\Shop details` that opens without internet.
- your name, phone, hours and website in Windows, under Settings, System, About. If the PC's maker already filled those in, theirs stay.

Nothing runs in the background. "Try on this PC" shows what a customer gets, and "Remove from this PC" takes all of it away.

## Install data

Every install adds a line to `stats\installs.csv` on the drive, which Excel can open. It holds:

- the PC's make, model, processor, memory, kind of disk and Windows version
- the app, its installer type and size, and the folder it was installed to
- the estimate, the real copy and install times, and the result with its exit code

It's there to make estimates and installs better later. It stays on the drive and isn't sent anywhere. Names of people and PCs, serial numbers and network addresses are left out. To start over, delete the file.

## Antivirus

Antivirus programs sometimes delete installers from the drive or in the middle of a copy. PM Installer can exclude its own `apps` folder and its copy folder from Windows Defender. It asks first, and takes the exclusion out again when it closes, unless you choose to keep it. Files in an excluded folder aren't scanned at all, so only add installers you trust.

## Updates

It looks for a newer release when it opens, downloads it quietly and starts using it the next time it opens. Only the exe is replaced; `apps`, `apps.toml`, `logs`, `shop` and `stats` are never touched. It waits while anything is installing, and without internet it carries on as it is. This can be turned off under Maintenance.

It goes online for that, and when you press Download or Update for an app. It sends nothing about you or the PC.

## What's in the folder

    PMInstaller.exe
    apps.toml      your apps, commands and settings
    apps\          your installers
    logs\          one file per run, and a backup of apps.toml
    shop\          your logo, if you added one
    stats\         a line for every install

To move to another drive, copy the folder.

## Build

You need [Rust](https://rustup.rs) with the MSVC tools and a Windows SDK.

    cargo build --release

`demo.ps1` opens it with dummy data: the installers, antivirus and restart are all pretend. `cargo test --features dev` runs the tests. The rules the app follows are in [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md).

To release, set the version in `Cargo.toml`, then push a tag such as `v0.6.0`. A workflow tests, builds and publishes it.

## Licence

[MIT](LICENSE). The Inter font has [its own licence](assets/fonts/LICENSE-inter.txt).
