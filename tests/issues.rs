use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct App(PathBuf);

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl App {
    // Change only the caller for each scenario. Keep the reviewed policy lock.
    fn new(main: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-issues-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let app = Self(dir);
        fs::create_dir_all(app.0.join("packages/issues/src")).unwrap();
        for file in [
            "kscript.json",
            "kscript.lock",
            "packages/issues/kscript.json",
            "packages/issues/src/index.kscript",
            "packages/issues/src/policy.kscript",
        ] {
            fs::copy(Path::new("examples/issues").join(file), app.0.join(file)).unwrap();
        }
        fs::write(app.0.join("main.kscript"), main).unwrap();
        app
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let result = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .arg(action)
            .arg("main.kscript")
            .args(args)
            .arg("--locked")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(status), "{result:?}");
        serde_json::from_slice(&result.stdout).unwrap()
    }

    fn native(&self) -> std::process::Output {
        let binary = format!("issues{}", std::env::consts::EXE_SUFFIX);
        self.invoke("build", &["--out", &binary], 0);
        Command::new(self.0.join(binary)).output().unwrap()
    }

    fn parity(&self, expected: &str) {
        self.invoke("check", &[], 0);
        let vm = self.invoke("run", &[], 0);
        assert_eq!(vm["result"]["output"], expected);
        let native = self.native();
        assert!(native.status.success(), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
        assert!(native.stderr.is_empty());
    }
}

#[test]
fn locked_example_allows_the_owner_denies_another_team_and_skips_retries() {
    App::new(include_str!("../examples/issues/main.kscript")).parity(
        "Team 7 allowed #42 Fix export by @joan\n\
         Team 9 denied\n\
         Pending notification team/7/issues/42/created\n\
         Retry skipped",
    );
}

#[test]
fn overlapping_issue_numbers_do_not_leak_views_or_suppress_another_teams_notification() {
    let app = App::new(
        r#"import "acme/issues" as issues
let privateTicket = issues.create(3, 1, @Ava, "Private title")
let local = issues.create(4, 1, @Max, "  Local title  ")
let previous = issues.pendingNotification(privateTicket, workerTeam: 3, delivered: [])
echo previous
echo issues.read(privateTicket, viewerTeam: 4) ?? "denied"
echo issues.pendingNotification(privateTicket, workerTeam: 4, delivered: []) ?? "denied"
echo issues.read(local, viewerTeam: 4)
echo issues.pendingNotification(local, workerTeam: 4, delivered: [previous])
"#,
    );
    app.parity(
        "team/3/issues/1/created\ndenied\ndenied\n#1 Local title by @max\nteam/4/issues/1/created",
    );
}

#[test]
fn invalid_ids_and_titles_fail_at_the_call_site() {
    let long_title = format!("\"{}\"", "é".repeat(121));
    for (args, literal) in [
        (r#"0, 1, @Ava, "Test""#, "0"),
        (r#"1, 0, @Ava, "Test""#, "0"),
        (r#"1, 1, @Ava, """#, "\"\""),
        (&format!("1, 1, @Ava, {long_title}"), long_title.as_str()),
    ] {
        let source = format!("import \"acme/issues\" as issues\nissues.create({args})");
        let error = &App::new(&source).invoke("check", &[], 1)["diagnostics"][0];
        assert_eq!(error["code"], "KS_REFINEMENT", "{error}");
        let start = error["start"].as_u64().unwrap() as usize;
        let end = error["end"].as_u64().unwrap() as usize;
        assert_eq!(&source[start..end], literal);
    }
}

#[test]
fn whitespace_only_titles_fail_after_trimming() {
    let app = App::new(
        r#"import "acme/issues" as issues
let title = "   "
echo issues.create(2, 3, @Ava, title)
"#,
    );
    app.invoke("check", &[], 0);
    let vm = app.invoke("run", &[], 3);
    assert_eq!(vm["diagnostics"][0]["code"], "KS_REFINEMENT");
    let native = app.native();
    assert_eq!(native.status.code(), Some(3), "{native:?}");
    assert!(native.stderr.starts_with(b"KS_REFINEMENT "));
    assert!(native.stdout.is_empty());
}

#[test]
fn unreviewed_policy_edits_block_execution_and_build() {
    let app = App::new(include_str!("../examples/issues/main.kscript"));
    let policy = app.0.join("packages/issues/src/index.kscript");
    let changed = fs::read_to_string(&policy)
        .unwrap()
        .replace("team == owner", "true");
    fs::write(policy, changed).unwrap();
    for (action, args) in [("run", &[][..]), ("build", &["--out", "app"][..])] {
        let error = app.invoke(action, args, if action == "check" { 1 } else { 3 });
        assert_eq!(error["diagnostics"][0]["code"], "KS_LOCK_DRIFT", "{error}");
    }
    assert!(!app.0.join("app").exists());
}
