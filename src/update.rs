#[cfg(all(feature = "host", feature = "ide"))]
mod libraries;

// Only the embedded bootstrap is interpreted. The remote version lines are data.
use crate::json::json;
use crate::modules::release;
use crate::named;
use crate::{Result, diagnostic, usage};
use serde_json::Value;
use std::{
    cmp::Ordering,
    env,
    ffi::OsString,
    path::Path,
    process::{Command, ExitCode, Stdio},
};

/// What a person asked `kscript update` for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Request<'a> {
    /// The newest one above the one in use.
    Newer,
    /// The newest final release, up or down.
    Stable,
    /// The newest release candidate above the newest final release.
    Candidate,
    /// This release, up or down.
    Exact(&'a str),
}

/// The releases that install.sh on main names.
#[derive(Debug, Default)]
struct Pins {
    stable: Option<String>,
    /// One for each number that has no final release yet.
    candidates: Vec<String>,
}

/// What this computer keeps beside the installed release.
pub(crate) trait Computer {
    /// The release that this computer uses.
    fn in_use(&self) -> String;
    /// Keeps an older release beside the installed one and uses it.
    fn choose(&self, version: &str) -> Result<()>;
    /// Goes back to the installed release.
    fn forget(&self) -> Result<()>;
    /// What still picks another release where the person stands.
    fn still_here(&self, version: &str) -> Option<Value>;
}

fn order(a: &str, b: &str) -> Ordering {
    match (release(a), release(b)) {
        (Some(a), Some(b)) => a.compare(&b),
        _ => a.cmp(b),
    }
}

/// `0.18.0` of `0.18.0-rc.2`.
fn number(version: &str) -> &str {
    version
        .split_once('-')
        .map_or(version, |(number, _)| number)
}

fn candidate(version: &str) -> bool {
    version.contains('-')
}

fn request(words: &[String]) -> Result<Request<'_>> {
    match words {
        [] => Ok(Request::Newer),
        [word] if word == "--stable" => Ok(Request::Stable),
        [word] if word == "--rc" => Ok(Request::Candidate),
        [word] => {
            let version = word.strip_prefix('v').unwrap_or(word);
            release(version)
                .map(|_| Request::Exact(version))
                .ok_or_else(usage)
        }
        _ => Err(usage()),
    }
}

/// The lines of install.sh. One `version=` line, as every updater before this
/// one reads it, and at most one `candidate=` line for each number. Anything
/// else is None, and then nothing changes.
fn pins(text: &str) -> Option<Pins> {
    let mut versions = vec![];
    let mut pins = Pins::default();
    for line in text.lines() {
        let line = line.trim_start_matches(' ');
        if let Some(value) = line.strip_prefix("version=") {
            release(value)?;
            versions.push(value);
        } else if let Some(value) = line.strip_prefix("candidate=") {
            release(value)?;
            let doubled = pins.candidates.iter().any(|v| number(v) == number(value));
            if !candidate(value) || doubled {
                return None;
            }
            pins.candidates.push(value.to_owned());
        }
    }
    let [version] = versions[..] else {
        return None;
    };
    if !candidate(version) {
        pins.stable = Some(version.to_owned());
    } else if pins.candidates.iter().all(|v| number(v) != number(version)) {
        // An earlier release script wrote a candidate here. It is one.
        pins.candidates.push(version.to_owned());
    }
    Some(pins)
}

/// The release to move to from `using`, or None to stay.
fn target<'a>(request: Request<'a>, using: &str, pins: &'a Pins) -> Option<&'a str> {
    let newer = |version: &&str| order(version, using).is_gt();
    let stable = pins.stable.as_deref();
    let candidates = || pins.candidates.iter().map(String::as_str);
    match request {
        // A final release never moves to a candidate. A candidate moves to the
        // final release that ends it, and until then to a later one of its own.
        Request::Newer => match stable {
            Some(last) if candidate(using) && order(last, number(using)).is_lt() => candidates()
                .find(|v| number(v) == number(using))
                .filter(newer),
            None if candidate(using) => candidates()
                .find(|v| number(v) == number(using))
                .filter(newer),
            _ => stable.filter(newer),
        },
        Request::Stable => stable.filter(|version| *version != using),
        Request::Candidate => candidates()
            .filter(|v| stable.is_none_or(|last| order(v, last).is_gt()))
            .max_by(|a, b| order(a, b))
            .filter(newer),
        Request::Exact(version) => Some(version).filter(|version| *version != using),
    }
}

