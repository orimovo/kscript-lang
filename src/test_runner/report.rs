//! The report of a run: lines for a person or JSON for a program, and a JUnit
//! file for a build server.

use crate::{Result, codes, json::json};
use serde_json::Value;
use std::{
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

    pub(super) fn junit(&self, to: &Path) -> Result<()> {
        let cases = self.keep.as_deref().unwrap_or_default();
        std::fs::write(to, junit(cases)).map_err(|_| json!({"code":"KS_TEST_REPORT","file":to}))
    }
}

/// Refuses, before the tests run, a path that cannot be written or that holds
/// something else than a report.
pub(super) fn claim(to: &Path) -> Result<()> {
    let refused = |_| json!({"code":"KS_TEST_REPORT","file":to});
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(to)
        .map_err(refused)?;
    let mut start = [0; 5];
    let mut read = 0;
    while read < start.len() {
        match file.read(&mut start[read..]).map_err(refused)? {
            0 => break,
            more => read += more,
        }
    }
    if read > 0 && &start[..read] != b"<?xml" {
        return Err(json!({"code":"KS_TEST_REPORT","file":to}));
    }
    Ok(())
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
            xml += &format!("    <testcase classname=\"{file}\" name=\"{name}\"");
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

/// One case for a person. Everything goes to the same stream, in order.
fn show(out: &mut impl Write, file: &Path, case: &Value) -> std::io::Result<()> {
    let clean = crate::terminal::clean;
    let failed = case["passed"] == false;
    let skipped = case["skipped"].as_str();
    write!(
        out,
        "{}  {}  {}",
        match (failed, skipped) {
            (true, _) => "FAIL",
            (false, Some(_)) => "SKIP",
            _ => "PASS",
        },
        clean(&file.to_string_lossy()),
        clean(case["name"].as_str().unwrap_or_default())
    )?;
    if let Some(about) = case["about"].as_str() {
        write!(out, "  {}", clean(about))?;
    }
    match skipped {
        Some(why) => writeln!(out, "  ({})", clean(why))?,
        None => writeln!(out)?,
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
