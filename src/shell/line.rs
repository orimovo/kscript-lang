//! The line a person types at a terminal: moving in it, the lines of earlier
//! sessions, and Tab. A pipe is read as before. Windows edits and recalls lines
//! in its console, so this is for the other systems.
use crate::meter::terminal;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

/// The most lines the history keeps.
const KEPT: usize = 1000;

/// The word before the cursor, and what it can become.
pub(super) type Found = (String, Vec<String>);

pub(super) struct Editor {
    history: Vec<String>,
    file: Option<PathBuf>,
}

/// `shell_history` beside what KScript keeps for this person.
fn file() -> Option<PathBuf> {
    let set = std::env::var_os("KSCRIPT_HOME").filter(|home| !home.is_empty());
    let home = set
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(".kscript")))?;
    home.is_absolute().then(|| home.join("shell_history"))
}

/// A plain file that only its owner reads: people type secrets. A link or a
/// pipe in its place is left alone.
fn open(file: &Path, options: &mut fs::OpenOptions) -> io::Result<fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(crate::system::flags::FILE);
    }
    let file = options.open(file)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // One that was there already keeps its own mode otherwise.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(file)
}

fn write(file: &Path, append: bool, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).write(true);
    options.append(append).truncate(!append);
    open(file, &mut options)?.write_all(text.as_bytes())
}

/// The lines of earlier sessions, without what would steer the terminal.
fn load(file: &Path) -> Vec<String> {
    let mut text = String::new();
    let read = open(file, fs::OpenOptions::new().read(true))
        .and_then(|mut file| file.read_to_string(&mut text));
    if read.is_err() {
        return vec![];
    }
    text.lines()
        .map(|line| {
            line.chars()
                .filter(|c| *c == '\t' || !c.is_control())
                .collect()
        })
        .collect()
}

fn byte() -> io::Result<Option<u8>> {
    let mut one = [0];
    Ok((io::stdin().lock().read(&mut one)? == 1).then_some(one[0]))
}

enum Key {
    Text(char),
    Enter,
    Tab,
    Erase,
    Delete,
    Left,
    Right,
    Home,
    End,
    Up,
    Down,
    Clear,
    Finished,
    Other,
}

fn key() -> io::Result<Key> {
    let Some(first) = byte()? else {
        return Ok(Key::Finished);
    };
    Ok(match first {
        b'\r' | b'\n' => Key::Enter,
        b'\t' => Key::Tab,
        8 | 127 => Key::Erase,
        1 => Key::Home,
        4 => Key::Finished,
        5 => Key::End,
        21 => Key::Clear,
        27 => {
            if !matches!(byte()?, Some(b'[' | b'O')) {
                return Ok(Key::Other);
            }
            let mut last = byte()?;
            let mut number = 0u8;
            while let Some(digit @ b'0'..=b';') = last {
                number = digit;
                last = byte()?;
            }
            match (last, number) {
                (Some(b'A'), _) => Key::Up,
                (Some(b'B'), _) => Key::Down,
                (Some(b'C'), _) => Key::Right,
                (Some(b'D'), _) => Key::Left,
                (Some(b'H'), _) | (Some(b'~'), b'1') => Key::Home,
                (Some(b'F'), _) | (Some(b'~'), b'4') => Key::End,
                (Some(b'~'), b'3') => Key::Delete,
                _ => Key::Other,
            }
        }
        0..32 => Key::Other,
        _ => {
            let mut bytes = vec![first];
            for _ in 1..first.leading_ones() {
                bytes.extend(byte()?);
            }
            typed(&bytes)?
        }
    })
}

