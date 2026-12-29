//! `finally` when Ctrl+C stops a script on Windows (parity row 17-008). The
//! event goes to every process of a console, so a PowerShell helper gets a
//! console of its own, starts the program in it and sends the event there.
#![cfg(windows)]
use std::{fs, os::windows::process::CommandExt, path::PathBuf, process::Command};

const KSCRIPT: &str = env!("CARGO_BIN_EXE_kscript");
const CREATE_NEW_CONSOLE: u32 = 0x10;

/// Writes the exit code, the milliseconds from the event and what was printed
/// to `result.txt`.
const HELPER: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Win -Name Console -MemberDefinition @'
[DllImport("kernel32.dll")] public static extern bool SetConsoleCtrlHandler(System.IntPtr handler, bool add);
[DllImport("kernel32.dll")] public static extern bool GenerateConsoleCtrlEvent(uint kind, uint group);
'@
# A runner may have switched Ctrl+C off, and a child takes that over.
[void][Win.Console]::SetConsoleCtrlHandler([IntPtr]::Zero, $false)
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.FileName = $env:CTRL_C_PROGRAM
$start.Arguments = $env:CTRL_C_ARGUMENTS
$start.WorkingDirectory = $env:CTRL_C_FOLDER
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$child = [System.Diagnostics.Process]::Start($start)
$first = $child.StandardOutput.ReadLine()
Start-Sleep -Milliseconds 500
# The event reaches this helper too, which must stay.
[void][Win.Console]::SetConsoleCtrlHandler([IntPtr]::Zero, $true)
$clock = [System.Diagnostics.Stopwatch]::StartNew()
[void][Win.Console]::GenerateConsoleCtrlEvent(0, 0)
$rest = $child.StandardOutput.ReadToEndAsync()
# A second event once the file that a test names is there.
if ($env:CTRL_C_AGAIN) {
  $again = Join-Path $env:CTRL_C_FOLDER $env:CTRL_C_AGAIN
  while (-not (Test-Path -LiteralPath $again) -and $clock.ElapsedMilliseconds -lt 4000) { Start-Sleep -Milliseconds 20 }
  [void][Win.Console]::GenerateConsoleCtrlEvent(0, 0)
}
if (-not $child.WaitForExit(60000)) { $child.Kill(); $child.WaitForExit() }
$lines = @("$($child.ExitCode)", "$($clock.ElapsedMilliseconds)", "$first")
$lines += $rest.Result -split "`r?`n" | Where-Object { $_ -ne '' }
Set-Content -LiteralPath (Join-Path $env:CTRL_C_FOLDER 'result.txt') -Value $lines
"#;

/// The words of a program and its flags, as one line that Windows splits.
fn arguments(words: &str, flags: &[&std::ffi::OsStr]) -> String {
    let flags = flags
        .iter()
        .map(|f| format!(" \"{}\"", f.to_string_lossy()));
    format!("{words}{}", flags.collect::<String>())
}

/// Ignores Ctrl+C, says it started, and nine seconds later that it lived on.
#[cfg(feature = "host")]
const STUBBORN: &str = r#"extern "system" {
    fn SetConsoleCtrlHandler(handler: usize, add: i32) -> i32;
}
fn main() {
    unsafe { SetConsoleCtrlHandler(0, 1) };
    let file = std::env::args().nth(1).unwrap();
    std::fs::write(format!("{file}.started"), "").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(9));
    std::fs::write(format!("{file}.lived"), "").unwrap();
}"#;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(name: &str, source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ks-stop-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        fs::write(dir.join("helper.ps1"), HELPER).unwrap();
        Self(dir)
    }

    /// The script, then what `build` makes of it, with its words.
    fn ways(&self) -> [(PathBuf, &'static str); 2] {
        let built = self.0.join("built.exe");
        let made = Command::new(KSCRIPT)
            .args(["build", "main.kscript", "--out", "built.exe"])
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        [(KSCRIPT.into(), "main.kscript"), (built, "")]
    }

    /// Exit code, milliseconds from Ctrl+C and the lines that were printed.
    fn stopped(&self, way: &(PathBuf, &str)) -> (i64, u64, Vec<String>) {
        self.stopped_twice(way, "", &[])
    }

    /// The same with a second Ctrl+C once the file `again` is there.
    fn stopped_twice(
        &self,
        (program, words): &(PathBuf, &str),
        again: &str,
        flags: &[&std::ffi::OsStr],
    ) -> (i64, u64, Vec<String>) {
        let _ = fs::remove_file(self.0.join("result.txt"));
        let system = std::env::var_os("SystemRoot").unwrap();
        let shell = PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let status = Command::new(shell)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
            ])
            .args(["-File", "helper.ps1"])
            .current_dir(&self.0)
            .env("CTRL_C_PROGRAM", program)
            .env("CTRL_C_ARGUMENTS", arguments(words, flags))
            .env("CTRL_C_AGAIN", again)
            .env("CTRL_C_FOLDER", &self.0)
            .creation_flags(CREATE_NEW_CONSOLE)
            .status()
            .unwrap();
        assert!(status.success(), "the helper failed: {status}");
        let result = fs::read_to_string(self.0.join("result.txt")).unwrap();
        let mut lines = result.lines().map(str::to_owned);
        let code = lines.next().unwrap().parse().unwrap();
        let took = lines.next().unwrap().parse().unwrap();
        (code, took, lines.collect())
    }
}

