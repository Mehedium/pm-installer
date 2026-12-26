//! Runs PowerShell and reports what really happened.

use crate::win::{self, Program, Signal};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

pub struct Output {
    pub code: u32,
    pub text: String,
    pub stopped: bool,
    /// When it opened a window of its own. From then on it's up to whoever sits in front of it.
    pub opened: Option<Duration>,
    /// How long PowerShell needed before it got to the script.
    pub start: Option<Duration>,
}

/// What's known about a script while it runs.
pub enum News {
    /// The end of what it has printed so far.
    Printed(String),
    Opened(Duration),
}

/// PowerShell carries on after most errors and exits with 0. This makes any error, thrown or
/// not, end the script with a real failure code, and passes on the code of the last program run.
///
/// One that's started ahead first does what most scripts need, without going online, and then
/// waits for its signal.
const WRAPPER: &str = r#"param([string]$Script, [string]$Begun, [long]$Go)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
if ($Go) {
    & {
        $gate = New-Object System.Threading.EventWaitHandle $false, 'ManualReset'
        $gate.SafeWaitHandle = New-Object Microsoft.Win32.SafeHandles.SafeWaitHandle ([IntPtr]$Go), $true
        if (-not $gate.WaitOne(0)) {
            try {
                [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol
                $page = [uri]'https://localhost/'
                [void][Net.WebRequest]::Create($page).Proxy.GetProxy($page)
                [void][Net.ServicePointManager]::FindServicePoint($page)
                [void](Get-Command Invoke-RestMethod, Invoke-Expression, Start-Process, New-Object, Out-Default)
                [void](Invoke-RestMethod ([uri]$PSCommandPath).AbsoluteUri -UseBasicParsing)
                Invoke-Expression '$null'
            } catch { }
            [void]$gate.WaitOne()
        }
        $gate.Close()
    }
    $Error.Clear()
}
$global:LASTEXITCODE = 0
if ($Begun) { [IO.File]::Create($Begun).Close() }
try { & $Script | Out-Default } catch { [Console]::Error.WriteLine(($_ | Out-String).Trim()); exit 1 }
exit $LASTEXITCODE
"#;

/// The same for cmd. Without the first line of it, letters outside English would arrive broken.
const BATCH: &str = "@echo off\r\nchcp 65001 >nul\r\ncall \"%~dp0command.cmd\"\r\nexit /b %errorlevel%\r\n";

/// Text PowerShell 5.1 reads as UTF-8 only with this mark in front.
pub fn write_script(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, [b"\xef\xbb\xbf", text.as_bytes()].concat())
}

/// A folder for one script, gone when this is.
struct Dir(PathBuf);

impl Dir {
    fn new(work: &Path) -> io::Result<Dir> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = work.join(format!("run-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&dir).map(|()| Dir(dir))
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = crate::files::clear(&self.0);
    }
}

struct Started {
    program: Program,
    dir: Dir,
}

impl Started {
    /// Starts PowerShell for the script `command.ps1` in `dir`, which may still be on its way when
    /// there's a signal to wait for.
    fn powershell(dir: Dir, go: Option<&Signal>) -> io::Result<Started> {
        let wrapper = dir.file("run.ps1");
        write_script(&wrapper, WRAPPER)?;
        let line = format!(
            "\"{}\" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" -Script \"{}\" -Begun \"{}\" -Go {}",
            powershell(),
            wrapper.display(),
            dir.file("command.ps1").display(),
            dir.file("begun").display(),
            go.map_or(0, Signal::number),
        );
        Started::new(dir, &line, go)
    }

    fn cmd(dir: Dir, script: &str) -> io::Result<Started> {
        let batch = dir.file("run.cmd");
        fs::write(&batch, BATCH)?;
        fs::write(dir.file("command.cmd"), script.lines().collect::<Vec<_>>().join("\r\n") + "\r\n")?;
        let line = format!("\"{}\\System32\\cmd.exe\" /d /s /c \"\"{}\"\"", windows(), batch.display());
        Started::new(dir, &line, None)
    }