fn typed(bytes: &[u8]) -> io::Result<Key> {
    match std::str::from_utf8(bytes).map(|text| text.chars().next()) {
        Ok(Some(c)) if c.is_control() => Ok(Key::Other),
        Ok(Some(c)) => Ok(Key::Text(c)),
        // The line is refused, as one from a pipe is.
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// Draws the line again. One that is wider than the terminal shows the part
/// around the cursor.
fn draw(prompt: &str, line: &[char], at: usize) -> io::Result<()> {
    let width = usize::from(terminal::columns().unwrap_or(80));
    let room = width.saturating_sub(prompt.len() + 1).max(1);
    let from = at.saturating_sub(room);
    let shown: String = line[from..].iter().take(room).collect();
    let back = shown.chars().count().saturating_sub(at - from);
    let mut out = io::stdout().lock();
    write!(out, "\r{prompt}{shown}\x1b[K")?;
    if back > 0 {
        write!(out, "\x1b[{back}D")?;
    }
    out.flush()
}

impl Editor {
    /// None where this module does not edit.
    pub(super) fn new() -> Option<Self> {
        if cfg!(windows) || !std::io::IsTerminal::is_terminal(&io::stdout()) {
            return None;
        }
        let file = file();
        let mut history = file.as_deref().map(load).unwrap_or_default();
        if history.len() > 2 * KEPT {
            history.drain(..history.len() - KEPT);
            if let Some(file) = &file {
                let _ = write(file, false, &format!("{}\n", history.join("\n")));
            }
        }
        Some(Self { history, file })
    }

    /// A line that starts with a space is not kept, and neither is one that
    /// repeats the line before it. A history that cannot be written is left.
    fn keep(&mut self, line: &str) {
        if line.trim().is_empty()
            || line.starts_with(' ')
            || self.history.last().is_some_and(|last| last == line)
        {
            return;
        }
        self.history.push(line.to_owned());
        if let Some(file) = &self.file {
            let _ = write(file, true, &format!("{line}\n"));
        }
    }

    /// The next line with its end, or nothing at Ctrl-D.
    pub(super) fn read(
        &mut self,
        prompt: &str,
        complete: &dyn Fn(&str) -> Found,
    ) -> io::Result<Vec<u8>> {
        let _keys = terminal::editing().ok_or(io::ErrorKind::Other)?;
        let mut line: Vec<char> = vec![];
        let mut at = 0;
        // Which earlier line is shown, and what was typed before going back.
        let mut back = self.history.len();
        let mut typed: Vec<char> = vec![];
        loop {
            draw(prompt, &line, at)?;
            match key()? {
                Key::Text(c) => {
                    line.insert(at, c);
                    at += 1;
                }
                Key::Enter => break,
                Key::Erase if at > 0 => {
                    at -= 1;
                    line.remove(at);
                }
                Key::Delete if at < line.len() => {
                    line.remove(at);
                }
                Key::Left => at = at.saturating_sub(1),
                Key::Right => at = line.len().min(at + 1),
                Key::Home => at = 0,
                Key::End => at = line.len(),
                Key::Clear => {
                    line.drain(..at);
                    at = 0;
                }
                Key::Up if back > 0 => {
                    if back == self.history.len() {
                        typed = line.clone();
                    }
                    back -= 1;
                    line = self.history[back].chars().collect();
                    at = line.len();
                }
                Key::Down if back < self.history.len() => {
                    back += 1;
                    line = match self.history.get(back) {
                        Some(earlier) => earlier.chars().collect(),
                        None => typed.clone(),
                    };
                    at = line.len();
                }
                Key::Tab => {
                    let before: String = line[..at].iter().collect();
                    let (word, found) = complete(&before);
                    let shared = shared(&found);
                    if let Some(more) = shared.strip_prefix(&word).filter(|more| !more.is_empty()) {
                        for c in more.chars() {
                            line.insert(at, c);
                            at += 1;
                        }
                    } else if found.len() > 1 {
                        println!("\n{}", found.join("  "));
                    } else if found.is_empty() && before.trim().is_empty() {
                        line.insert(at, '\t');
                        at += 1;
                    }
                }
                Key::Finished if line.is_empty() => return Ok(vec![]),
                _ => {}
            }
        }
        draw(prompt, &line, line.len())?;
        println!();
        let line: String = line.into_iter().collect();
        self.keep(&line);
        Ok(format!("{line}\n").into_bytes())
    }
}

/// What every one of them starts with.
fn shared(found: &[String]) -> String {
    let Some(first) = found.first() else {
        return String::new();
    };
    let mut end = first.len();
    for other in found {
        let same = first.char_indices().zip(other.chars());
        let same = same.take_while(|((_, a), b)| a == b).last();
        end = end.min(same.map_or(0, |((at, a), _)| at + a.len_utf8()));
    }
    first[..end].to_owned()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn history_is_a_private_plain_file() {
        let folder = std::env::temp_dir().join(format!("kscript-line-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("shell_history");
        fs::write(&file, "a\u{1b}b\u{9b}c\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(load(&file), ["abc"]);
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let other = folder.join("other");
        fs::write(&other, "kept\n").unwrap();
        let link = folder.join("link");
        symlink(&other, &link).unwrap();
        assert!(load(&link).is_empty());
        for append in [true, false] {
            assert!(write(&link, append, "x\n").is_err());
        }
        assert_eq!(fs::read_to_string(&other).unwrap(), "kept\n");

        let pipe = folder.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        assert!(load(&pipe).is_empty());
        assert!(write(&pipe, true, "x\n").is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_typed_control_character_is_dropped() {
        assert!(matches!(typed("\u{9b}".as_bytes()), Ok(Key::Other)));
        assert!(matches!(typed("é".as_bytes()), Ok(Key::Text('é'))));
    }
}
