//! The report of a run: lines for a person or JSON for a program, and a JUnit
//! file for a build server.

use crate::modules;
use crate::{Result, codes, json::json};
use serde_json::Value;
use std::io::IsTerminal;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Report {
    pub human: bool,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub broken: bool,
    /// Kept only for `--junit`.
    pub keep: Option<Vec<(PathBuf, Value)>>,
}

impl Report {
    fn count(&self) -> usize {
        self.passed + self.failed + self.skipped
    }

    pub(super) fn open(&mut self, out: &mut impl Write) -> std::io::Result<()> {
        if !self.human {
            write!(out, "{{\"schemaVersion\":1,\"result\":{{\"cases\":[")?;
        }
        Ok(())
    }

    pub(super) fn case(&mut self, out: &mut impl Write, file: &Path, case: Value) {
        let comma = !self.human && self.count() != 0;
        if case["passed"] == false {
            self.failed += 1;
        } else if case["skipped"].is_string() {
            self.skipped += 1;
        } else {
            self.passed += 1;
        }
        let written = if self.human {
            show(out, file.strip_prefix(".").unwrap_or(file), &case)
        } else {
            write!(out, "{}{case}", if comma { "," } else { "" })
        };
        self.broken |= written.is_err();
        if let Some(kept) = &mut self.keep {
            kept.push((file.to_owned(), case));
        }
    }

    /// `nothing` says why a run without a case is no mistake.
    pub(super) fn close(
        &mut self,
        out: &mut impl Write,
        grants: Option<Value>,
        nothing: Option<&str>,
    ) -> std::io::Result<()> {
        let (passed, failed, skipped) = (self.passed, self.failed, self.skipped);
        let empty = self.count() == 0;
        if self.human {
            return match (empty, nothing) {
                (true, Some(why)) => writeln!(out, "{why}"),
                (true, None) => writeln!(out, "No tests matched the filter."),
                _ if skipped > 0 => {
                    writeln!(out, "\n{passed} passed, {failed} failed, {skipped} skipped")
                }
                _ => writeln!(out, "\n{passed} passed, {failed} failed"),
            };
        }
        write!(out, "],\"passed\":{passed},\"failed\":{failed}")?;
        if skipped > 0 {
            write!(out, ",\"skipped\":{skipped}")?;
        }
        if empty && nothing.is_none() {
            write!(out, ",\"error\":\"KS_TEST_EMPTY\"")?;
        } else if let Some(grants) = grants {
            write!(out, ",\"grants\":{grants}")?;
        }
        writeln!(out, "}}}}")
    }

    pub(super) fn junit(&self, to: &Path, tested: &[PathBuf]) -> Result<()> {
        let cases = self.keep.as_deref().unwrap_or_default();
        // Looked at again: the tests have run since.
        target(to, tested)
            .and_then(|path| replace(&path, junit(cases).as_bytes()).ok())
            .ok_or_else(|| json!({"code":"KS_TEST_REPORT","file":to}))
    }
}

/// Refuses a path that no report may be written to, before the tests run.
pub(super) fn claim(to: &Path, tested: &[PathBuf]) -> Result<()> {
    target(to, tested)
        .and_then(|path| {
            // The folder takes a new file.
            let part = beside(&path);
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&part)
                .and_then(|_| fs::remove_file(&part))
                .ok()
        })
        .ok_or_else(|| json!({"code":"KS_TEST_REPORT","file":to}))
}

/// The path of a report: a new file or an earlier report. A file of a project
/// must not choose where it goes, so no link is taken, neither as the file nor
/// as a folder below the project, or without one the folder they started in,
/// or below what is tested.
fn target(to: &Path, tested: &[PathBuf]) -> Option<PathBuf> {
    to.file_name()?;
    let started = std::env::current_dir().ok()?;
    let mut here = started.canonicalize().ok()?;
    if let Ok(Some(project)) = modules::project_root(&here) {
        here = project.to_owned();
    }
    let path = started.join(to);
    let mut walked = PathBuf::new();
    for part in path.components() {
        let inside = walked.canonicalize().is_ok_and(|at| {
            at.starts_with(&here) || tested.iter().any(|folder| at.starts_with(folder))
        });
        walked.push(part);
        if let Ok(found) = walked.symlink_metadata()
            && is_link(&found)
            && (inside || walked == path)
        {
            return None;
        }
    }
    match path.symlink_metadata() {
        // A pipe or a device is never opened.
        Ok(found) => (found.is_file() && earlier(&path)).then_some(path),
        Err(e) => (e.kind() == std::io::ErrorKind::NotFound).then_some(path),
    }
}

fn is_link(found: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if found.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    found.file_type().is_symlink()
}

/// Whether a file holds nothing, or a JUnit report.
fn earlier(path: &Path) -> bool {
    let mut start = Vec::new();
    let read = fs::File::open(path).and_then(|file| file.take(512).read_to_end(&mut start));
    let text = String::from_utf8_lossy(&start);
    let mut text = text.trim_start_matches('\u{feff}').trim_start();
    if let Some(declared) = text.strip_prefix("<?xml") {
        text = declared
            .split_once("?>")
            .map_or("", |(_, rest)| rest.trim_start());
    }
    read.is_ok() && (start.is_empty() || text.starts_with("<testsuites"))
}

fn beside(path: &Path) -> PathBuf {
    let mut part = path.as_os_str().to_owned();
    part.push(format!(".{}.part", std::process::id()));
    part.into()
}

