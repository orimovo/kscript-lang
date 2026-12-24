//! Expected results for the properties and operators of money, durations, paths
//! and addresses, in one table for each. The VM and both standalone backends
//! print the same.
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    fn new(label: &str, source: &str) -> Self {
        let name = format!("ks-tables-{}-{label}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("main.kscript"), source).unwrap();
        Self(root)
    }

    fn cli(&self, args: &[&str]) -> Output {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(args)
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?} {output:?}");
        output
    }

    /// What it prints on the VM and in every program this CLI can build.
    fn outputs(&self) -> Vec<(&'static str, String)> {
        let vm = self.cli(&["run", "main.kscript"]);
        let vm: serde_json::Value = serde_json::from_slice(&vm.stdout).unwrap();
        let mut all = vec![("vm", vm["result"]["output"].as_str().unwrap().to_owned())];
        let modes = ["--native", "--fast"];
        let count = if cfg!(feature = "fast-build") { 2 } else { 1 };
        for mode in &modes[..count] {
            let name = format!("app{mode}{}", std::env::consts::EXE_SUFFIX);
            self.cli(&["build", "main.kscript", "--out", &name, mode]);
            let output = Command::new(self.0.join(&name)).output().unwrap();
            assert!(output.status.success(), "{mode}: {output:?}");
            all.push((*mode, String::from_utf8(output.stdout).unwrap()));
        }
        all
    }
}

/// Each expression prints its expected text. `values` declares what they use.
fn table(label: &str, values: &str, rows: &[(&str, &str)]) {
    let mut source = format!("{values}\n");
    for (expression, _) in rows {
        source.push_str(&format!("echo {expression}\n"));
    }
    for (backend, output) in Script::new(label, &source).outputs() {
        let lines: Vec<&str> = output.trim_end_matches('\n').split('\n').collect();
        assert_eq!(lines.len(), rows.len(), "{backend}: {output}");
        let wrong: Vec<_> = rows
            .iter()
            .zip(lines)
            .filter(|((_, expected), actual)| expected != actual)
            .collect();
        assert!(wrong.is_empty(), "{backend}: {wrong:#?}");
    }
}

#[test]
fn money() {
    table(
        "money",
        "let price: money = \"GBP19.99\"\nlet fee: money = \"GBP5.01\"\n\
         let refund: money = \"-GBP5.01\"\nlet yen: money = \"JPY500\"",
        &[
            ("price < fee", "false"),
            ("price > fee", "true"),
            ("price <= price", "true"),
            ("fee >= price", "false"),
            ("refund < fee", "true"),
            ("price == fee", "false"),
            (
                "[price, refund, fee]->sortBy(fn(m) => m)->join(\" \")",
                "-GBP5.01 GBP5.01 GBP19.99",
            ),
            ("price - fee", "GBP14.98"),
            ("fee - price", "-GBP14.98"),
            ("price + fee", "GBP25.00"),
            ("price - refund", "GBP25.00"),
            ("price / fee", "3.9900199600798403"),
            ("-price", "-GBP19.99"),
            // Halves round away from zero.
            ("price * 1.5", "GBP29.99"),
            ("3 * price", "GBP59.97"),
            ("price / 3", "GBP6.66"),
            ("price.amount", "19.99"),
            ("refund.amount", "-5.01"),
            ("price.currency", "GBP"),
            ("yen.amount", "500.0"),
            ("yen.currency", "JPY"),
        ],
    );
}

#[test]
fn duration() {
    table(
        "duration",
        "let film: duration = \"90m\"\nlet slot: duration = \"2h\"",
        &[
            ("film.ms", "5400000"),
            ("film.seconds", "5400.0"),
            ("film.minutes", "90.0"),
            ("film.hours", "1.5"),
            ("film.days", "0.0625"),
            ("film < slot", "true"),
            ("film > slot", "false"),
            ("film <= film", "true"),
            ("film >= slot", "false"),
            ("film + slot", "3h30m"),
            ("slot - film", "30m"),
            ("film - slot", "-30m"),
            ("slot % film", "30m"),
            ("slot / film", "1.3333333333333333"),
            ("film * 2", "3h"),
            ("film / 4", "22m30s"),
            ("-film", "-1h30m"),
        ],
    );
}

