//! A deployment plan with several steps, run against disposable executables.
#![cfg(all(feature = "host", feature = "ide"))]
use crate::support;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::OnceLock,
};

/// Writes what it was given to `log`, one JSON line for each start, and does
/// what its first argument says.
const FAKE: &str = r#"
fn main() {
    use std::{env, fs, io::{Read, Write}, path::Path};
    let me = env::current_exe().unwrap();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let mut names: Vec<String> = env::vars().map(|(key, _)| key).collect();
    names.retain(|key| !key.starts_with("__CF") && key != "SystemRoot");
    let line = format!("{:?}|{:?}|{:?}|{:?}\n", me.file_stem().unwrap(), args, input, names);
    let log = me.parent().unwrap().join("log");
    fs::OpenOptions::new().create(true).append(true).open(log).unwrap().write_all(line.as_bytes()).unwrap();
    match args[0].as_str() {
        "digest" => println!("sha256:{}", "ab".repeat(32)),
        "words" => println!("latest"),
        "fail" => { println!("{input}"); std::process::exit(7) }
        "keep" => fs::write(Path::new(&args[1]).join("state"), "kept").unwrap(),
        "read" => assert_eq!(fs::read_to_string(Path::new(&args[1]).join("state")).unwrap(), "kept"),
        "make" => fs::write(&args[1], "made").unwrap(),
        "sleep" => std::thread::sleep(std::time::Duration::from_secs(20)),
        // As if nobody had used the folder for this many minutes.
        "age" => {
            let mut open = fs::OpenOptions::new();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                // A folder, and only its times.
                open.access_mode(0x100).custom_flags(0x0200_0000);
            }
            #[cfg(unix)]
            open.read(true);
            let ago = std::time::Duration::from_secs(args[2].parse::<u64>().unwrap() * 60);
            open.open(&args[1]).unwrap().set_modified(std::time::SystemTime::now() - ago).unwrap();
        }
        "used" => {
            let changed = fs::metadata(&args[1]).unwrap().modified().unwrap();
            assert!(changed.elapsed().map_or(true, |age| age.as_secs() < 600));
        }
        _ => {}
    }
}
"#;

fn fake() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let folder = std::env::temp_dir().join(format!("ks-steps-fake-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let exe = folder.join(format!("fake{}", std::env::consts::EXE_SUFFIX));
        fs::write(folder.join("fake.rs"), FAKE).unwrap();
        let built = Command::new("rustc")
            .arg(folder.join("fake.rs"))
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        exe
    })
}

struct Project(PathBuf);

impl Project {
    /// A project whose deployment library returns `plan`, a KScript expression.
    fn new(name: &str, plan: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ks-steps-{name}-{}", std::process::id()));
        fs::create_dir_all(root.join("planner/src")).unwrap();
        let p = Self(root.canonicalize().unwrap());
        fs::write(
            p.0.join("planner/kscript.json"),
            json!({"schemaVersion":1,"name":"acme/planner","kind":"library","version":"0.1.0",
                "exports":{".":"src/index.kscript"},
                "commands":{"deploy":{"file":"environments.kscript","export":"environment",
                    "option":"--env","handler":"deploy"}},
                "dependencies":{}})
            .to_string(),
        )
        .unwrap();
        fs::write(
            p.0.join("planner/src/index.kscript"),
            format!(
                "export interface Site {{ name: string }}\n\
                 export fn block(name: string): Site => {{name: name}}\n\
                 export fn deploy(name: string, target: Site): map => {plan}\n"
            ),
        )
        .unwrap();
        fs::write(
            p.0.join("environments.kscript"),
            "import \"acme/planner\" as environment\nenvironment { name: \"live\" }\n",
        )
        .unwrap();
        fs::create_dir(p.0.join("bin")).unwrap();
        for program in ["builder", "remote"] {
            support::copy_program(fake(), p.exe(program));
        }
        p.reply(p.run(&["lib", "add", "./planner"], &[]));
        p
    }

