//! The operators a struct's `plus`, `minus` and `times` give, on list items
//! and in `->sum()`.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ks-operators-{}-{next}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Self(dir)
    }

    fn kscript(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
}

const POINT: &str = r#"struct Point {
    x: int, y: int,
    fn plus(other: Point): Point => Point(x: this.x + other.x, y: this.y + other.y)
    fn minus(other: Point): Point => Point(x: this.x - other.x, y: this.y - other.y)
    fn times(by: int): Point => Point(x: this.x * by, y: this.y * by)
}
"#;

const USED: &str = r#"let points: list<Point> = [Point(x: 1, y: 2), Point(x: 3, y: 4), Point(x: 5, y: 6)]
echo points->sum()
let none: list<Point> = []
echo none->sum()
fn total(all: list<Point>): Point? => all->sum()
echo total(points->take(2))
var held = points
held[0] += Point(x: 10, y: 10)
held[1] -= Point(x: 1, y: 1)
held[2] *= 2
echo held
echo points
"#;

#[test]
fn a_sum_and_list_items_use_the_methods_of_the_struct() {
    let folder = Folder::new(&format!("{POINT}{USED}"));
    let expected = "{x: 9, y: 12}\nnull\n{x: 4, y: 6}\n\
                    [{x: 11, y: 12}, {x: 2, y: 3}, {x: 10, y: 12}]\n\
                    [{x: 1, y: 2}, {x: 3, y: 4}, {x: 5, y: 6}]";
    let (status, data) = folder.kscript(&["run", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    assert_eq!(data["result"]["output"], expected, "{data}");
    for (name, how) in [("fast", &[][..]), ("native", &["--native"])] {
        let mut build = vec!["build", "main.kscript", "--out", name];
        build.extend(how);
        let (status, data) = folder.kscript(&build);
        assert_eq!(status, Some(0), "{data}");
        let output = Command::new(folder.0.join(name)).output().unwrap();
        let printed = String::from_utf8(output.stdout).unwrap();
        assert_eq!(printed.trim_end(), expected, "{how:?}");
    }
}

#[test]
fn a_method_that_does_not_fit_is_refused_where_it_is_used() {
    for (source, code, offending) in [
        (
            "struct P { x: int, fn plus(other: P): int => this.x + other.x }\n\
             let all: list<P> = [P(x: 1)]\necho all->sum()\n",
            "KS_TYPE",
            "all->sum()",
        ),
        (
            "struct P { x: int, fn plus(by: int): P => P(x: this.x + by) }\n\
             let all: list<P> = [P(x: 1)]\necho all->sum()\n",
            "KS_TYPE",
            "all->sum()",
        ),
        (
            "struct P { x: int, fn plus(by: int): P => P(x: this.x + by) }\n\
             var all: list<P> = [P(x: 1)]\nall[0] += P(x: 2)\n",
            "KS_TYPE",
            "P(x: 2)",
        ),
    ] {
        let folder = Folder::new(source);
        let (status, data) = folder.kscript(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{source}: {data}");
        let found = &data["diagnostics"][0];
        assert_eq!(found["code"], code, "{source}: {data}");
        let start = found["start"].as_u64().unwrap() as usize;
        let end = found["end"].as_u64().unwrap() as usize;
        let marked = &source[start..end];
        assert!(
            offending.contains(marked) || marked.contains(offending),
            "{marked}: {data}"
        );
    }
}
