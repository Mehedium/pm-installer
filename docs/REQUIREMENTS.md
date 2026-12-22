# PM Installer requirements

A small Windows app for a repair shop. It runs from a flash drive, and installs the ticked apps on a customer's PC.

## Target PCs

- Windows 10 and 11, 64-bit only.
- Often a fresh Windows install: no graphics driver, no Visual C++ runtime, no internet.
- Mostly weak laptops with 4-8 GB RAM.

The app therefore draws its window with the CPU only, needs nothing installed first, works fully offline, and does no work while idle.

## On the drive

    PM Installer.exe
    apps.toml      the list of apps and commands
    apps\          one folder per app
    logs\          one file per run, plus a backup of apps.toml

One folder, copied anywhere, on any drive letter.

## Apps

1. Tick apps and install them all.
2. Add, edit and delete apps inside the app. The user supplies every installer file.
3. Presets such as Home and Office tick a set of apps.
4. Silent switches are filled in for installer types the app recognises. Anything else opens its own window.
5. By default an app is copied to the PC first, then installed. Any app can be set to install straight from the drive. The app also does that by itself when disk space is low.
6. Test install runs one app and records the name Windows gives it. That name later proves an install worked and marks apps that are already installed.

## Install queue

1. Inno Setup and NSIS installers, which are known to be safe together, run side by side. MSI, installers that may contain an MSI, and installers that open a window run one at a time.
2. At most 1 install at a time with 4 GB RAM or a hard disk, 2 with 8 GB, 4 above that.
3. If Windows reports another install running (1618), wait and retry.
4. Success needs a good exit code and the app showing up in Windows' list of installed apps. When that can't be checked, the result says so.
5. Every app shows its icon, its elapsed time and an estimate from how long it took before, never an invented percentage. The whole run shows the same.
6. Installers are told not to restart the PC. One "restart needed" notice at the end.
7. Every install has a Cancel button, and the whole run has one too. Stopping one doesn't lose the rest. If it's an installer that Windows may not undo cleanly, the app asks first.

## Errors

1. Every failure, wait and workaround says what happened, why, and what to do next.
2. The technical details (exit code, Windows' message, command, file, the end of the installer's log) are one click away and can be copied.
3. A crash writes `logs\crash.txt` and says so.

## Commands

1. PowerShell commands are saved once with a name, then run with a click. There is no live console.
2. They can be ticked to run after the apps.
3. The result shows the real exit code and output.

## File protection

1. Every file's SHA-256 is stored when it is added, and checked right before that file runs. A mismatch blocks the install.
2. The file check compares every app file and saved command with its stored hash. It only runs when clicked.
3. Missing or changed files can be copied back from the main PC's folder.
4. A button excludes the apps folder and the copy folder from Windows Defender. It is never done without a click. On customer PCs it is removed when the app closes. On the main shop PC it can be kept.
5. Other antivirus programs have to be set by hand. The app names the one that is active and shows the folder to add.

An exclusion doesn't protect files an installer unpacks elsewhere, and it lets a real threat through as well as a false alarm.

## Updates

1. It looks for a newer GitHub release when it opens, unless that's turned off, and when asked.
2. Without internet it carries on: no message, no wait.
3. A new version is downloaded beside the exe and its SHA-256 is checked. It takes over when the app closes, or right away with Update now.
4. Only the exe is ever replaced. Nothing is downloaded or replaced during an install.

## Trying it out

`demo.ps1` opens the app with dummy data. Its installers, antivirus and restart are all pretend, and closing it deletes everything it made.

## Look

One dark theme on every screen, built on the Rust APP Playbook.

- Content uses the whole width of the window. Wider windows get more columns.
- The still halftone artwork lies behind it, the same on the left and right, and dim in the middle.
- Buttons are translucent glass. In a row they're all the same width, and the one that goes ahead is always on the right.
- Nothing is said twice on one screen.
- Accent `#47C6FF`, text `#E8F6FC`, controls are white at low opacity, font Inter.
- Running installs show a moving row of halftone dots.
- The app icon comes from `branding\ico`. The taskbar icon turns to the "done" or "failed" version when a run ends.
