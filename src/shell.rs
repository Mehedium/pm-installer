//! Runs PowerShell and reports what really happened.

use crate::win::Program;
use std::{
    fs, io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

pub struct Output {
    pub code: u32,
    pub text: String,
    pub stopped: bool,
}

/// PowerShell carries on after most errors and exits with 0. This makes any error, thrown or
/// not, end the script with a real failure code, and passes on the code of the last program run.
const WRAPPER: &str = r#"param([string]$Script)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
$global:LASTEXITCODE = 0
try { & $Script | Out-Default } catch { [Console]::Error.WriteLine(($_ | Out-String).Trim()); exit 1 }
exit $LASTEXITCODE
"#;

/// Text PowerShell 5.1 reads as UTF-8 only with this mark in front.
pub fn write_script(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, [b"\xef\xbb\xbf", text.as_bytes()].concat())
}

pub fn run(script: &str, work: &Path, stop: &AtomicBool) -> io::Result<Output> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = work.join(format!("run-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(&dir)?;
    let result = run_in(script, &dir, stop);
    let _ = crate::files::clear(&dir);
    result
}

/// Stops it when it takes longer than `limit`.
pub fn run_within(script: &str, work: &Path, limit: Duration) -> io::Result<Output> {
    let stop = Arc::new(AtomicBool::new(false));
    let bell = stop.clone();
    thread::spawn(move || {
        thread::sleep(limit);
        bell.store(true, Ordering::Relaxed);
    });
    run(script, work, &stop)
}

fn run_in(script: &str, dir: &Path, stop: &AtomicBool) -> io::Result<Output> {
    let (wrapper, user, out) = (dir.join("run.ps1"), dir.join("command.ps1"), dir.join("output.txt"));
    write_script(&wrapper, WRAPPER)?;
    write_script(&user, script)?;
    let line = format!(
        "\"{}\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" -Script \"{}\"",
        powershell(),
        wrapper.display(),
        user.display()
    );
    let program = Program::start(&line, dir, Some(&out))?;
    let mut stopped = false;
    let code = loop {
        if let Some(code) = program.wait(100) {
            break code;
        }
        if stop.load(Ordering::Relaxed) {
            stopped = true;
            program.stop();
        }
    };
    let text = String::from_utf8_lossy(&fs::read(&out).unwrap_or_default()).replace("\r\n", "\n").trim_matches(['\u{feff}', '\n', ' ']).to_owned();
    Ok(Output { code, text, stopped })
}

pub fn powershell() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()) + "\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"
}

/// Quotes text so PowerShell reads it literally. It takes curly quotes for straight ones.
pub fn quote(s: impl std::fmt::Display) -> String {
    let mut out = String::from("'");
    for c in s.to_string().chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            out.push(c);
        }
    }
    out + "'"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(script: &str) -> (u32, String) {
        let out = run(script, &std::env::temp_dir().join("pm installer shell-test"), &AtomicBool::new(false)).unwrap();
        (out.code, out.text)
    }

    #[test]
    fn reports_real_results() {
        let checks: [(&str, u32, &str); 7] = [
            ("Write-Output 'héllo'", 0, "héllo"),
            ("Write-Output 'before'\nexit 7", 7, "before"),
            ("Get-Item C:\\no\\such\\file\nWrite-Output 'carried on'", 1, "no\\such\\file"),
            ("throw 'broken'", 1, "broken"),
            ("cmd /c exit 5", 5, ""),
            ("if (", 1, ""),
            ("Write-Output it''s", 0, "it"),
        ];
        std::thread::scope(|s| {
            for (script, code, text) in checks {
                s.spawn(move || {
                    let (c, t) = go(script);
                    assert!(c == code && t.contains(text) && !t.contains("carried on"), "{script:?} gave {c}: {t}");
                });
            }
        });
    }

    #[test]
    fn can_be_stopped() {
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                stop.store(true, Ordering::Relaxed);
            });
            let started = std::time::Instant::now();
            let out = run("Start-Sleep 60", &std::env::temp_dir().join("pm installer shell-test"), &stop).unwrap();
            assert!(out.stopped && out.code != 0 && started.elapsed().as_secs() < 20);
        });
    }

    #[test]
    fn quotes() {
        assert_eq!(quote("C:\\it's"), "'C:\\it''s'");
        let tricky = "it\u{2019}s \u{2018}so\u{201b}";
        assert_eq!(go(&format!("Write-Output {}", quote(tricky))), (0, tricky.into()));
    }
}