/// Takes the computer to what was asked for. `apply` replaces the installed
/// release with a newer one through that release's own installer.
/// `update`, and with `force` and nothing newer than the installed release,
/// which is in use, setup installs it again. `setup` is told whether it does.
fn install(
    request: Request,
    force: bool,
    installed: &str,
    computer: &impl Computer,
    pins: &Pins,
    setup: impl Fn(&str, bool) -> bool,
) -> Result<Value> {
    if force
        && computer.in_use() == installed
        && target(request, installed, pins).is_none()
        && !setup(installed, true)
    {
        return Err(failure());
    }
    update(request, installed, computer, pins, |version| {
        setup(version, false)
    })
}

fn update(
    request: Request,
    installed: &str,
    computer: &impl Computer,
    pins: &Pins,
    apply: impl Fn(&str) -> bool,
) -> Result<Value> {
    let using = computer.in_use();
    let Some(next) = target(request, &using, pins) else {
        let mut reply = json!({"version": using, "installed": installed, "from": using});
        if request == Request::Candidate {
            reply["noCandidate"] = json!(true);
        }
        return Ok(reply);
    };
    // A release that does not come is told with the ones that do.
    let newest = |mut e: Value| {
        let all: Vec<_> = pins.stable.iter().chain(&pins.candidates).collect();
        e["newest"] = json!(all);
        e
    };
    let mut now = installed;
    match order(next, installed) {
        Ordering::Greater => {
            if !apply(next) {
                return Err(newest(failure()));
            }
            now = next;
            computer.forget()?;
        }
        Ordering::Equal => computer.forget()?,
        Ordering::Less => computer.choose(next).map_err(newest)?,
    }
    let mut reply = json!({"version": next, "installed": now, "from": using});
    if using != installed {
        reply["endedChoice"] = json!(using);
    }
    if let Some(other) = computer.still_here(next) {
        reply["overridden"] = other;
    }
    Ok(reply)
}