#[test]
fn each_finally_runs_and_no_catch_does() {
    let folder = Folder::new(
        "loop",
        r#"fn work() {
    var n = 0
    while true { n += 1 }
}
try {
    try {
        echo "start"
        work()
    } catch {
        echo "caught"
    } finally {
        echo "tidied"
    }
} catch Math {
    echo "math"
} finally {
    echo "outer"
}
echo "after"
"#,
    );
    for way in folder.ways() {
        let (code, _, shown) = folder.stopped(&way);
        assert_eq!(
            (code, shown),
            (
                130,
                ["start", "tidied", "outer"].map(str::to_owned).to_vec()
            ),
            "{way:?}"
        );
    }
}

#[test]
fn a_finally_that_does_not_end_is_stopped_after_five_seconds() {
    let folder = Folder::new(
        "hang",
        r#"try {
    echo "start"
    while true { }
} finally {
    echo "tidying"
    while true { }
}
"#,
    );
    for way in folder.ways() {
        let (code, took, shown) = folder.stopped(&way);
        assert_eq!(
            (code, shown),
            (130, ["start", "tidying"].map(str::to_owned).to_vec()),
            "{way:?}"
        );
        assert!(took >= 4000, "{took}");
    }
}

/// The second Ctrl+C ends the process at once, and a program that ignores the
/// event with it.
#[cfg(feature = "host")]
#[test]
fn a_second_ctrl_c_leaves_no_started_program() {
    let folder = Folder::new(
        "twice",
        "import \"acme/run\" as run\ntry {\n    echo \"start\"\n    while true { }\n} \
         finally {\n    run.start(\"late\")\n}\n",
    );
    let dir = &folder.0;
    fs::write(dir.join("stubborn.rs"), STUBBORN).unwrap();
    let helper = dir.join("stubborn.exe");
    let made = Command::new("rustc")
        .arg(dir.join("stubborn.rs"))
        .arg("-o")
        .arg(&helper)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    fs::create_dir(dir.join("run")).unwrap();
    fs::write(
        dir.join("run/index.kscript"),
        "export fn start(file: string): map => hostProcess([file], 30s)\n",
    )
    .unwrap();
    fs::write(
        dir.join("run/kscript.json"),
        r#"{"schemaVersion":1,"name":"acme/run","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("kscript.json"),
        r#"{"schemaVersion":1,"dependencies":{"acme/run":{"path":"run","host":["exec"]}}}"#,
    )
    .unwrap();
    let locked = Command::new(KSCRIPT)
        .args(["lock", "main.kscript"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(locked.status.success(), "{locked:?}");
    for way in folder.ways() {
        let since = std::time::Instant::now();
        let flags = ["--exec".as_ref(), helper.as_os_str()];
        let (code, _, shown) = folder.stopped_twice(&way, "late.started", &flags);
        assert_eq!(
            (code, shown),
            (130, ["start"].map(str::to_owned).to_vec()),
            "{way:?}"
        );
        assert!(dir.join("late.started").exists(), "{way:?}");
        // Longer than a program that is left would still sleep.
        std::thread::sleep(std::time::Duration::from_secs(11).saturating_sub(since.elapsed()));
        assert!(!dir.join("late.lived").exists(), "{way:?}");
        fs::remove_file(dir.join("late.started")).unwrap();
    }
}
