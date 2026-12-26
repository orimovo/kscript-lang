//! The line that a person types into `kscript shell`: arrows move in it and go
//! back through earlier lines, and Tab completes a name. Only at a terminal of
//! macOS or Linux. Elsewhere the system's own line is read, as before.
use crate::{
    asking::{self, Pressed},
    meter::terminal,
};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// How many lines are kept, and how long one may be to be kept.
const KEPT: usize = 1000;
const LONG: usize = 4096;
/// A file larger than all of them together was not written here.
const FILE: u64 = (KEPT * (LONG + 1)) as u64;
/// What a line that reads or holds a secret says. It is not kept in the file.
const SECRET: [&str; 10] = [
    "password",
    "secret",
    "hidden",
    "reveal",
    "token",
    "credential",
    "apikey",
    "api_key",
    "env(",
    "setting",
];

pub(super) struct Editor {
    history: Vec<String>,
    /// Where lines stay for the next shell.
    file: Option<PathBuf>,
}

impl Editor {
    pub(super) fn open(file: Option<PathBuf>) -> Self {
        let (history, file) = file.and_then(load).unzip();
        Self {
            history: history.unwrap_or_default(),
            file,
        }
    }

    /// What a person types up to Enter, or nothing at the end.
    pub(super) fn line(
        &mut self,
        prompt: &str,
        names: &BTreeSet<String>,
    ) -> io::Result<Option<String>> {
        let _keys = terminal::keys().ok_or_else(|| io::Error::other("no terminal"))?;
        let mut line: Vec<char> = vec![];
        // What was being typed before an earlier line took its place.
        let mut own = vec![];
        let (mut at, mut back) = (0, self.history.len());
        loop {
            draw(prompt, &line, at)?;
            let pressed = asking::next().map_err(io::Error::other)?;
            let key = match pressed {
                None => return Ok(None),
                Some(Pressed::End) if line.is_empty() => return Ok(None),
                Some(Pressed::End) => "delete".to_owned(),
                Some(Pressed::Key(key)) => key,
                Some(Pressed::Other) => continue,
            };
            match key.as_str() {
                "enter" => {
                    writeln!(io::stdout().lock())?;
                    return Ok(Some(line.into_iter().collect()));
                }
                "left" => at = at.saturating_sub(1),
                "right" => at = line.len().min(at + 1),
                "home" => at = 0,
                "end" => at = line.len(),
                "backspace" if at > 0 => {
                    at -= 1;
                    line.remove(at);
                }
                "delete" if at < line.len() => {
                    line.remove(at);
                }
                "up" if back > 0 => {
                    if back == self.history.len() {
                        own.clone_from(&line);
                    }
                    back -= 1;
                    line = self.history[back].chars().collect();
                    at = line.len();
                }
                "down" if back < self.history.len() => {
                    back += 1;
                    line = match self.history.get(back) {
                        Some(earlier) => earlier.chars().collect(),
                        None => own.clone(),
                    };
                    at = line.len();
                }
                "tab" => complete(&mut line, &mut at, names)?,
                "space" => {
                    line.insert(at, ' ');
                    at += 1;
                }
                // A name of a key that does nothing here is longer than one.
                key => {
                    let mut typed = key.chars();
                    if let (Some(one), None) = (typed.next(), typed.next())
                        && !one.is_control()
                    {
                        line.insert(at, one);
                        at += 1;
                    }
                }
            }
        }
    }

    /// Remembers a line, or a block, for Up. One that may hold a secret, or
    /// begins with a space, is gone when the shell ends.
    pub(super) fn keep(&mut self, block: &str) {
        let lower = block.to_ascii_lowercase();
        let private = block.starts_with(' ') || SECRET.iter().any(|word| lower.contains(word));
        let lines = block
            .lines()
            .filter(|line| !line.trim().is_empty() && line.len() <= LONG);
        let mut new = String::new();
        for line in lines {
            if self.history.last().is_some_and(|last| last == line) {
                continue;
            }
            self.history.push(line.to_owned());
            new.push_str(line);
            new.push('\n');
        }
        // A history that cannot be written is no reason to stop.
        if let Some(file) = self.file.as_deref().filter(|_| !private) {
            let _ = private_file()
                .append(true)
                .open(file)
                .and_then(|mut file| file.write_all(new.as_bytes()));
        }
    }
}

/// For its owner alone.
fn private_file() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// The last lines of an ordinary file of one's own, and the file. A link or
/// anything else there is left alone, and nothing is kept.
fn load(file: PathBuf) -> Option<(Vec<String>, PathBuf)> {
    fs::create_dir_all(file.parent()?).ok()?;
    let text = match fs::symlink_metadata(&file) {
        Ok(meta) if meta.is_file() && meta.len() <= FILE => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).ok()?;
            }
            fs::read_to_string(&file).ok()?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        _ => return None,
    };
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.len() <= LONG && !line.chars().any(char::is_control))
        .collect();
    let last = &lines[lines.len().saturating_sub(KEPT)..];
    if last.len() < lines.len() {
        rewrite(&file, last);
    }
    Some((last.iter().map(|line| (*line).to_owned()).collect(), file))
}

fn rewrite(file: &Path, lines: &[&str]) {
    let beside = file.with_extension(format!("{}.tmp", std::process::id()));
    let done = private_file()
        .truncate(true)
        .open(&beside)
        .and_then(|mut new| {
            lines.iter().try_for_each(|line| writeln!(new, "{line}"))?;
            fs::rename(&beside, file)
        });
    if done.is_err() {
        let _ = fs::remove_file(&beside);
    }
}

/// Draws the line again, moved sideways where it is wider than the terminal.
fn draw(prompt: &str, line: &[char], at: usize) -> io::Result<()> {
    let width = terminal::columns().map_or(80, usize::from);
    let room = width.saturating_sub(prompt.len() + 1).max(1);
    let from = at.saturating_sub(room);
    let shown: String = line[from..].iter().take(room).collect();
    let mut out = io::stdout().lock();
    write!(out, "\r{prompt}{shown}\x1b[K")?;
    let behind = shown.chars().count() - (at - from);
    if behind > 0 {
        write!(out, "\x1b[{behind}D")?;
    }
    out.flush()
}

/// Completes the name before the cursor, or lists those that it can become.
/// Where no name stands before it, Tab indents.
fn complete(line: &mut Vec<char>, at: &mut usize, names: &BTreeSet<String>) -> io::Result<()> {
    let part = |c: &char| c.is_alphanumeric() || *c == '_';
    let from = *at - line[..*at].iter().rev().take_while(|c| part(c)).count();
    let word: String = line[from..*at].iter().collect();
    let more = if word.is_empty() {
        "    ".to_owned()
    } else if from > 0 && line[from - 1] == '.' {
        // What a value has is not known here.
        return Ok(());
    } else {
        let fit: Vec<&String> = names.iter().filter(|n| n.starts_with(&word)).collect();
        let Some(first) = fit.first() else {
            return Ok(());
        };
        let same = fit.iter().fold(first.as_str(), |same, name| {
            let pairs = same.char_indices().zip(name.chars());
            let end = pairs
                .take_while(|((_, one), other)| one == other)
                .last()
                .map_or(0, |((at, one), _)| at + one.len_utf8());
            &same[..end]
        });
        if same == word && fit.len() > 1 {
            let all: Vec<&str> = fit.iter().map(|name| name.as_str()).collect();
            writeln!(io::stdout().lock(), "\n{}", all.join("  "))?;
        }
        same[word.len()..].to_owned()
    };
    for c in more.chars() {
        line.insert(*at, c);
        *at += 1;
    }
    Ok(())
}