/// What a person reads.
fn lines(reply: &Value, developer: bool) -> Vec<String> {
    // The half that a newly installed release was asked for has no version.
    #[cfg(all(feature = "host", feature = "ide"))]
    if reply["version"].is_null() {
        return libraries::line(&reply["libraries"]).into_iter().collect();
    }
    let text = |value: &Value| crate::terminal::clean(value.as_str().unwrap_or_default());
    let named = |value: &Value| {
        let version = text(value);
        match candidate(&version) {
            true => format!("{version} (release candidate)"),
            false => version,
        }
    };
    let (version, installed, from) = (
        text(&reply["version"]),
        text(&reply["installed"]),
        text(&reply["from"]),
    );
    let mut lines = vec![];
    if reply["noCandidate"] == true {
        lines.push(format!(
            "No release candidate is newer than {from}. Nothing changed."
        ));
    } else if version != installed {
        let back = match candidate(&installed) {
            // `update` from a final release never goes to a candidate.
            true => format!("kscript version use {installed}"),
            false => "kscript update".to_owned(),
        };
        lines.push(format!(
            "{} is in use. {} stays installed. Back: {back}",
            named(&reply["version"]),
            named(&reply["installed"])
        ));
    } else {
        lines.push(format!("KScript {} is current", named(&reply["version"])));
    }
    if version != from {
        lines.push(format!("Changed from {from} to {version}."));
        if order(&version, &from).is_lt() {
            lines.push(format!(
                "A project locked with {from} may need kscript lock again."
            ));
        } else if developer {
            lines.push("In a project, move its libraries up: kscript lib update".to_owned());
        }
    }
    if reply["endedChoice"].is_string() {
        lines.push(format!(
            "This ends your choice of {}.",
            text(&reply["endedChoice"])
        ));
    }
    let other = &reply["overridden"];
    if other.is_object() {
        let by = match other["chosenBy"] == "variable" {
            true => format!("KSCRIPT_USE={}", text(&other["asked"])),
            false => format!(
                "{} asks for {}",
                text(&other["file"]),
                text(&other["asked"])
            ),
        };
        lines.push(format!(
            "Here {by}, so this folder still runs that version."
        ));
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    lines.extend(libraries::line(&reply["libraries"]));
    if let Some(command) = reply["extension"].as_str() {
        let command = crate::terminal::clean(command);
        lines.push(format!(
            "If your editor has the KScript extension, update it: {command}"
        ));
    }
    lines
}

fn failure() -> Value {
    diagnostic(
        "KS_UPDATE",
        text!("Update failed. Use a managed KScript installation and check the installer output."),
    )
}

/// The bootstrap that fetches install.sh, or with a release in `target`
/// replaces this installation with it. `value` reads the environment of this
/// process: a proxy and its certificates are the only things of it that go on.
fn bootstrap(
    exe: &Path,
    target: &str,
    again: bool,
    value: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Command> {
    let stopped = |why: &str| {
        let mut e = failure();
        e["message"] = json!(format!("{why}. Nothing changed."));
        e
    };
    if value(named::NO_DOWNLOADS).is_some() {
        return Err(stopped(text!(
            "KSCRIPT_NO_DOWNLOADS is set. To update anyway, unset it and run kscript update again"
        )));
    }
    let given = named::for_update(cfg!(windows), value).map_err(stopped)?;
    let profile = if cfg!(feature = "ide") { "dev" } else { "prod" };
    let cpu = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let current = env!("CARGO_PKG_VERSION");

    #[cfg(unix)]
    let command = {
        let mut sh = Command::new("/bin/sh");
        sh.args(["-ec", include_str!("update.sh"), "kscript"])
            .arg(exe)
            .args([current, env::consts::OS, cpu, profile, target])
            .env_clear()
            .envs(given);
        if again {
            sh.arg("--again");
        }
        sh
    };
    #[cfg(windows)]
    let command = {
        let system = env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .ok_or_else(failure)?;
        let mut ps = Command::new(system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
        ps.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            concat!("& {\n", include_str!("../install.ps1"), "\n} -Update"),
        ])
        .env("KSCRIPT_UPDATE_CLI", exe)
        .env("KSCRIPT_UPDATE_VERSION", current)
        .env("KSCRIPT_UPDATE_PROFILE", profile)
        .env("KSCRIPT_UPDATE_PID", std::process::id().to_string())
        .env("KSCRIPT_UPDATE_TARGET", target)
        .env("KSCRIPT_UPDATE_CPU", cpu)
        .envs(given);
        if again {
            ps.env("KSCRIPT_UPDATE_AGAIN", "1");
        } else {
            ps.env_remove("KSCRIPT_UPDATE_AGAIN");
        }
        ps
    };
    Ok(command)
}

/// An installation without kept releases, so nothing goes down.
#[cfg(not(all(feature = "host", feature = "ide")))]
struct Alone;

#[cfg(not(all(feature = "host", feature = "ide")))]
impl Computer for Alone {
    fn in_use(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    fn choose(&self, version: &str) -> Result<()> {
        let mut e = diagnostic(
            "KS_UPDATE",
            text!("This KScript keeps one version and never goes down"),
        );
        e["version"] = json!(version);
        e["help"] = json!("Uninstall it, then run that release's installer from its release page.");
        Err(e)
    }

    fn forget(&self) -> Result<()> {
        Ok(())
    }

    fn still_here(&self, _: &str) -> Option<Value> {
        None
    }
}

#[cold]
pub fn run(words: &[String], human: bool) -> Result<ExitCode> {
    // Only asks: nothing is installed, chosen or forgotten.
    let check = words.iter().any(|word| word == "--check");
    // Installs the release in use again when there is nothing newer.
    let force = words.iter().any(|word| word == "--force");
    #[cfg(all(feature = "host", feature = "ide"))]
    if words == ["--libraries"] {
        // The release that an update just installed does its own half.
        return Ok(finish(json!({"libraries": libraries_updated()}), human));
    }
    let flag = |word: &&String| *word != "--check" && *word != "--force";
    let words: Vec<String> = words.iter().filter(flag).cloned().collect();
    let request = request(&words)?;
    #[cfg(all(feature = "host", feature = "ide"))]
    let computer = crate::versions::installed_here().map_err(|e| {
        // Without a managed installation, the answer is the update's own.
        if e["code"] == "KS_VERSION_UNMANAGED" {
            failure()
        } else {
            e
        }
    })?;
    #[cfg(not(all(feature = "host", feature = "ide")))]
    let computer = Alone;
    let exe = env::current_exe().map_err(|_| failure())?;
    // A job has to tell "there is one" from "nobody knows".
    let unknown = |mut e: Value| {
        if check {
            e["code"] = json!("KS_UPDATE_CHECK");
            if e["message"] == failure()["message"] {
                e["message"] = json!("Cannot check for updates. Nothing changed.");
            }
        }
        e
    };
    // This also checks that setup installed the command.
    let environment = |name: &str| env::var_os(name);
    let fetched = bootstrap(&exe, "", false, &environment)
        .map_err(unknown)?
        .stderr(Stdio::inherit())
        .output();
    let fetched = fetched
        .ok()
        .filter(|done| done.status.success() && done.stdout.len() <= 65536)
        .ok_or_else(failure)
        .map_err(unknown)?;
    let pins = pins(&String::from_utf8_lossy(&fetched.stdout))
        .ok_or_else(|| {
            diagnostic(
                "KS_UPDATE",
                text!("The release lines on main cannot be read. Nothing changed."),
            )
        })
        .map_err(unknown)?;
    if check {
        let using = computer.in_use();
        let next = target(request, &using, &pins);
        #[cfg(all(feature = "host", feature = "ide"))]
        let offered = libraries::offered().map_err(unknown)?;
        #[cfg(not(all(feature = "host", feature = "ide")))]
        let offered: Option<String> = None;
        if human {
            let using = crate::terminal::clean(&using);
            match next {
                Some(next) => println!("{next} is available. {using} is in use."),
                None => println!("KScript {using} is current"),
            }
            if let Some(tag) = &offered {
                println!("Newer libraries are available: {tag}");
            }
        } else {
            let reply = json!({"version":using,"available":next,"libraries":offered});
            println!("{}", json!({"schemaVersion":1,"result":reply}));
        }
        // So that a job can tell without reading the text.
        return Ok(ExitCode::from(u8::from(
            next.is_some() || offered.is_some(),
        )));
    }
    let setup = |version: &str, again: bool| {
        let status = bootstrap(&exe, version, again, &environment)
            .and_then(|mut c| c.status().map_err(|_| failure()));
        status.is_ok_and(|status| status.success())
    };
    let current = env!("CARGO_PKG_VERSION");
    #[cfg_attr(not(all(feature = "host", feature = "ide")), allow(unused_mut))]
    let mut reply = install(request, force, current, &computer, &pins, setup)?;
    // The extension is its own install, so an update says to renew it.
    #[cfg(all(feature = "host", feature = "ide"))]
    if reply["version"] != current && crate::modules::commands::editor_present() {
        reply["extension"] = json!("kscript ide install");
    }
    #[cfg(all(feature = "host", feature = "ide"))]
    if reply["version"] == current {
        reply["libraries"] = libraries_updated();
    } else if reply["version"] == reply["installed"] {
        // A newer release is installed: it knows its own libraries.
        reply["libraries"] = handed_over(&exe);
    }
    Ok(finish(reply, human))
}

fn finish(reply: Value, human: bool) -> ExitCode {
    if human {
        for line in lines(&reply, cfg!(feature = "ide")) {
            println!("{line}");
        }
    } else {
        println!("{}", json!({"schemaVersion":1,"result":reply}));
    }
    ExitCode::from(u8::from(reply["libraries"]["error"].is_object()))
}

#[cfg(all(feature = "host", feature = "ide"))]
fn libraries_updated() -> Value {
    match libraries::update() {
        Ok(done) => done.unwrap_or(Value::Null),
        Err(error) => json!({"error": error}),
    }
}

/// What the newly installed `exe` says of its libraries.
#[cfg(all(feature = "host", feature = "ide"))]
fn handed_over(exe: &Path) -> Value {
    let done = Command::new(exe)
        .args(["update", "--libraries", "--json"])
        .stderr(Stdio::inherit())
        .output();
    done.ok()
        .filter(|done| done.stdout.len() <= 65536)
        .and_then(|done| serde_json::from_slice::<Value>(&done.stdout).ok())
        .map(|mut said| said["result"]["libraries"].take())
        .unwrap_or_else(|| {
            json!({"error": {"code": "KS_UPDATE",
                "message": "Run kscript update again for the libraries."}})
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn text(lines: &[&str]) -> String {
        lines.iter().map(|line| format!("    {line}\n")).collect()
    }

    fn named(stable: &str, candidates: &[&str]) -> Pins {
        Pins {
            stable: (!stable.is_empty()).then(|| stable.to_owned()),
            candidates: candidates.iter().map(|v| v.to_string()).collect(),
        }
    }

    /// Stands in for this computer, and remembers what was done to it.
    struct Fake {
        using: &'static str,
        keeps: bool,
        did: RefCell<Vec<String>>,
        elsewhere: Option<Value>,
    }

    impl Fake {
        fn new(using: &'static str) -> Self {
            Self {
                using,
                keeps: true,
                did: RefCell::default(),
                elsewhere: None,
            }
        }

        fn run(&self, request: Request, installed: &str, pins: &Pins) -> Result<Value> {
            update(request, installed, self, pins, |version| {
                self.did.borrow_mut().push(format!("apply {version}"));
                version != "9.9.9"
            })
        }

        fn did(&self) -> Vec<String> {
            self.did.borrow().clone()
        }
    }

    impl Computer for Fake {
        fn in_use(&self) -> String {
            self.using.to_owned()
        }

        fn choose(&self, version: &str) -> Result<()> {
            if !self.keeps {
                return Err(diagnostic("KS_UPDATE", "no"));
            }
            self.did.borrow_mut().push(format!("choose {version}"));
            Ok(())
        }

        fn forget(&self) -> Result<()> {
            self.did.borrow_mut().push("forget".into());
            Ok(())
        }

        fn still_here(&self, _: &str) -> Option<Value> {
            self.elsewhere.clone()
        }
    }

    #[test]
    fn force_installs_the_release_in_use_again_only_when_none_is_newer() {
        // What setup was asked to do, and whether it then did it.
        let forced = |using, force, stable: &str, works: bool| {
            let computer = Fake::new(using);
            let asked = RefCell::new(Vec::new());
            let pins = named(stable, &[]);
            let setup = |version: &str, again: bool| {
                let how = if again { " again" } else { "" };
                asked.borrow_mut().push(format!("{version}{how}"));
                works
            };
            let reply = install(Request::Newer, force, "1.0.0", &computer, &pins, setup);
            (reply.is_ok(), asked.into_inner(), computer.did())
        };
        let nothing = Vec::<String>::new();
        let again = vec!["1.0.0 again".to_owned()];
        assert_eq!(
            forced("1.0.0", true, "1.0.0", true),
            (true, again.clone(), nothing.clone())
        );
        // Without the flag nothing is installed.
        assert_eq!(forced("1.0.0", false, "1.0.0", true).1, nothing);
        // A newer release is installed once, as without the flag.
        let newer = forced("1.0.0", true, "2.0.0", true);
        assert_eq!((newer.0, newer.1), (true, vec!["2.0.0".to_owned()]));
        // Another release is in use: the installed one is not put back over it.
        assert_eq!(forced("0.9.0", true, "0.9.0", true).1, nothing);
        // A setup that fails is told, and nothing is forgotten or chosen.
        assert_eq!(
            forced("1.0.0", true, "1.0.0", false),
            (false, again, nothing)
        );
    }

    /// The release transfer is the script's, which the installer test runs.
    #[cfg(unix)]
    #[test]
    fn only_an_install_again_tells_setup_so() {
        let words = |again| {
            let command =
                bootstrap(Path::new("/x/bin/kscript"), "1.0.0", again, &|_| None).unwrap();
            let words = command
                .get_args()
                .map(|word| word.to_string_lossy().into_owned());
            words.collect::<Vec<_>>()
        };
        assert_eq!(words(true).last().unwrap(), "--again");
        assert_eq!(words(false).last().unwrap(), "1.0.0");
    }

    #[test]
    fn a_candidate_is_something_a_person_joins_and_a_final_release_ends() {
        let cases = [
            // A final release later than the candidate ends it.
            ("0.1.0-rc.1", "0.3.0", &["0.2.0-rc.1"][..], Some("0.3.0")),
            // Another number's candidate is not followed.
            ("0.1.0-rc.1", "", &["0.2.0-rc.1"], None),
            ("0.2.0-rc.1", "0.1.0", &["0.3.0-rc.1"], None),
            // Its own number is, while there is no final release of it.
            (
                "0.2.0-rc.1",
                "0.1.0",
                &["0.2.0-rc.2", "0.3.0-rc.1"],
                Some("0.2.0-rc.2"),
            ),
            ("0.2.0-rc.2", "0.1.0", &["0.2.0-rc.10"], Some("0.2.0-rc.10")),
            ("0.2.0-rc.2", "0.2.0", &[], Some("0.2.0")),
            // A final release never goes to a candidate, nor down.
            ("0.3.0", "0.3.0", &["0.4.0-rc.1"], None),
            ("0.3.0", "0.2.0", &["0.4.0-rc.1"], None),
            ("0.3.0", "0.4.0", &[], Some("0.4.0")),
        ];
        for (using, stable, candidates, expected) in cases {
            let pins = named(stable, candidates);
            let found = target(Request::Newer, using, &pins);
            assert_eq!(found, expected, "{using} {stable} {candidates:?}");
        }
        let pins = named("0.3.0", &["0.4.0-rc.1"]);
        assert_eq!(
            target(Request::Candidate, "0.3.0", &pins),
            Some("0.4.0-rc.1")
        );
        let pins = named("0.3.0", &[]);
        assert_eq!(target(Request::Candidate, "0.3.0", &pins), None);
        assert_eq!(target(Request::Stable, "0.4.0-rc.1", &pins), Some("0.3.0"));
        assert_eq!(target(Request::Stable, "0.3.0", &pins), None);
        assert_eq!(
            target(Request::Exact("0.1.0"), "0.3.0", &pins),
            Some("0.1.0")
        );
    }

    #[test]
    fn only_the_two_kinds_of_line_name_releases() {
        let good = pins(&text(&[
            "version=0.17.1",
            "candidate=0.18.0-rc.2",
            "candidate=0.19.0-rc.1",
            "pinned_tag=catalog/1.1",
        ]))
        .unwrap();
        assert_eq!(good.stable.as_deref(), Some("0.17.1"));
        assert_eq!(good.candidates, ["0.18.0-rc.2", "0.19.0-rc.1"]);
        // As the script that came before wrote it for a candidate.
        let old = pins(&text(&["version=0.18.0-rc.1"])).unwrap();
        assert_eq!((old.stable, old.candidates.len()), (None, 1));
        // PowerShell ends lines as Windows does.
        assert!(pins("    version=0.17.1\r\n").is_some());
        for lines in [
            &[][..],
            &["candidate=0.18.0-rc.1"],
            &["version=0.17.1", "version=0.17.1"],
            &["version=latest"],
            &["version=0.17.1 # no"],
            &["version=0.17.1", "candidate="],
            &["version=0.17.1", "candidate=0.18.0"],
            &["version=0.17.1", "candidate=0.18.0-rc.1/../x"],
            &[
                "version=0.17.1",
                "candidate=0.18.0-rc.1",
                "candidate=0.18.0-rc.2",
            ],
        ] {
            assert!(pins(&text(lines)).is_none(), "{lines:?}");
        }
    }

    #[test]
    fn the_command_takes_one_release_or_one_flag() {
        let words = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let asked = words(&["v0.17.1"]);
        assert_eq!(request(&asked).unwrap(), Request::Exact("0.17.1"));
        for bad in [
            &["latest"][..],
            &["0.17"],
            &["--root"],
            &["main.kscript"],
            &["--stable", "--rc"],
            &["0.17.1", "--stable"],
        ] {
            let error = request(&words(bad)).unwrap_err();
            assert_eq!(error["code"], "KS_USAGE", "{bad:?}");
        }
    }

    #[test]
    fn going_down_keeps_the_installed_release() {
        let pins = named("0.17.1", &["0.18.0-rc.2"]);
        for request in [Request::Exact("0.17.1"), Request::Stable] {
            let computer = Fake::new("0.18.0-rc.2");
            let reply = computer.run(request, "0.18.0-rc.2", &pins).unwrap();
            assert_eq!(computer.did(), ["choose 0.17.1"]);
            assert_eq!(reply["version"], "0.17.1");
            assert_eq!(reply["installed"], "0.18.0-rc.2");
            assert_eq!(reply["from"], "0.18.0-rc.2");
            // The way back from a candidate is by its name.
            let said = lines(&reply, true).join("\n");
            assert!(said.contains("kscript version use 0.18.0-rc.2"), "{said}");
        }
    }

    #[test]
    fn update_works_from_the_release_in_use_and_ends_that_choice() {
        let pins = named("0.18.0", &[]);
        // Up past the installed one: its installer, then no choice.
        let computer = Fake::new("0.16.0");
        let reply = computer.run(Request::Newer, "0.17.1", &pins).unwrap();
        assert_eq!(computer.did(), ["apply 0.18.0", "forget"]);
        assert_eq!(reply["installed"], "0.18.0");
        assert_eq!(reply["endedChoice"], "0.16.0");
        // Up to the installed one: nothing is downloaded.
        let computer = Fake::new("0.16.0");
        let reply = computer.run(Request::Newer, "0.18.0", &pins).unwrap();
        assert_eq!(computer.did(), ["forget"]);
        assert_eq!(reply["endedChoice"], "0.16.0");
        // Up, and still below the installed one.
        let computer = Fake::new("0.16.0");
        let reply = computer.run(Request::Newer, "0.19.0-rc.1", &pins).unwrap();
        assert_eq!(computer.did(), ["choose 0.18.0"]);
        assert_eq!(reply["installed"], "0.19.0-rc.1");
        // Nothing newer keeps the choice.
        let computer = Fake::new("0.18.0");
        let reply = computer.run(Request::Newer, "0.19.0-rc.1", &pins).unwrap();
        assert!(computer.did().is_empty());
        assert_eq!(reply["version"], "0.18.0");
        assert!(reply["endedChoice"].is_null());
    }

    #[test]
    fn a_pin_where_the_person_stands_is_named_and_stays() {
        let mut computer = Fake::new("0.17.1");
        computer.elsewhere = Some(json!({"chosenBy":"project","asked":"0.17","file":"/p"}));
        let reply = computer
            .run(Request::Newer, "0.17.1", &named("0.18.0", &[]))
            .unwrap();
        assert_eq!(reply["overridden"]["asked"], "0.17");
        assert!(lines(&reply, false).join("\n").contains("/p asks for 0.17"));
    }

    /// Parity row 15-177.
    #[test]
    fn an_update_names_the_command_that_renews_the_editor_extension() {
        let reply = json!({"version":"9.0.0","installed":"9.0.0","from":"8.0.0","extension":"kscript ide install"});
        let said = lines(&reply, true).join("\n");
        assert!(said.contains("update it: kscript ide install"));
        let reply = json!({"version":"9.0.0","installed":"9.0.0","from":"8.0.0"});
        assert!(!lines(&reply, true).join("\n").contains("extension"));
    }

    #[test]
    fn a_failed_step_keeps_the_choice_and_names_the_newest() {
        let pins = named("0.18.0", &["0.19.0-rc.1"]);
        let computer = Fake::new("0.16.0");
        let error = computer
            .run(Request::Exact("9.9.9"), "0.17.1", &pins)
            .unwrap_err();
        assert_eq!(error["code"], "KS_UPDATE");
        assert_eq!(error["newest"], json!(["0.18.0", "0.19.0-rc.1"]));
        assert_eq!(computer.did(), ["apply 9.9.9"]);
        let mut computer = Fake::new("0.17.1");
        computer.keeps = false;
        let error = computer
            .run(Request::Exact("0.16.0"), "0.17.1", &pins)
            .unwrap_err();
        assert_eq!(error["newest"], json!(["0.18.0", "0.19.0-rc.1"]));
        assert!(computer.did().is_empty());
    }

    #[test]
    fn a_candidate_that_is_not_there_changes_nothing() {
        let computer = Fake::new("0.3.0");
        let reply = computer
            .run(Request::Candidate, "0.3.0", &named("0.3.0", &[]))
            .unwrap();
        assert!(computer.did().is_empty());
        assert_eq!(reply["noCandidate"], true);
    }
}
