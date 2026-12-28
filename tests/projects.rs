#![cfg(feature = "host")]

use crate::support;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const CLI: &str = env!("CARGO_BIN_EXE_kscript");

#[cfg(feature = "ide")]
fn entry_of(_root: &Path) -> &'static str {
    "main.kscript"
}

struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        let path = env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-projects-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(cmd: &mut Command, error: Option<&str>) -> Value {
    let output = cmd.env_remove("KSCRIPT_ENV").output().unwrap();
    let mut result: Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{cmd:?}: {output:?}"));
    if let Some(code) = error {
        assert_eq!(
            output.status.code(),
            Some(crate::support::stopped(
                cmd.get_args()
                    .next()
                    .and_then(|a| a.to_str())
                    .unwrap_or_default()
            )),
            "{cmd:?}: {output:?}"
        );
        assert_eq!(result["diagnostics"][0]["code"], code, "{cmd:?}: {result}");
    } else {
        assert!(output.status.success(), "{cmd:?}: {result}");
    }
    result["result"].take()
}

#[test]
fn developers_can_check_test_build_and_run_every_starter_offline() {
    support::needs_released_catalogue!();
    let temp = Directory::new("offline");
    let served = "main.kscript";
    for (kind, entry, cases, dependency) in [
        ("app", "main.kscript", 1, "models/user.kscript"),
        ("web", "web.kscript", 1, "_components/home.kscript"),
        (
            "api",
            served,
            1,
            "libraries/kscript-router/src/index.kscript",
        ),
        // One case for the API and one for the page.
        (
            "fullstack",
            served,
            2,
            "libraries/kscript-html/src/index.kscript",
        ),
    ] {
        let root = temp.0.join(format!("{kind} sample"));
        let mut create = Command::new(CLI);
        create.args(["make", "app"]).arg(&root);
        if kind != "app" {
            create.arg(format!("--{kind}"));
        }
        // The database of a new project needs a newer catalogue.
        // `tests/new_projects.py` of kscript-libraries tries it.
        let serves = matches!(kind, "api" | "fullstack");
        if serves {
            create.args(["--database", "none"]);
        }
        assert_eq!(invoke(&mut create, None)["entry"], entry);
        let readme = fs::read_to_string(root.join("README.md")).unwrap();
        assert!(readme.contains("kscript test") && !readme.contains("{{"));
        if serves {
            // The entry lists route files; each holds one `routes` block.
            let app = fs::read_to_string(root.join(entry)).unwrap();
            assert!(app.contains("bootstrap {"));
            assert_eq!(app.contains("routes/web.kscript"), kind == "fullstack");
            for lock in ["kscript.lock", "kscript.dev.lock"] {
                assert!(root.join(lock).is_file(), "{lock}");
            }
            assert_eq!(app.contains("routes/web.kscript"), kind == "fullstack");
            let config: Value =
                serde_json::from_slice(&fs::read(root.join("kscript.json")).unwrap()).unwrap();
            assert_eq!(config["main"], entry);
        }
        if kind != "web" {
            let config: Value =
                serde_json::from_slice(&fs::read(root.join("kscript.json")).unwrap()).unwrap();
            assert_eq!(config["main"], entry);
        }
        let run = |args: &[&str], error| {
            invoke(
                Command::new(CLI)
                    .current_dir(&root)
                    .env_remove("KSCRIPT_CATALOG")
                    .args(args),
                error,
            )
        };
        run(&["check", entry, "--locked"], None);
        // A starter lock from an older catalogue verifies, and refreshing it
        // converges on the current format.
        run(&["lock", entry], None);
        let lock = fs::read(root.join("kscript.lock")).unwrap();
        run(&["lock", entry], None);
        assert_eq!(fs::read(root.join("kscript.lock")).unwrap(), lock);
        run(&["check", entry, "--locked"], None);
        if cfg!(feature = "testing") {
            let report = run(&["test"], None);
            // Library doc examples run too; count only the project's own cases.
            let own = report["cases"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| {
                    let file = c["file"].as_str().unwrap().replace('\\', "/");
                    !file.starts_with("./libraries/")
                })
                .count();
            assert_eq!(own, cases);
            assert_eq!(report["failed"], 0);
        }
        let exe = format!("sample{}", env::consts::EXE_SUFFIX);
        run(&["build", entry, "--out", &exe, "--locked"], None);
        if kind == "app" {
            assert_eq!(
                run(&["run", entry, "--locked"], None)["output"],
                "Hello joan"
            );
            let output = Command::new(root.join(&exe)).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"Hello joan\n");
        } else {
            // The manifest main with a listen delegation serves under `run`;
            // the server exercise below covers it.
            exercise_server(&root, kind, Command::new(CLI).args(["run", entry]), true);
            exercise_server(&root, kind, &mut Command::new(root.join(exe)), false);
        }

        let path = root.join(dependency);
        let edited = fs::read_to_string(&path).unwrap() + "\n// Local edit\n";
        fs::write(&path, &edited).unwrap();
        // The application's own files are not pinned. A vendored package is.
        let vendored = dependency.starts_with("libraries/");
        run(
            &["check", entry, "--locked"],
            vendored.then_some("KS_LOCK_DRIFT"),
        );
        invoke(&mut create, Some("KS_CREATE"));
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    }
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}