    fn exe(&self, program: &str) -> PathBuf {
        self.0
            .join("bin")
            .join(format!("{program}{}", std::env::consts::EXE_SUFFIX))
    }

    fn run(&self, args: &[&str], vars: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("KSCRIPT_ENV", "ci")
            .env("NEVER_PASS", "not-for-a-child")
            .envs(vars.iter().copied())
            .args(args)
            .output()
            .unwrap()
    }

    fn reply(&self, out: Output) -> Value {
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"].take()
    }

    /// Locks the plan and runs it with these programs and names. The answer is
    /// the diagnostic code, or "" when every step ended well.
    fn deploy(&self, programs: &[&str], pass: &[&str], vars: &[(&str, &str)]) -> String {
        self.reply(self.run(&["deploy", "--lock"], &[]));
        let paths: Vec<PathBuf> = programs.iter().map(|program| self.exe(program)).collect();
        let mut args = vec!["deploy", "--env", "live"];
        for path in &paths {
            args.extend(["--exec", path.to_str().unwrap()]);
        }
        for name in pass {
            args.extend(["--pass-env", name]);
        }
        let out = self.run(&args, vars);
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        for (_, value) in vars {
            assert!(value.is_empty() || !text.contains(value), "{text}");
        }
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        reply["diagnostics"][0]["code"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    }

    fn log(&self) -> Vec<String> {
        fs::read_to_string(self.0.join("bin/log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SHIP: &str = r#"{steps: [
    {program: "builder", args: ["login"], input: '${env:APP_TOKEN}', required: [], values: ["APP_TOKEN"]},
    {program: "builder", args: ["keep", '${temp:STATE}'], input: "FROM x", required: []},
    {program: "builder", args: ["digest", 'app:${part:APP_RELEASE}'], input: "", required: [],
     values: ["APP_RELEASE"], digest: "IMAGE", timeout: 60},
    {program: "builder", args: ["read", '${temp:STATE}'], input: "", required: []},
    {program: "remote", args: ["swap"], input: '{"image":"app@${digest:IMAGE}"}', required: ["APP_CHILD"]}
]}"#;
const NAMES: [&str; 3] = ["APP_TOKEN", "APP_RELEASE", "APP_CHILD"];
const VALUES: [(&str, &str); 3] = [
    ("APP_TOKEN", "to\"ken-value"),
    ("APP_RELEASE", "3f9ab2c41d00"),
    ("APP_CHILD", "child-value"),
];

#[test]
fn every_step_runs_in_order_and_hands_on_only_a_digest() {
    let p = Project::new("order", SHIP);
    let plan = p.reply(p.run(&["deploy", "--env", "live", "--plan"], &[]));
    assert_eq!(plan["exec"], json!(["builder", "remote"]));
    assert_eq!(
        plan["passEnv"],
        json!(["APP_CHILD", "APP_RELEASE", "APP_TOKEN"])
    );
    assert_eq!(plan["steps"].as_array().unwrap().len(), 5);
    assert_eq!(p.deploy(&["builder", "remote"], &NAMES, &VALUES), "");
    let log = p.log();
    assert_eq!(log.len(), 5);
    // The token alone is sent as it is, with nothing escaped and only on stdin.
    assert!(log[0].starts_with(r#""builder"|["login"]|"to\"ken-value"|[]"#));
    assert!(log[2].contains("app:3f9ab2c41d00"));
    let digest = "ab".repeat(32);
    assert!(log[4].starts_with(r#""remote"|["swap"]|"#));
    assert!(log[4].contains(&format!("app@sha256:{digest}")));
    // Each step has only its own variables.
    assert!(log[4].ends_with(r#"["APP_CHILD"]"#));
    assert!(log[..4].iter().all(|line| line.ends_with("[]")));
}

#[test]
fn a_missing_grant_or_value_for_any_step_starts_none() {
    let p = Project::new("denied", SHIP);
    let both = ["builder", "remote"];
    for (programs, names, code) in [
        (&["builder"][..], &NAMES[..], "KS_GRANT"),
        (&["remote"], &NAMES, "KS_GRANT"),
        (&both, &NAMES[..2], "KS_GRANT"),
        (&both, &NAMES[1..], "KS_GRANT"),
        (&both, &[], "KS_GRANT"),
        (
            &both,
            &["APP_TOKEN", "APP_RELEASE", "APP_CHILD", "NEVER_PASS"],
            "KS_GRANT",
        ),
        (&both, &NAMES, "KS_ENV_MISSING"),
    ] {
        let mut values = VALUES;
        if code == "KS_ENV_MISSING" {
            // The last step's variable: the first ones must not have run.
            values[2].1 = "";
        }
        assert_eq!(p.deploy(programs, names, &values), code, "{names:?}");
    }
    let mut hostile = VALUES;
    hostile[1].1 = "../../other";
    assert_eq!(p.deploy(&both, &NAMES, &hostile), "KS_GRANT");
    support::copy_program(fake(), p.exe("extra"));
    assert_eq!(
        p.deploy(&["builder", "remote", "extra"], &NAMES, &VALUES),
        "KS_GRANT"
    );
    // Two files called the same leave open which one a step starts.
    fs::create_dir(p.0.join("other")).unwrap();
    let twin = p.0.join("other").join(p.exe("remote").file_name().unwrap());
    fs::copy(fake(), &twin).unwrap();
    let mut args = vec!["deploy".to_owned(), "--env".into(), "live".into()];
    for path in [&p.exe("builder"), &p.exe("remote"), &twin] {
        args.extend(["--exec".into(), path.to_str().unwrap().to_owned()]);
    }
    for name in NAMES {
        args.extend(["--pass-env".into(), name.into()]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = p.run(&args, &VALUES);
    assert!(String::from_utf8_lossy(&out.stdout).contains("KS_GRANT"));
    // Production has no deployment at all.
    let mut production = Command::new(env!("CARGO_BIN_EXE_kscript"));
    let out = production
        .current_dir(&p.0)
        .env("KSCRIPT_HOME", p.0.join("home"))
        .env("KSCRIPT_ENV", "prod")
        .args(&args)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("KS_TOOL_ENVIRONMENT"));
    assert!(p.log().is_empty(), "{:?}", p.log());
}

#[test]
fn a_failed_step_ends_the_plan() {
    let after = r#"{program: "remote", args: ["swap"], input: "", required: []}"#;
    for (name, step, code) in [
        ("exit", r#"args: ["fail"]"#, "KS_COMMAND_EXIT"),
        (
            "digest",
            r#"args: ["words"], digest: "IMAGE""#,
            "KS_COMMAND_EXIT",
        ),
        ("time", r#"args: ["sleep"], timeout: 1"#, "KS_TIMEOUT"),
        (
            "file",
            // Absolute on this system.
            if cfg!(windows) {
                r#"args: ["x"], files: ["C:/no/such/file"]"#
            } else {
                r#"args: ["x"], files: ["/no/such/file"]"#
            },
            "KS_IO",
        ),
    ] {
        let p = Project::new(
            name,
            &format!(
                r#"{{steps: [{{program: "builder", {step}, input: "", required: []}}, {after}]}}"#
            ),
        );
        assert_eq!(p.deploy(&["builder", "remote"], &[], &[]), code, "{name}");
        assert!(
            p.log().iter().all(|line| !line.starts_with("\"remote\"")),
            "{name}"
        );
    }
}

// `${folder:}` takes `/` paths only.
#[cfg(unix)]
#[test]
fn a_later_step_can_require_a_file_that_an_earlier_one_made() {
    let p = Project::new(
        "made",
        r#"{steps: [
            {program: "builder", args: ["make", '${folder:APP_ROOT}/made'], input: "", required: [], values: ["APP_ROOT"]},
            {program: "remote", args: ["swap"], input: "", files: ['${folder:APP_ROOT}/made'], required: [], values: ["APP_ROOT"]}
        ]}"#,
    );
    let root = p.0.to_str().unwrap().to_owned();
    assert_eq!(
        p.deploy(
            &["builder", "remote"],
            &["APP_ROOT"],
            &[("APP_ROOT", &root)]
        ),
        ""
    );
    assert_eq!(p.log().len(), 2);
}

#[test]
fn a_plan_outside_the_closed_shape_starts_nothing() {
    let step = r#"{program: "builder", args: ["x"], input: "", required: []}"#;
    let with = |extra: &str| step.replace("required: []", &format!("required: [], {extra}"));
    let many = vec![step; 17].join(", ");
    for (name, plan, code) in [
        ("empty", "{steps: []}".to_owned(), "KS_GRANT"),
        ("many", format!("{{steps: [{many}]}}"), "KS_GRANT"),
        (
            "mixed",
            format!(r#"{{program: "builder", steps: [{step}]}}"#),
            "KS_GRANT",
        ),
        (
            "unknown",
            format!("{{steps: [{}]}}", with(r#"cwd: "/""#)),
            "KS_GRANT",
        ),
        (
            "undeclared",
            format!(
                "{{steps: [{}]}}",
                with("values: []").replace("[\"x\"]", "['${env:APP_TOKEN}']")
            ),
            "KS_GRANT",
        ),
        (
            "early",
            format!(
                "{{steps: [{}, {}]}}",
                step.replace("[\"x\"]", "['${digest:IMAGE}']"),
                with(r#"digest: "IMAGE""#)
            ),
            "KS_GRANT",
        ),
        (
            "long",
            format!("{{steps: [{}]}}", with("timeout: 901")),
            "KS_VALUE_LIMIT",
        ),
        (
            "wide",
            // The second step is too long, so the first must not run.
            format!(
                r#"{{steps: [{step}, {{program: "builder", args: ["x"->repeat(16385)], input: "", required: []}}]}}"#
            ),
            "KS_VALUE_LIMIT",
        ),
    ] {
        let p = Project::new(name, &plan);
        assert_eq!(p.deploy(&["builder"], &[], &[]), code, "{name}");
        assert!(p.log().is_empty(), "{name}");
    }
}

#[test]
fn a_fault_in_a_later_step_starts_none() {
    for (index, step) in [
        r#"args: ["run"], files: ["relative/file"]"#,
        r#"args: ["run"], files: ['${temp:STATE}/file']"#,
        r#"args: ["a\u{0}b"], files: []"#,
        r#"args: ["run"], files: ["/a\u{0}b"]"#,
    ]
    .iter()
    .enumerate()
    {
        let plan = format!(
            r#"{{steps: [{{program: "builder", args: ["run"], input: "", required: []}},
                {{program: "builder", {step}, input: "", required: []}}]}}"#
        );
        let p = Project::new(&format!("fault{index}"), &plan);
        assert_eq!(p.deploy(&["builder"], &[], &[]), "KS_GRANT", "{step}");
        assert!(p.log().is_empty(), "{step}");
    }
}

fn age(folder: &Path, minutes: u32) {
    let done = Command::new(fake())
        .arg("age")
        .arg(folder)
        .arg(minutes.to_string())
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

// A killed run cannot remove its folder of private files, so the next one does.
#[test]
fn the_private_folder_of_a_killed_run_is_removed_and_one_in_use_is_not() {
    let p = Project::new(
        "sweep",
        r#"{program: "builder", args: ["keep", '${temp:STATE}'], input: "", required: []}"#,
    );
    let temp = p.0.join("temp");
    let outside = p.0.join("outside");
    fs::create_dir(&outside).unwrap();
    for (name, minutes) in [
        ("kscript-4001-18a0f", 60),
        ("kscript-4002-18a0f", 21),
        // A step can take fifteen minutes.
        ("kscript-4003-18a0f", 16),
        ("kscript-4004-18a0f", 0),
        // Names that no run gives.
        ("kscript-notes-18a0f", 60),
        ("kscript-4005-notes", 60),
        ("other-4006-18a0f", 60),
        ("kscript-4007", 60),
    ] {
        let folder = temp.join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("app_key"), "left").unwrap();
        age(&folder, minutes);
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, temp.join("kscript-4008-18a0f")).unwrap();
    fs::write(outside.join("app_key"), "left").unwrap();
    age(&outside, 60);
    let place = temp.to_str().unwrap();
    let vars = [("TMPDIR", place), ("TMP", place), ("TEMP", place)];
    assert_eq!(p.deploy(&["builder"], &[], &vars), "");
    assert_eq!(p.log().len(), 1);
    let mut left: Vec<String> = fs::read_dir(&temp)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.starts_with("kscript-4008"))
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "kscript-4003-18a0f",
            "kscript-4004-18a0f",
            "kscript-4005-notes",
            "kscript-4007",
            "kscript-notes-18a0f",
            "other-4006-18a0f"
        ]
    );
    assert!(outside.join("app_key").exists());
}

// Another run removes a folder that nothing used for twenty minutes, and the
// steps of one plan can take longer than that together.
#[test]
fn every_step_marks_the_private_folder_as_in_use() {
    let p = Project::new(
        "touch",
        r#"{steps: [
            {program: "builder", args: ["age", '${temp:STATE}/..', "60"], input: "", required: []},
            {program: "builder", args: ["used", '${temp:STATE}/..'], input: "", required: []}
        ]}"#,
    );
    // A temporary folder of its own. Every deploy removes private folders that
    // look unused for twenty minutes, and this one is made to look so: in the
    // shared folder a test beside this one takes it away between the steps.
    // Named from the system's folder, not from the project's own path: on
    // Windows that one starts with `\\?\`, where `/..` names nothing.
    let temp = std::env::temp_dir()
        .join(p.0.file_name().unwrap())
        .join("temp");
    fs::create_dir(&temp).unwrap();
    let place = temp.to_str().unwrap();
    let vars = [("TMPDIR", place), ("TMP", place), ("TEMP", place)];
    assert_eq!(p.deploy(&["builder"], &[], &vars), "");
    assert_eq!(p.log().len(), 2);
}

// A plan is made and reviewed without any effect, also when the project gives
// the library a right of the host for its other functions.
#[test]
fn a_plan_that_asks_the_host_is_refused_before_its_lock() {
    let plan = r#"{program: "builder", args: [part("x")], input: "", required: []}
fn part(name: string): string => now() > 0 ? name : ""
export fn now(): int => hostClock()"#;
    let p = Project::new("host", plan);
    let code = |args: &[&str]| {
        let out = p.run(args, &[]);
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(!out.status.success(), "{args:?}: {reply}");
        reply["diagnostics"][0]["code"].as_str().unwrap().to_owned()
    };
    let file = p.0.join("kscript.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    manifest["dependencies"]["acme/planner"]["host"] = json!(["clock"]);
    fs::write(&file, manifest.to_string()).unwrap();
    p.reply(p.run(&["lib", "get"], &[]));
    // The right is real: an ordinary program can use it.
    fs::write(
        p.0.join("main.kscript"),
        "import \"acme/planner\" as planner\necho planner.now() > 0\n",
    )
    .unwrap();
    p.reply(p.run(&["lock", "main.kscript"], &[]));
    let output = p.reply(p.run(&["run", "main.kscript"], &[]));
    assert_eq!(output["output"], "true");
    let files = || {
        let mut names: Vec<_> = fs::read_dir(&p.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = files();
    for args in [
        &["deploy", "--lock"][..],
        &["deploy", "--env", "live", "--plan"],
    ] {
        assert_eq!(code(args), "KS_GRANT", "{args:?}");
    }
    assert_eq!(files(), before);
}

// `steps(deploy:)`: each program has its own grant, and runs before the plan.
// One that fails stops the deployment.
#[test]
fn programs_before_a_deployment_run_first_and_can_stop_it() {
    let plan = |first: &str| {
        format!(
            "{{deploying: [[\"check\", \"{first}\"], \"check again\"], then: {{program: \"remote\", args: [\"ship\"], input: \"\", required: []}}}}"
        )
    };
    let p = Project::new("deploying", &plan("one"));
    support::copy_program(fake(), p.exe("check"));
    p.reply(p.run(&["deploy", "--lock"], &[]));
    let log = p.0.join("bin/log");
    let ran = || fs::read_to_string(&log).unwrap_or_default();
    let preview = p.reply(p.run(&["deploy", "--env", "live", "--plan"], &[]));
    assert_eq!(preview["program"], "remote");
    assert_eq!(
        preview["deploying"],
        json!([["check", "one"], "check again"])
    );
    let remote = p.exe("remote").to_string_lossy().into_owned();
    let check = p.exe("check").to_string_lossy().into_owned();
    let deploy = |extra: &[&str]| {
        let mut args = vec!["deploy", "--env", "live", "--exec", remote.as_str()];
        args.extend(extra);
        let out = p.run(&args, &[]);
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        reply["diagnostics"][0]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    // Without the grant, or with one that nothing asks for, nothing starts.
    assert_eq!(deploy(&[]), "KS_GRANT");
    let builder = p.exe("builder").to_string_lossy().into_owned();
    assert_eq!(
        deploy(&["--step-exec", &check, "--step-exec", &builder]),
        "KS_GRANT"
    );
    assert_eq!(ran(), "");
    assert_eq!(deploy(&["--step-exec", &check]), "");
    let started: Vec<String> = ran()
        .lines()
        .map(|line| line.split('|').take(2).collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        started,
        [
            "\"check\" [\"one\"]",
            "\"check\" [\"again\"]",
            "\"remote\" [\"ship\"]"
        ]
    );
    // A program that fails ends it before the plan.
    let failing = Project::new("deploying-fails", &plan("fail"));
    support::copy_program(fake(), failing.exe("check"));
    failing.reply(failing.run(&["deploy", "--lock"], &[]));
    let remote = failing.exe("remote").to_string_lossy().into_owned();
    let check = failing.exe("check").to_string_lossy().into_owned();
    let args = [
        "deploy",
        "--env",
        "live",
        "--exec",
        &remote,
        "--step-exec",
        &check,
    ];
    let out = failing.run(&args, &[]);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("KS_COMMAND_EXIT"),
        "{out:?}"
    );
    let ran = fs::read_to_string(failing.0.join("bin/log")).unwrap();
    assert!(!ran.contains("remote"), "{ran}");
}

// A program that no grant could name is refused when the plan is locked.
#[test]
fn a_program_that_cannot_be_granted_is_refused_at_the_lock() {
    let plan = |programs: &str| {
        format!(
            "{{deploying: [{programs}], then: {{program: \"remote\", args: [\"ship\"], input: \"\", required: []}}}}"
        )
    };
    let many = ["\"check\""; 17].join(", ");
    for (name, programs) in [("folder", "\"./check\""), ("many", many.as_str())] {
        let p = Project::new(&format!("locked-{name}"), &plan(programs));
        let out = p.run(&["deploy", "--lock"], &[]);
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            !out.status.success() && said.contains("steps(deploy:)"),
            "{said}"
        );
    }
}

// A block that fails or never ends does not stop the lock. Each such target is
// named, and they share one time limit.
#[test]
fn a_target_the_lock_cannot_check_is_named() {
    let p = Project::new(
        "unchecked",
        "spin()\nfn spin(): map {\n  while true {}\n  return {}\n}",
    );
    let names = ["one", "two", "three", "four"];
    let blocks: String = names
        .iter()
        .map(|name| format!("environment {{ name: \"{name}\" }}\n"))
        .collect();
    fs::write(
        p.0.join("environments.kscript"),
        format!("import \"acme/planner\" as environment\n{blocks}"),
    )
    .unwrap();
    let started = std::time::Instant::now();
    let out = p.run(&["deploy", "--lock"], &[]);
    // One limit of 5 seconds, not one for each of the four.
    assert!(started.elapsed().as_secs() < 15, "{:?}", started.elapsed());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{out:?}");
    for name in names {
        let line = format!("Could not check the deploy programs of {name} (KS_");
        assert!(said.contains(&line), "{said}");
    }
}

// The note of a target prints a diagnostic code and nothing else.
#[test]
fn a_code_of_other_words_is_not_printed() {
    let p = Project::new(
        "worded-code",
        "fail()\nfn fail(): map {\n  throw {type: \"Type\", code: \"KS_X\\nzq9marker\", message: \"m\"}\n  return {}\n}",
    );
    let out = p.run(&["deploy", "--lock"], &[]);
    assert!(out.status.success(), "{out:?}");
    let said = String::from_utf8_lossy(&out.stderr);
    let line = "Could not check the deploy programs of live (KS_THROW)";
    assert!(said.contains(line), "{said}");
    assert!(!said.contains("zq9marker"), "{said}");
}

// A deployment that another provider builds names no program to ask. It says so
// only where an address may be needed and nothing names one.
#[test]
fn an_address_that_was_not_checked_is_said_to_be() {
    let p = Project::new(
        "unaddressed",
        "{program: \"remote\", args: [], input: \"\", required: []}",
    );
    let plan = || p.reply(p.run(&["deploy", "--env", "live", "--plan"], &[]));
    p.reply(p.run(&["deploy", "--lock"], &[]));
    assert!(plan()["notes"].is_null());
    // A stand-in for the accounts of a site.
    fs::create_dir_all(p.0.join("auth/src")).unwrap();
    fs::write(
        p.0.join("auth/kscript.json"),
        json!({"schemaVersion":1,"name":"kscript/auth","kind":"library","version":"0.1.0",
            "exports":{".":"src/index.kscript"},"dependencies":{}})
        .to_string(),
    )
    .unwrap();
    fs::write(
        p.0.join("auth/src/index.kscript"),
        "export fn name(): string => \"a\"\n",
    )
    .unwrap();
    let manifest = p.0.join("kscript.json");
    let mut data: Value = serde_json::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
    data["dependencies"]["kscript/auth"] = json!({"path":"auth"});
    let relock = |data: &Value| {
        fs::write(&manifest, data.to_string()).unwrap();
        p.reply(p.run(&["lib", "get"], &[]));
        p.run(&["deploy", "--lock"], &[])
    };
    let locked = relock(&data);
    let said = String::from_utf8_lossy(&locked.stderr).into_owned();
    assert!(locked.status.success(), "{locked:?}");
    assert!(said.contains("was not checked for live"), "{said}");
    let told = plan();
    let note = told["notes"][0].as_str().unwrap();
    assert!(note.contains("was not checked for live"), "{told}");
    // Either place of the address ends the note.
    let without = data.clone();
    for place in ["/environments/live", "/http"] {
        data = without.clone();
        let (table, name) = place.rsplit_once('/').unwrap();
        let found = match table.is_empty() {
            true => &mut data[name],
            false => &mut data["environments"][name],
        };
        found["origin"] = json!("https://shop.example");
        let locked = relock(&data);
        let said = String::from_utf8_lossy(&locked.stderr).into_owned();
        assert!(!said.contains("was not checked"), "{place}: {said}");
        assert!(plan()["notes"].is_null(), "{place}");
    }
}
