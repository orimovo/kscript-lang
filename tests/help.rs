use std::process::Command;

fn invoke(args: &[&str], status: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .env("KSCRIPT_ENV", "prod")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(status), "{args:?}: {output:?}");
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn help_is_human_readable_and_consistent() {
    let text = invoke(&["--help"], 0);
    assert!(text.starts_with(concat!("KScript ", env!("CARGO_PKG_VERSION"))));
    assert!(!text.contains("diagnostics"));
    for args in [&[][..], &["-h"], &["help"]] {
        assert_eq!(text, invoke(args, 0));
    }
    for example in [
        "Usage",
        "kscript make app demo",
        "kscript main.kscript",
        "kscript help build",
        "--version",
        "--json",
    ] {
        assert!(text.contains(example), "{example}: {text}");
    }
    let json: serde_json::Value = serde_json::from_str(&invoke(&["help", "--json"], 0)).unwrap();
    assert_eq!(json["schemaVersion"], 1);
    assert_eq!(json["result"]["help"], text);
    for name in json["result"]["commands"].as_array().unwrap() {
        let name = name.as_str().unwrap();
        assert!(text.contains(name));
        assert!(invoke(&["help", name], 0).contains(&format!("kscript {name}")));
    }
}

#[test]
fn topic_help_never_launches_a_tool_or_creates_a_project() {
    for name in [
        "run", "make", "build", "lib", "ide", "mcp", "lsp", "debug", "update",
    ] {
        let help = invoke(&["help", name], 0);
        assert_eq!(help, invoke(&[name, "-h"], 0));
        assert_eq!(help, invoke(&[name, "--help"], 0));
        assert!(help.contains(&format!("kscript {name}")));
    }
    assert!(invoke(&["lib", "--help"], 0).contains("--omit="));
    assert!(invoke(&["run", "--help"], 0).contains("--gc-stats"));
    let build = invoke(&["build", "--help"], 0);
    assert!(build.contains("--out") && build.contains("--session"));
    assert_eq!(build.contains("--fast"), cfg!(feature = "fast-build"));
    for args in [&["help", "missing"][..], &["help", "new", "demo"]] {
        assert!(invoke(args, 2).contains("KS_USAGE"));
    }
}

#[test]
fn only_the_host_cli_offers_certificate_free_serving() {
    let context: serde_json::Value = serde_json::from_str(&invoke(&["context"], 0)).unwrap();
    let commands = context["result"]["commands"].as_array().unwrap();
    assert_eq!(
        commands.iter().any(|s| s == "serve"),
        cfg!(feature = "host")
    );
    if cfg!(feature = "host") {
        let help = invoke(&["serve", "--help"], 0);
        assert_eq!(help, invoke(&["help", "serve"], 0));
        for option in [
            "kscript serve [FILE]",
            "http://127.0.0.1:8000",
            "--read data",
            "--port",
            "--listen-public",
            "plain HTTP",
            "--workers",
            "--locked",
        ] {
            assert!(help.contains(option), "{option}: {help}");
        }
    } else {
        assert!(invoke(&["help", "serve"], 2).contains("KS_USAGE"));
    }
}

// Structure only: every registered command is listed once, inside the
// sections, and the footer is the last line.
#[test]
fn every_command_appears_once_and_before_the_footer() {
    let json = invoke(&["help", "--json"], 0);
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let text = v["result"]["help"].as_str().unwrap();
    let footer = text.find("Try 'kscript help").unwrap();
    assert!(
        text[footer..].lines().count() == 1,
        "nothing follows the footer"
    );
    for command in v["result"]["commands"].as_array().unwrap() {
        let name = command.as_str().unwrap();
        if name == "help" {
            continue;
        }
        let rows: Vec<_> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| {
                l.strip_prefix("  ")
                    .is_some_and(|r| r.split(' ').next() == Some(name))
            })
            .collect();
        assert_eq!(rows.len(), 1, "{name}: {rows:?}");
        let at: usize = text.lines().take(rows[0].0).map(|l| l.len() + 1).sum();
        assert!(at < footer, "{name}");
    }
    let ide = text
        .lines()
        .filter(|l| l.strip_prefix("  ").is_some_and(|r| r.starts_with("ide ")))
        .count();
    assert!(ide <= 1, "ide is listed once at most");
}