fn exercise_server(root: &Path, kind: &str, cmd: &mut Command, vm: bool) {
    cmd.current_dir(root)
        .env_remove("KSCRIPT_CATALOG")
        .env_remove("KSCRIPT_ENV");
    if kind == "named" {
        cmd.args(["--port", "0"]);
    } else {
        cmd.args(["--serve", "--listen", "127.0.0.1:0"]);
    }
    if kind == "web" {
        cmd.args(["--read", "data"]);
    }
    if vm {
        cmd.arg("--locked");
    }
    let mut child = Server(
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stderr = child.0.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for message in BufReader::new(stderr).lines().map_while(Result::ok) {
            if tx.send(message).is_err() {
                break;
            }
        }
    });
    let ready = rx
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|error| {
            let _ = child.0.kill();
            let mut output = String::new();
            child
                .0
                .stdout
                .take()
                .unwrap()
                .read_to_string(&mut output)
                .unwrap();
            panic!("{cmd:?} did not start a listener ({error}): {output}");
        });
    let address: SocketAddr = ready
        .strip_prefix("LISTENING ")
        .expect(&ready)
        .parse()
        .unwrap();
    assert!(address.ip().is_loopback());
    let request = |target: &str, status: u16| {
        let timeout = Duration::from_secs(5);
        let mut stream = TcpStream::connect_timeout(&address, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        stream.set_write_timeout(Some(timeout)).unwrap();
        // Say so: the server keeps a connection open otherwise, and this reads to its end.
        write!(
            stream,
            "{target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        let (headers, body) = text.split_once("\r\n\r\n").expect(&text);
        assert!(
            headers.starts_with(&format!("HTTP/1.1 {status} ")),
            "{target}: {text}"
        );
        if status == 405 {
            assert!(headers.contains("Allow: GET, HEAD"), "{text}");
        }
        if target.starts_with("HEAD ") {
            assert!(body.is_empty(), "{text}");
        }
        (headers.to_owned(), body.to_owned())
    };
    if kind == "route" {
        assert_eq!(request("GET /blog-post", 200).1, "Hello BlogPost");
        request("HEAD /blog-post", 200);
        request("POST /blog-post", 405);
        request("GET /unknown", 404);
        return;
    }
    if kind == "web" {
        request("HEAD /health", 200);
        request("GET /unknown", 404);
        request("POST /health", 405);
        request("GET /health%GG", 400);
        let (headers, body) = request("GET /", 200);
        assert!(headers.contains("Content-Type: text/html"));
        assert!(body.contains("Hello, KScript!"));
        return;
    }
    let (headers, body) = request("GET /api/health", 200);
    assert!(headers.contains("Content-Type: text/plain"));
    assert_eq!(body, "ok");
    request("HEAD /api/health", 200);
    request("POST /api/health", 405);
    request("GET /api/health%GG", 400);
    request("GET /unknown", 404);
    assert_eq!(request("GET /api/hello/Joan", 200).1, "Hello Joan");
    if kind == "fullstack" {
        let (headers, body) = request("GET /?name=%3Cb%3E", 200);
        assert!(headers.contains("Content-Type: text/html"));
        assert!(body.contains("<h1>Hello &lt;b&gt;</h1>"));
    } else {
        request("GET /", 404);
    }
}

#[test]
fn invalid_catalogue_paths_fail_before_creating_a_project() {
    support::needs_released_catalogue!();
    let temp = Directory::new("catalogue");
    let root = temp.0.join("unsafe");
    let catalogue = temp.0.join("catalogue.json");
    let (_, mut data) = support::catalogue().unwrap();
    let file = &mut data["files"]["kscript-routes/kscript.json"];
    let mut package: Value = serde_json::from_str(file.as_str().unwrap()).unwrap();
    package["parts"] = json!(["src/../../../outside.kscript"]);
    *file = json!(package.to_string());
    fs::write(&catalogue, data.to_string()).unwrap();
    let mut cmd = Command::new(CLI);
    cmd.env("KSCRIPT_CATALOG", &catalogue)
        .args(["make", "app", "--api", "--database", "none"])
        .arg(&root);
    // The package counts as one that this release does not have.
    invoke(&mut cmd, Some("KS_PACKAGE_VERSION"));
    assert!(!root.exists());
    assert!(!temp.0.join("outside.kscript").exists());
}

#[test]
fn invalid_source_keeps_target_available_for_retry() {
    support::needs_released_catalogue!();
    let temp = Directory::new("retry");
    let root = temp.0.join("fixture");
    let (_, mut data) = support::catalogue().unwrap();
    data["files"]["kscript-router/src/index.kscript"] = json!("fn broken(");
    let invalid = temp.0.join("broken.json");
    fs::write(&invalid, data.to_string()).unwrap();
    let mut cmd = Command::new(CLI);
    cmd.args(["make", "app", "--api", "--database", "none"])
        .arg(&root)
        .env("KSCRIPT_CATALOG", &invalid);
    assert!(!cmd.output().unwrap().status.success());
    assert!(!root.exists());
    let mut retry = Command::new(CLI);
    invoke(
        retry
            .args(["make", "app", "--api", "--database", "none"])
            .arg(&root),
        None,
    );
}

#[cfg(feature = "ide")]
#[test]
fn generated_blocks_serve_and_register_without_implicit_permissions() {
    support::needs_released_catalogue!();
    let temp = Directory::new("blocks");
    let root = temp.0.join("api");
    invoke(
        Command::new(CLI)
            .args(["make", "app", "--api", "--database", "none"])
            .arg(&root),
        None,
    );
    let run = |args: &[&str], error| invoke(Command::new(CLI).current_dir(&root).args(args), error);
    run(&["lib", "add", "kscript/docker"], None);
    let manifest = fs::read(root.join("kscript.json")).unwrap();
    let app: Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(app["dependencies"]["kscript/routes"]["listen"], true);
    run(&["make", "route", "BlogPost"], None);
    run(&["make", "env", "Staging"], None);
    assert_eq!(fs::read(root.join("kscript.json")).unwrap(), manifest);
    let list = run(&["deploy", "--list"], None);
    assert_eq!(list["targets"][0]["name"], "staging");
    assert_eq!(list["targets"][0]["provider"], "kscript/docker");
    run(&["deploy", "--lock"], None);
    let plan = run(&["deploy", "--env", "staging", "--plan"], None);
    assert_eq!(plan["program"], "docker");
    let compose: Value = serde_json::from_str(plan["input"].as_str().unwrap()).unwrap();
    assert_eq!(
        compose["services"]["worker"]["ports"][0],
        "127.0.0.1:8080:8080"
    );
    let entry = "blog-post.routes.kscript";
    run(&["lock", entry], None);
    run(&["run", entry, "--locked"], Some("KS_GRANT"));
    exercise_server(&root, "route", Command::new(CLI).args(["run", entry]), true);
}

#[test]
fn a_made_job_names_its_packages_and_checks_as_its_comment_says() {
    support::needs_released_catalogue!();
    let temp = Directory::new("job");
    let root = &temp.0;
    fs::write(
        root.join("kscript.json"),
        r#"{"schemaVersion":1,"dependencies":{}}"#,
    )
    .unwrap();
    let run = |args: &[&str]| invoke(Command::new(CLI).current_dir(root).args(args), None);
    let made = run(&["make", "job", "SendEmail"]);
    assert_eq!(made["missing"], json!(["kscript/job", "kscript/queue"]));
    for package in ["kscript/job", "kscript/queue"] {
        run(&["lib", "add", package]);
    }
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(root.join("kscript.json")).unwrap()).unwrap();
    for package in ["kscript/job", "kscript/queue"] {
        manifest["dependencies"][package]["service"] = json!(true);
    }
    fs::write(root.join("kscript.json"), manifest.to_string()).unwrap();
    run(&["lib", "get"]);
    // The lines of the comment in the made file, then the call that it names.
    let source = fs::read_to_string(root.join("jobs/send-email.kscript")).unwrap();
    let mut main: String = source
        .lines()
        .filter_map(|line| line.strip_prefix("//     "))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(main.lines().count(), 2);
    main.push_str("SendEmail->dispatch(id: 1)\n");
    fs::write(root.join("main.kscript"), main).unwrap();
    run(&["lock", "main.kscript"]);
    run(&["check", "main.kscript", "--locked"]);
}