#[test]
fn file_path() {
    table(
        "path",
        "let archive: filePath = \"data/archive.tar.gz\"\nlet dotted: filePath = \".env\"\n\
         let folder: filePath = \"a/b/\"\nlet note: filePath = \"C:\\\\notes\\\\todo.txt\"",
        &[
            ("archive.name", "archive.tar.gz"),
            ("archive.stem", "archive.tar"),
            ("archive.extension", "gz"),
            // A name that only starts with a dot has no extension.
            ("dotted.stem", ".env"),
            ("dotted.extension.length", "0"),
            ("folder.name", "b"),
            ("folder.stem", "b"),
            ("folder.extension.length", "0"),
            ("note.name", "todo.txt"),
            ("note.stem", "todo"),
            ("note.extension", "txt"),
            ("folder < archive", "true"),
        ],
    );
}

// Where a connection to the address goes, not how it is written. An address
// that is missing here as private is one a program would send a request to.
#[test]
fn ip_reach() {
    const OPEN: &str = "false false";
    const INSIDE: &str = "true false";
    const LOCAL: &str = "true true";
    let rows = [
        ("127.0.0.1", LOCAL),
        ("127.255.255.254", LOCAL),
        ("::1", LOCAL),
        ("::ffff:127.0.0.1", LOCAL),
        ("10.0.0.1", INSIDE),
        ("172.16.0.1", INSIDE),
        ("172.31.255.255", INSIDE),
        ("192.168.0.12", INSIDE),
        // Link-local, with the metadata address of cloud servers.
        ("169.254.169.254", INSIDE),
        // Shared by the customers of one network operator.
        ("100.64.0.1", INSIDE),
        ("100.127.255.255", INSIDE),
        ("fd00::1", INSIDE),
        ("fc00::1", INSIDE),
        ("fe80::1", INSIDE),
        ("febf::1", INSIDE),
        ("fec0::1", INSIDE),
        // The same IPv4 addresses written as IPv6.
        ("::ffff:10.0.0.1", INSIDE),
        ("::ffff:a9fe:a9fe", INSIDE),
        ("::ffff:192.168.0.12", INSIDE),
        ("::ffff:100.64.0.1", INSIDE),
        // Not loopback addresses, yet a connection reaches this machine.
        ("0.0.0.0", INSIDE),
        ("::", INSIDE),
        ("::ffff:0.0.0.0", INSIDE),
        ("8.8.8.8", OPEN),
        ("9.255.255.255", OPEN),
        ("11.0.0.0", OPEN),
        ("100.63.255.255", OPEN),
        ("100.128.0.0", OPEN),
        ("126.255.255.255", OPEN),
        ("128.0.0.1", OPEN),
        ("169.253.255.255", OPEN),
        ("169.255.0.0", OPEN),
        ("172.15.255.255", OPEN),
        ("172.32.0.0", OPEN),
        ("192.167.255.255", OPEN),
        ("192.169.0.0", OPEN),
        ("2001:4860:4860::8888", OPEN),
        ("::ffff:8.8.8.8", OPEN),
        ("::ffff:172.32.0.0", OPEN),
        ("::2", OPEN),
    ];
    let shown: Vec<_> = rows
        .iter()
        .map(|(address, reach)| (format!("reach(\"{address}\")"), *reach))
        .collect();
    let rows: Vec<_> = shown
        .iter()
        .map(|(call, reach)| (&**call, *reach))
        .collect();
    table(
        "ip",
        "fn reach(address: ip): string => \"{address.isPrivate} {address.isLoopback}\"",
        &rows,
    );
}