    fn new(dir: Dir, line: &str, go: Option<&Signal>) -> io::Result<Started> {
        Program::start_with(line, &dir.0, Some(&dir.file("output.txt")), go).map(|program| Started { program, dir })
    }
}

/// A PowerShell that has started already and waits for a script. Waiting takes it no processor
/// time, and it ends when this is dropped, or with PM Installer.
pub struct Ready(Option<(Started, Signal)>);

impl Ready {
    pub fn new(work: &Path) -> io::Result<Ready> {
        let signal = Signal::new()?;
        let started = Started::powershell(Dir::new(work)?, Some(&signal))?;
        started.program.tie(true);
        Ok(Ready(Some((started, signal))))
    }

    /// None if it has ended in the meantime.
    fn go(mut self, script: &str) -> Option<io::Result<Started>> {
        let (started, signal) = self.0.take()?;
        if started.program.wait(0).is_some() {
            return None;
        }
        started.program.tie(false);
        Some(write_script(&started.dir.file("command.ps1"), script).map(|()| {
            signal.give();
            started
        }))
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        if let Some((started, _)) = &self.0 {
            started.program.stop();
            // Its folder can't go before it has.
            started.program.wait(2000);
        }
    }
}

pub fn run(script: &str, work: &Path, stop: &AtomicBool) -> io::Result<Output> {
    command(script, false, None, work, stop, &mut |_| {})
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

/// Runs a script in PowerShell, one that's `ready` if there is, or in `cmd`, and tells what happens
/// on the way.
pub fn command(script: &str, cmd: bool, ready: Option<Ready>, work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(News)) -> io::Result<Output> {
    let (since, time, before) = (Instant::now(), SystemTime::now(), win::windows());
    let started = if cmd {
        Started::cmd(Dir::new(work)?, script)?
    } else if let Some(started) = ready.and_then(|r| r.go(script)) {
        started?
    } else {
        let dir = Dir::new(work)?;
        write_script(&dir.file("command.ps1"), script)?;
        Started::powershell(dir, None)?
    };
    let Started { program, dir } = &started;
    let out = dir.file("output.txt");
    let (mut stopped, mut opened) = (false, None);
    let (mut read, mut told) = (0, Instant::now());
    let code = loop {
        if let Some(code) = program.wait(100) {
            break code;
        }
        if stop.load(Ordering::Relaxed) {
            stopped = true;
            program.stop();
            continue;
        }
        if opened.is_none() && program.opened(&before) {
            opened = Some(since.elapsed());
            tell(News::Opened(since.elapsed()));
        }
        let size = fs::metadata(&out).map_or(0, |m| m.len());
        // Often enough to follow, and seldom enough for a slow PC.
        if size != read && told.elapsed() > Duration::from_millis(250) {
            (read, told) = (size, Instant::now());
            tell(News::Printed(end_of(&out, size)));
        }
    };
    let begun = fs::metadata(dir.file("begun")).and_then(|m| m.modified()).ok();
    Ok(Output { code, text: printed(&fs::read(&out).unwrap_or_default()), stopped, opened, start: begun.and_then(|b| b.duration_since(time).ok()) })
}

/// What a program printed, as it would look in its window at the end.
fn printed(bytes: &[u8]) -> String {
    // Some of Windows' own tools put a zero after every letter.
    let text = String::from_utf8_lossy(bytes).replace('\0', "");
    let lines = text.split('\n').map(|line| {
        // A line that's written over again and again, such as a percentage, ends up as its last.
        let line = line.trim_end_matches('\r');
        line.rsplit('\r').find(|part| !part.trim().is_empty()).unwrap_or_default()
    });
    lines.collect::<Vec<_>>().join("\n").trim_matches(['\u{feff}', '\n', ' ']).to_owned()
}

/// The last lines of it.
fn end_of(file: &Path, size: u64) -> String {
    const LINES: usize = 200;
    let from = size.saturating_sub(32_768);
    let mut bytes = Vec::new();
    let _ = File::open(file).and_then(|mut f| f.seek(SeekFrom::Start(from)).and_then(|_| f.read_to_end(&mut bytes)));
    // It starts in the middle of a line.
    let whole = if from == 0 { 0 } else { bytes.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1) };
    let text = printed(&bytes[whole..]);
    let skip = text.lines().count().saturating_sub(LINES);
    text.lines().skip(skip).collect::<Vec<_>>().join("\n")
}

fn windows() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())
}