#[cfg(feature = "ide")]
#[test]
fn named_environment_preserves_the_docker_plan_and_requires_a_grant() {
    support::needs_released_catalogue!();
    let temp = Directory::new("named");
    let mut plans = Vec::new();
    for named in [false, true] {
        let root = temp.0.join(if named { "named" } else { "docker" });
        invoke(
            Command::new(CLI)
                .args(["make", "app", "--api", "--database", "none"])
                .arg(&root),
            None,
        );
        let run =
            |args: &[&str], error| invoke(Command::new(CLI).current_dir(&root).args(args), error);
        run(&["lib", "add", "kscript/docker"], None);
        if named {
            run(&["lib", "add", "kscript/run"], None);
        }
        let manifest = fs::read(root.join("kscript.json")).unwrap();
        run(&["make", "env", "Staging"], None);
        assert_eq!(fs::read(root.join("kscript.json")).unwrap(), manifest);
        let source = fs::read_to_string(root.join("environments/staging.kscript")).unwrap();
        assert_eq!(source.contains("environment staging {"), named);
        plans.push(run(&["deploy", "--env", "staging", "--plan"], None));
        if named {
            let preview = run(&["run", "--env", "staging", "--plan"], None);
            assert_eq!(preview["runtime"], "docker");
            assert_eq!(preview["kind"], "site");
            assert_eq!(preview["port"], 8080);
            run(&["run", "--env", "staging"], Some("KS_LOCK_MISSING"));
            run(&["deploy", "--lock"], None);
            run(&["run", "--env", "staging"], Some("KS_GRANT"));
            let fallback = run(&["make", "env", "BlogPost,If", "--dry-run"], None);
            for name in ["blog-post", "if"] {
                let file = format!("environments/{name}.kscript");
                assert!(
                    fallback["preview"][file]
                        .as_str()
                        .unwrap()
                        .contains(&format!("name: \"{name}\""))
                );
            }
        }
    }
    assert_eq!(plans[0], plans[1]);
}