/// Writes a new file and puts it in the place of the old one.
fn replace(path: &Path, text: &[u8]) -> std::io::Result<()> {
    let part = beside(path);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)?;
    let done = file.write_all(text);
    drop(file);
    let done = done.and_then(|()| fs::rename(&part, path));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

/// Text of a test is untrusted: markup is escaped, and what XML cannot hold is
/// left out.
fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe += "&amp;",
            '<' => safe += "&lt;",
            '>' => safe += "&gt;",
            '"' => safe += "&quot;",
            '\'' => safe += "&apos;",
            '\t' | '\n' => safe.push(c),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            _ => safe.push(c),
        }
    }
    safe
}

/// One suite for each test file.
fn junit(cases: &[(PathBuf, Value)]) -> String {
    let failed =
        |cases: &[(PathBuf, Value)]| cases.iter().filter(|c| c.1["passed"] == false).count();
    let skipped =
        |cases: &[(PathBuf, Value)]| cases.iter().filter(|c| c.1["skipped"].is_string()).count();
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites tests=\"{}\" failures=\"{}\" skipped=\"{}\">\n",
        cases.len(),
        failed(cases),
        skipped(cases)
    );
    for suite in cases.chunk_by(|a, b| a.0 == b.0) {
        let file = suite[0].0.strip_prefix(".").unwrap_or(&suite[0].0);
        let file = escape(&file.to_string_lossy());
        xml += &format!(
            "  <testsuite name=\"{file}\" tests=\"{}\" failures=\"{}\" skipped=\"{}\">\n",
            suite.len(),
            failed(suite),
            skipped(suite)
        );
        for (_, case) in suite {
            let name = escape(case["name"].as_str().unwrap_or_default());
            let time = case["ms"].as_u64().unwrap_or_default();
            let time = format!("{}.{:03}", time / 1000, time % 1000);
            xml += &format!("    <testcase classname=\"{file}\" name=\"{name}\" time=\"{time}\"");
            let mut inside = String::new();
            if let Some(why) = case["skipped"].as_str() {
                inside += &format!("      <skipped message=\"{}\"/>\n", escape(why));
            }
            if case["passed"] == false {
                let code = case["diagnostic"]["code"].as_str().unwrap_or_default();
                inside += &format!(
                    "      <failure type=\"{}\">{}</failure>\n",
                    escape(code),
                    escape(&codes::render(&case["diagnostic"]))
                );
            }
            if let Some(output) = case["output"].as_str() {
                inside += &format!("      <system-out>{}</system-out>\n", escape(output));
            }
            if inside.is_empty() {
                xml += "/>\n";
            } else {
                xml += &format!(">\n{inside}    </testcase>\n");
            }
        }
        xml += "  </testsuite>\n";
    }
    xml + "</testsuites>\n"
}

/// From how many milliseconds on a case is slow.
const SLOW: u64 = 1000;

/// One case for a person. Everything goes to the same stream, in order.
fn show(out: &mut impl Write, file: &Path, case: &Value) -> std::io::Result<()> {
    let clean = crate::terminal::clean;
    let failed = case["passed"] == false;
    let skipped = case["skipped"].as_str();
    let on = crate::terminal::colour(std::io::stdout().is_terminal());
    let (colour, word) = match (failed, skipped) {
        (true, _) => (31, "FAIL"),
        (false, Some(_)) => (33, "SKIP"),
        _ => (32, "PASS"),
    };
    write!(
        out,
        "{}  {}  {}",
        crate::terminal::paint(on, colour, word),
        clean(&file.to_string_lossy()),
        clean(case["name"].as_str().unwrap_or_default())
    )?;
    if let Some(about) = case["about"].as_str() {
        write!(out, "  {}", clean(about))?;
    }
    // Only a slow case says how long it took.
    let slow = case["ms"].as_u64().filter(|&ms| ms >= SLOW);
    match skipped {
        Some(why) => writeln!(out, "  ({})", clean(why))?,
        None => match slow {
            Some(ms) => writeln!(out, "  [{}.{} s]", ms / 1000, ms % 1000 / 100)?,
            None => writeln!(out)?,
        },
    }
    if failed {
        if case["outputTruncated"] == true {
            writeln!(out, "  | …")?;
        }
        let mut lines = |text: &Value| {
            text.as_str()
                .unwrap_or_default()
                .lines()
                .try_for_each(|line| {
                    let words: Vec<_> = line.split('\t').map(clean).collect();
                    writeln!(out, "  | {}", words.join("\t"))
                })
        };
        lines(&case["output"])?;
        for request in case["requests"].as_array().into_iter().flatten() {
            lines(&request["request"])?;
            if request["outputTruncated"] == true {
                lines(&json!("…"))?;
            }
            lines(&request["output"])?;
            let failure = &request["diagnostic"];
            if let Some(code) = failure["code"].as_str() {
                let (file, line) = (&failure["file"], &failure["span"]["line"]);
                let file = file.as_str().unwrap_or_default();
                let name = Path::new(file).file_name().unwrap_or_default();
                lines(&json!(format!("{code} {}:{line}", name.to_string_lossy())))?;
            }
        }
        if case["diagnostics"].is_null() {
            writeln!(out, "{}", codes::render(&case["diagnostic"]))?;
        } else {
            writeln!(out, "{}", crate::terminal::mistakes(case))?;
        }
    }
    Ok(())
}