pub fn powershell() -> String {
    windows() + "\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"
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

    fn work() -> PathBuf {
        std::env::temp_dir().join("pm installer shell-test")
    }

    fn go(script: &str) -> (u32, String) {
        let out = run(script, &work(), &AtomicBool::new(false)).unwrap();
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
            let out = run("Start-Sleep 60", &work(), &stop).unwrap();
            assert!(out.stopped && out.code != 0 && started.elapsed().as_secs() < 20);
        });
    }

    #[test]
    fn cmd_reports_real_results() {
        let checks: [(&str, u32, &str); 8] = [
            ("echo হ্যালো\nif 1==1 (\n  echo two lines\n)", 0, "হ্যালো\ntwo lines"),
            ("echo before\nexit 7", 7, "before"),
            ("echo before\nexit /b 3010", 3010, "before"),
            ("no-such-tool", 1, "is not recognized"),
            ("set \"a=100%%\"\necho %a% & echo on stderr>&2", 0, "100%"),
            ("cd /d C:\\ && cd", 0, "C:\\"),
            // There's nobody to press a key.
            ("pause\necho after", 0, "after"),
            ("ping -n 1 127.0.0.1 >nul & exit /b 5", 5, ""),
        ];
        std::thread::scope(|s| {
            for (script, code, text) in checks {
                s.spawn(move || {
                    let out = command(script, true, None, &work(), &AtomicBool::new(false), &mut |_| {}).unwrap();
                    // 9009 is cmd's own code for a word it doesn't know.
                    assert!((out.code == code || out.code == 9009 && script == "no-such-tool") && out.text.contains(text) && !out.text.contains("chcp"), "{script:?} gave {}: {}", out.code, out.text);
                });
            }
        });
    }

    #[test]
    fn a_ready_one_waits_without_working() {
        let ready = Ready::new(&work()).unwrap();
        let (dir, busy) = (ready.0.as_ref().unwrap().0.dir.0.clone(), |r: &Ready| r.0.as_ref().unwrap().0.program.worked());
        // Until it has done all it can do ahead.
        let mut worked = -1.0;
        while busy(&ready) != worked {
            worked = busy(&ready);
            thread::sleep(Duration::from_millis(1500));
        }
        assert!(worked > 0.05, "{worked}");
        let since = Instant::now();
        let out = command("Write-Output \"héllo $($Error.Count)\"\ncmd /c exit 5", false, Some(ready), &work(), &AtomicBool::new(false), &mut |_| {}).unwrap();
        println!("ready: {:?} until the script began, {:?} in all", out.start.unwrap(), since.elapsed());
        assert_eq!((out.code, out.text.as_str(), out.stopped, out.opened), (5, "héllo 0", false, None));
        assert!(out.start.unwrap() < Duration::from_millis(1000) && !dir.exists());

        // Its script may be wrong, and it still says so.
        let out = command("Get-Item C:\\no\\such\\file", false, Some(Ready::new(&work()).unwrap()), &work(), &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert!(out.code == 1 && out.text.contains("no\\such\\file"), "{}", out.text);

        // One that isn't needed leaves nothing behind.
        let ready = Ready::new(&work()).unwrap();
        let dir = ready.0.as_ref().unwrap().0.dir.0.clone();
        assert!(dir.exists());
        drop(ready);
        assert!(!dir.exists());
        // And one that has ended is replaced.
        let ready = Ready::new(&work()).unwrap();
        ready.0.as_ref().unwrap().0.program.stop();
        ready.0.as_ref().unwrap().0.program.wait(5000);
        let out = command("exit 3", false, Some(ready), &work(), &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(out.code, 3);
    }

    #[test]
    fn tells_what_it_prints_on_the_way() {
        for (cmd, script) in [(false, "1..3 | % { \"line $_\"; Start-Sleep -Milliseconds 900 }"), (true, "echo line 1\nping -n 2 127.0.0.1 >nul\necho line 2\nping -n 2 127.0.0.1 >nul\necho line 3")] {
            let mut said = Vec::new();
            let out = command(script, cmd, None, &work(), &AtomicBool::new(false), &mut |news| if let News::Printed(text) = news { said.push(text) }).unwrap();
            assert_eq!(out.text, "line 1\nline 2\nline 3");
            assert!(said.first().is_some_and(|s| s == "line 1") && said.iter().any(|s| s == "line 1\nline 2"), "{said:?}");
        }
    }

    /// Outside the screen, so it's in nobody's way.
    #[test]
    fn notices_a_window() {
        const WINDOW: &str = r#"Start-Sleep -Milliseconds 700
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms 'public class Quiet : System.Windows.Forms.Form { protected override bool ShowWithoutActivation { get { return true; } } }'
$form = New-Object Quiet -Property @{ ShowInTaskbar = $false; StartPosition = 'Manual'; Left = -9000; Top = -9000; Width = 200; Height = 100 }
$timer = New-Object System.Windows.Forms.Timer -Property @{ Interval = 1500 }
$timer.add_Tick({ $form.Close() })
$timer.Start()
[void]$form.ShowDialog()
'closed'"#;
        let (since, mut told) = (Instant::now(), 0);
        let out = command(WINDOW, false, None, &work(), &AtomicBool::new(false), &mut |news| told += matches!(news, News::Opened(_)) as u32).unwrap();
        let opened = out.opened.expect("it opened a window");
        assert!(told == 1 && out.text.ends_with("closed") && opened > Duration::from_millis(700) && opened + Duration::from_millis(1200) < since.elapsed(), "after {opened:?} of {:?}: {}", since.elapsed(), out.text);
    }

    /// With a real console, which shows up in the taskbar for a moment.
    #[test]
    #[ignore = "opens a window"]
    fn notices_a_console() {
        win::TERMINAL_COUNTS.store(true, Ordering::Relaxed);
        for (cmd, script) in [(true, "ping -n 2 127.0.0.1 >nul\nstart /min cmd /c ping -n 3 127.0.0.1\nping -n 5 127.0.0.1 >nul"), (false, "Start-Sleep 1; cmd /c 'start /min /wait cmd /c ping -n 3 127.0.0.1'")] {
            let since = Instant::now();
            let out = command(script, cmd, None, &work(), &AtomicBool::new(false), &mut |_| {}).unwrap();
            println!("cmd {cmd}: {:?} of {:?}, PowerShell {:?}", out.opened, since.elapsed(), out.start);
            assert!(out.opened.is_some_and(|o| o > Duration::from_secs(1) && o < Duration::from_secs(3)));
        }
    }

    #[test]
    fn reads_what_tools_print() {
        assert_eq!(printed(b"a\r\nb\r\n\r\n"), "a\nb");
        assert_eq!(printed(b"Working\r\n\r 10%\r 20%\r 100%\r\nDone\r\n"), "Working\n 100%\nDone");
        assert_eq!(printed(b"5%\r6%\r"), "6%");
        assert_eq!(printed(b"V\0e\0r\0i\0f\0y\0\r\0\n\0"), "Verify");
        let file = work().join(format!("long-{}.txt", std::process::id()));
        fs::create_dir_all(work()).unwrap();
        let all = (0..9000).map(|i| format!("line {i}\r\n")).collect::<String>();
        fs::write(&file, &all).unwrap();
        let end = end_of(&file, all.len() as u64);
        assert!(end.lines().count() == 200 && end.starts_with("line 8800\n") && end.ends_with("\nline 8999"));
        let _ = fs::remove_file(file);
    }

    #[test]
    fn quotes() {
        assert_eq!(quote("C:\\it's"), "'C:\\it''s'");
        let tricky = "it\u{2019}s \u{2018}so\u{201b}";
        assert_eq!(go(&format!("Write-Output {}", quote(tricky))), (0, tricky.into()));
    }
}