#[cfg(feature = "ide")]
#[test]
fn a_locked_default_site_serves_the_api_on_loopback() {
    support::needs_released_catalogue!();
    let temp = Directory::new("default-site");
    let root = temp.0.join("api");
    invoke(
        Command::new(CLI)
            .args(["make", "app", "--api", "--database", "none"])
            .arg(&root),
        None,
    );
    let run = |args: &[&str]| invoke(Command::new(CLI).current_dir(&root).args(args), None);
    run(&["lib", "add", "kscript/run"]);
    fs::write(
        root.join("environments.kscript"),
        r#"import "kscript/run" as environment
environment local(default) { fn build(setup: Setup) => setup->run(as: site, port: 8080) }
"#,
    )
    .unwrap();
    run(&["deploy", "--lock"]);
    run(&["lock", entry_of(&root)]);
    exercise_server(&root, "named", Command::new(CLI).arg("run"), true);
}

#[cfg(all(unix, feature = "ide"))]
fn executable(path: &Path, source: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, format!("#!/bin/sh\nset -eu\n{source}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(all(unix, feature = "ide"))]
#[test]
fn managed_steps_validate_before_effects_and_clean_up() {
    support::needs_released_catalogue!();
    let temp = Directory::new("steps");
    let root = &temp.0;
    let log = root.join("trace");
    let docker = root.join("docker");
    let step = root.join("record");
    executable(
        &docker,
        r#"
test -z "${UNRELATED-}${DB_PASSWORD-}"
echo "$*" >>trace
if [ "$1" = run ]; then
    for word in "$@"; do
        case "$word" in type=bind,source=*)
            file=${word#type=bind,source=}
            test "$(cat "${file%%,target=*}")" = fixture;;
        esac
    done
    printf '%064d\n' 1
fi"#,
    );
    executable(
        &step,
        r#"
test -z "${UNRELATED-}${DB_PASSWORD-}"
echo "step:$1:$#" >>trace
test "$1" != fail"#,
    );
    let run = |args: &[&str], error| {
        invoke(
            Command::new(CLI)
                .current_dir(root)
                .env("UNRELATED", "private")
                .args(args),
            error,
        )
    };
    run(&["lib", "add", "kscript/run"], None);
    fs::write(root.join(".env.local"), "DB_PASSWORD=fixture").unwrap();
    fs::write(root.join("main.kscript"), "echo 'done'").unwrap();
    let env = root.join("environments.kscript");
    let source = r#"import "kscript/run" as environment
environment local(default) {
    fn build(setup: Setup) {
        let image = "registry.example.org/team/db@sha256:" + "a"->repeat(64)
        let db = {image: image, ports: ["15432:5432"], secretFiles: {DB_PASSWORD_FILE: "DB_PASSWORD"}, ready: ["probe"], data: "/data"}
        return setup->steps(before: [["record","two words"]], after: ["record after"])->set("services", {db: db})
    }
}"#;
    fs::write(&env, source).unwrap();
    let preview = run(&["run", "--plan"], None);
    assert_eq!(preview["required"], json!(["DB_PASSWORD"]));
    assert_eq!(preview["passEnv"], json!(["DB_PASSWORD"]));
    assert_eq!(preview["services"], json!(["db"]));
    assert!(!preview.to_string().contains("fixture"));
    run(&["deploy", "--lock"], None);
    run(&["run"], Some("KS_GRANT"));
    run(&["main.kscript", "--json"], None);
    run(&["run", "--env", "local", "main.kscript"], None);
    let args = [
        "run",
        "--docker",
        docker.to_str().unwrap(),
        "--step-exec",
        step.to_str().unwrap(),
        "--pass-env",
        "DB_PASSWORD",
    ];
    run(&args[..5], Some("KS_GRANT"));
    let mut reordered = args.to_vec();
    reordered.push("main.kscript");
    assert_eq!(
        Command::new(CLI)
            .current_dir(root)
            .env_remove("KSCRIPT_ENV")
            .args(reordered)
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
    assert!(!log.exists());
    assert_eq!(run(&args, None)["output"], "done");
    let trace = fs::read_to_string(&log).unwrap();
    assert!(
        trace.contains("--publish 127.0.0.1:15432:5432")
            && trace.contains("--volume kscript-")
            && trace.contains("target=/run/secrets/DB_PASSWORD,readonly")
            && !trace.contains("fixture")
    );
    assert!(trace.contains(" probe\nstep:two words:1\nstep:after:1\nstop "));
    fs::write(&log, "").unwrap();
    fs::write(&env, source.replace("two words", "fail")).unwrap();
    run(&args, Some("KS_LOCK_DRIFT"));
    assert_eq!(fs::read_to_string(&log).unwrap(), "");
    run(&["deploy", "--lock"], None);
    run(&args, Some("KS_LAUNCH"));
    let trace = fs::read_to_string(&log).unwrap();
    assert!(trace.contains("step:fail:1\nstop ") && !trace.contains("after"));
}

#[cfg(all(unix, feature = "ide"))]
#[test]
fn managed_site_swaps_valid_edits_and_stops_once() {
    support::needs_released_catalogue!();
    let temp = Directory::new("reload");
    let root = temp.0.join("api");
    invoke(
        Command::new(CLI)
            .args(["make", "app"])
            .arg(&root)
            .args(["--api", "--database", "none"]),
        None,
    );
    let run = |args: &[&str]| invoke(Command::new(CLI).current_dir(&root).args(args), None);
    run(&["lib", "add", "kscript/run"]);
    fs::write(
        root.join("environments.kscript"),
        include_str!("../examples/run/managed/environments.kscript"),
    )
    .unwrap();
    let step = root.join("record");
    executable(&step, "echo \"$1\" >>trace");
    run(&["deploy", "--lock"]);
    run(&["lock", entry_of(&root)]);
    assert_eq!(
        run(&["run", "--env", "mail", "--plan"])["services"],
        json!(["mailpit"])
    );
    let mut child = Server(
        Command::new(CLI)
            .current_dir(&root)
            .env_remove("KSCRIPT_ENV")
            .args(["run", "--port", "0", "--step-exec"])
            .arg(step)
            .arg("--locked")
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(child.0.stderr.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.starts_with("LISTENING "), "{}", line);
    let get = || {
        thread::sleep(Duration::from_millis(150));
        let mut client = TcpStream::connect(line.trim().split_once(' ').unwrap().1).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .write_all(b"GET /api/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        response
    };
    // A saved change is taken over soon after, by itself.
    let fresh = || (0..40).any(|_| get().contains("fresh"));
    // A listed route file is covered by the lock. Only the entry is editable
    // without relocking.
    let entry = root.join(entry_of(&root));
    let site = root.join("routes/api.kscript");
    let src = fs::read_to_string(&entry).unwrap();
    assert!(get().ends_with("ok"));
    fs::write(&entry, "fn broken(").unwrap();
    assert!(get().ends_with("ok"));
    fs::write(&entry, &src).unwrap();
    let routes = fs::read_to_string(&site).unwrap();
    fs::write(&site, routes.replace("\"ok\"", "\"fresh\"")).unwrap();
    run(&["lock", entry_of(&root)]);
    assert!(fresh());
    // Nobody reads what it prints. Neither a request nor its end waits.
    let src = fs::read_to_string(&entry).unwrap();
    let much = "for i in 0..10 { echo 'x'->repeat(80000) }";
    fs::write(&entry, format!("{src}\n{much}\n")).unwrap();
    run(&["lock", entry_of(&root)]);
    for _ in 0..6 {
        assert!(get().contains("fresh"));
    }
    // Nor does it need anybody to be there.
    fs::write(&entry, format!("{src}\n{much}\n")).unwrap();
    drop(child.0.stdout.take());
    for _ in 0..3 {
        assert!(get().contains("fresh"));
    }
    drop(child.0.stderr.take());
    fs::write(&entry, "fn broken(").unwrap();
    for _ in 0..3 {
        assert!(get().contains("fresh"));
    }
    assert!(
        Command::new("kill")
            .args(["-TERM", &child.0.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    for _ in 0..100 {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success());
            assert_eq!(
                fs::read_to_string(root.join("trace")).unwrap(),
                "starting site\nstopped\n"
            );
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("managed site did not stop");
}
