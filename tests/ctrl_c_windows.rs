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
if (-not $child.WaitForExit(60000)) { $child.Kill(); $child.WaitForExit() }
$lines = @("$($child.ExitCode)", "$($clock.ElapsedMilliseconds)", "$first")
$lines += $rest.Result -split "`r?`n" | Where-Object { $_ -ne '' }
Set-Content -LiteralPath (Join-Path $env:CTRL_C_FOLDER 'result.txt') -Value $lines
"#;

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
    fn stopped(&self, (program, words): &(PathBuf, &str)) -> (i64, u64, Vec<String>) {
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
            .env("CTRL_C_ARGUMENTS", words)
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
