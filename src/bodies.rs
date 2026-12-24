//! The body of the request that runs, as bytes: the parts of a posted form, a
//! range of one as a value or as a new file, and a body too large for a value,
//! which waits in a file that has no name. A part is known by its number, so a
//! program cannot ask for a range that the host did not find itself.
use crate::{
    system::{Checked, check, fill, send},
    values::MAX_BYTES,
};
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom},
    net::TcpStream,
    path::Path,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// The largest body that waits in a file.
pub const LARGEST: u64 = 1 << 30;
/// The parts of one form, the head of each, and all of their heads together,
/// which stay in memory and which the program reads.
const PARTS: usize = 256;
const HEAD: usize = 8 * 1024;
const HEADS: usize = 64 * 1024;
const CHUNK: usize = 64 * 1024;
/// A client that sends nothing for this long, or keeps below this rate, is
/// not waited for.
const STALLED: Duration = Duration::from_secs(5);
const RATE: u64 = 16 * 1024;
const IO: &str = "KS_IO";
const LIMIT: &str = "KS_VALUE_LIMIT";

/// One part of a form: its head, where its contents are, and whether they are
/// UTF-8 text without a zero byte.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub head: String,
    from: u64,
    pub size: u64,
    pub text: bool,
}

/// A whole body in a file, with its parts. Without any it is not a form.
pub struct Spool {
    file: fs::File,
    parts: Option<Vec<Part>>,
    place: Option<Arc<()>>,
}

impl Spool {
    /// Keeps a place for as long as the file is there.
    pub fn holds(&mut self, place: Arc<()>) {
        self.place = Some(place);
    }
}

enum Data {
    Memory(Rc<[u8]>),
    File(fs::File),
}

pub struct Body {
    data: Data,
    parts: Option<Vec<Part>>,
    _place: Option<Arc<()>>,
}

impl From<Rc<[u8]>> for Body {
    fn from(bytes: Rc<[u8]>) -> Self {
        Body {
            data: Data::Memory(bytes),
            parts: None,
            _place: None,
        }
    }
}

impl From<Spool> for Body {
    fn from(spool: Spool) -> Self {
        Body {
            data: Data::File(spool.file),
            parts: spool.parts,
            _place: spool.place,
        }
    }
}

impl Body {
    /// Whether it was read into a file.
    pub fn waited(&self) -> bool {
        matches!(self.data, Data::File(_))
    }

    /// The parts between this boundary, or nothing when it is not a form.
    pub fn parts(&mut self, boundary: &str) -> Checked<Option<&[Part]>> {
        if let Data::Memory(bytes) = &self.data {
            self.parts = split(&**bytes, boundary)?;
        }
        Ok(self.parts.as_deref())
    }

    fn part(&self, part: i64) -> Checked<&Part> {
        let index = usize::try_from(part).map_err(|_| LIMIT)?;
        self.parts
            .as_ref()
            .and_then(|parts| parts.get(index))
            .ok_or(LIMIT)
    }

    /// At most `length` bytes of a part.
    pub fn bytes(
        &mut self,
        part: i64,
        from: i64,
        length: i64,
        deadline: Instant,
    ) -> Checked<Rc<[u8]>> {
        let part = self.part(part)?;
        let from = u64::try_from(from).map_err(|_| LIMIT)?.min(part.size);
        let length = u64::try_from(length)
            .map_err(|_| LIMIT)?
            .min(part.size - from);
        if length > MAX_BYTES as u64 {
            return Err(LIMIT);
        }
        let (at, length) = (part.from + from, length as usize);
        match &mut self.data {
            Data::Memory(bytes) => Ok(bytes[at as usize..at as usize + length].into()),
            Data::File(file) => {
                file.seek(SeekFrom::Start(at)).map_err(|_| IO)?;
                let bytes = fill(file, length, deadline)?;
                (bytes.len() == length).then(|| bytes.into()).ok_or(IO)
            }
        }
    }

    /// Copies a part into a file that is there already and empty.
    pub fn copy(&mut self, part: i64, output: &fs::File, deadline: Instant) -> Checked<()> {
        let part = self.part(part)?;
        let (at, size) = (part.from, part.size);
        match &mut self.data {
            Data::Memory(bytes) => {
                send(output, &bytes[at as usize..(at + size) as usize], deadline)
            }
            Data::File(file) => {
                file.seek(SeekFrom::Start(at)).map_err(|_| IO)?;
                let mut left = size;
                while left > 0 {
                    let bytes = fill(&mut *file, left.min(CHUNK as u64) as usize, deadline)?;
                    if bytes.is_empty() {
                        return Err(IO);
                    }
                    send(output, &bytes, deadline)?;
                    left -= bytes.len() as u64;
                }
                Ok(())
            }
        }
    }
}

/// A file below this folder that no other program finds and that is gone when
/// it closes, however this process ends.
pub fn nameless(root: &Path) -> Checked<fs::File> {
    let path = root.join(crate::system::temporary());
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    // FILE_FLAG_DELETE_ON_CLOSE, and nobody else opens it meanwhile.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0400_0000).share_mode(0);
    }
    let file = options.open(&path).map_err(|_| IO)?;
    #[cfg(unix)]
    fs::remove_file(&path).map_err(|_| "KS_CLEANUP")?;
    Ok(file)
}

/// A body on its way into a file. `boundary` is what its parts are between.
pub struct Incoming {
    pub file: fs::File,
    pub size: u64,
    pub boundary: String,
    /// What came with the head.
    pub begun: Vec<u8>,
}

impl Incoming {
    /// Reads all of it. No worker waits here: a client may take minutes.
    pub fn receive(mut self, stream: &TcpStream) -> Checked<Spool> {
        stream.set_nonblocking(false).map_err(|_| IO)?;
        stream.set_read_timeout(Some(STALLED)).map_err(|_| IO)?;
        let started = Instant::now();
        let mut left = self.begin()?;
        let mut chunk = vec![0; CHUNK];
        while left > 0 {
            let room = left.min(CHUNK as u64) as usize;
            match (&mut &*stream).read(&mut chunk[..room]) {
                Ok(0) => return Err("KS_STREAM"),
                Ok(count) => {
                    io::Write::write_all(&mut self.file, &chunk[..count]).map_err(|_| IO)?;
                    left -= count as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err("KS_TIMEOUT");
                }
                Err(_) => return Err("KS_STREAM"),
            }
            let worth = Duration::from_secs((self.size - left) / RATE);
            if started.elapsed() > STALLED + worth {
                return Err("KS_TIMEOUT");
            }
        }
        self.end()
    }

    /// The same for a program that answers one request, within its time.
    pub fn wait(mut self, stream: &TcpStream, deadline: Instant) -> Checked<Spool> {
        let mut left = self.begin()?;
        while left > 0 {
            let input = crate::system::TimedSocket(stream, deadline);
            let bytes = fill(input, left.min(CHUNK as u64) as usize, deadline)?;
            if bytes.is_empty() {
                return Err("KS_STREAM");
            }
            send(&self.file, &bytes, deadline)?;
            left -= bytes.len() as u64;
        }
        let whole = self.end()?;
        check(deadline)?;
        Ok(whole)
    }

    /// Keeps what came with the head, and never more than the head announced.
    fn begin(&mut self) -> Checked<u64> {
        let mut begun = std::mem::take(&mut self.begun);
        begun.truncate(usize::try_from(self.size).unwrap_or(usize::MAX));
        io::Write::write_all(&mut self.file, &begun).map_err(|_| IO)?;
        Ok(self.size - begun.len() as u64)
    }

    fn end(mut self) -> Checked<Spool> {
        self.file.seek(SeekFrom::Start(0)).map_err(|_| IO)?;
        let parts = split(&self.file, &self.boundary)?;
        Ok(Spool {
            file: self.file,
            parts,
            place: None,
        })
    }
}

/// Input that is looked at before it is taken.
struct Window<R> {
    input: R,
    held: Vec<u8>,
    /// Where `held` begins in the input.
    at: u64,
}

impl<R: Read> Window<R> {
    /// Holds at least `size` bytes, unless the input ends before.
    fn need(&mut self, size: usize) -> Checked<()> {
        while self.held.len() < size {
            let old = self.held.len();
            self.held.resize(size + CHUNK, 0);
            let read = self.input.read(&mut self.held[old..]);
            self.held.truncate(old + *read.as_ref().unwrap_or(&0));
            match read {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(IO),
            }
        }
        Ok(())
    }

    fn take(&mut self, size: usize) {
        self.held.drain(..size);
        self.at += size as u64;
    }

    /// Takes these bytes when they come next.
    fn follows(&mut self, wanted: &[u8]) -> Checked<bool> {
        self.need(wanted.len())?;
        let found = self.held.starts_with(wanted);
        if found {
            self.take(wanted.len());
        }
        Ok(found)
    }
}

/// Whether bytes that come in pieces are UTF-8 without a zero byte.
struct Text {
    valid: bool,
    tail: Vec<u8>,
}

impl Text {
    fn add(&mut self, bytes: &[u8]) {
        if !self.valid {
            return;
        }
        self.tail.extend_from_slice(bytes);
        let whole = match std::str::from_utf8(&self.tail) {
            Ok(_) => self.tail.len(),
            // The rest of the last character is still to come.
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => {
                self.valid = false;
                return;
            }
        };
        self.valid = !self.tail[..whole].contains(&0);
        self.tail.drain(..whole);
    }
}

fn position(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(next) = bytes[from..].iter().position(|b| *b == wanted[0]) {
        let at = from + next;
        if bytes[at..].starts_with(wanted) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// The parts of a form as RFC 7578 writes it, with nothing before the first
/// boundary or after the last.
fn split(input: impl Read, boundary: &str) -> Checked<Option<Vec<Part>>> {
    let mut input = Window {
        input,
        held: Vec::new(),
        at: 0,
    };
    let mark = format!("\r\n--{boundary}").into_bytes();
    if boundary.is_empty() || !input.follows(&mark[2..])? {
        return Ok(None);
    }
    let mut parts = Vec::new();
    let mut heads = 0;
    loop {
        if input.follows(b"--")? {
            input.follows(b"\r\n")?;
            input.need(1)?;
            return Ok(input.held.is_empty().then_some(parts));
        }
        if !input.follows(b"\r\n")? || parts.len() == PARTS {
            return Ok(None);
        }
        input.need(HEAD)?;
        let near = &input.held[..input.held.len().min(HEAD)];
        let end = position(near, b"\r\n\r\n").filter(|end| *end > 0);
        let Some(Ok(head)) = end.map(|end| String::from_utf8(near[..end].to_vec())) else {
            return Ok(None);
        };
        heads += head.len();
        if heads > HEADS {
            return Ok(None);
        }
        input.take(head.len() + 4);
        let from = input.at;
        let mut text = Text {
            valid: true,
            tail: Vec::new(),
        };
        loop {
            if let Some(end) = position(&input.held, &mark) {
                text.add(&input.held[..end]);
                input.take(end);
                break;
            }
            // The start of a boundary can be in the last bytes that are here.
            let sure = input.held.len().saturating_sub(mark.len() - 1);
            text.add(&input.held[..sure]);
            input.take(sure);
            let had = input.held.len();
            input.need(had + 1)?;
            if input.held.len() == had {
                return Ok(None);
            }
        }
        parts.push(Part {
            head,
            from,
            size: input.at - from,
            text: text.valid && text.tail.is_empty(),
        });
        input.take(mark.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (head, contents) in parts {
            body.extend_from_slice(b"--x7\r\n");
            body.extend_from_slice(head.as_bytes());
            body.extend_from_slice(b"\r\n\r\n");
            body.extend_from_slice(contents);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(b"--x7--\r\n");
        body
    }

    /// One byte at a time, so every split of every mark is tried.
    struct Slow<'a>(&'a [u8]);

    impl Read for Slow<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let size = self.0.len().min(1);
            buf[..size].copy_from_slice(&self.0[..size]);
            self.0 = &self.0[size..];
            Ok(size)
        }
    }

    #[test]
    fn a_form_is_split_the_same_however_its_bytes_arrive() {
        let tricky = b"\r\n--x\r\n--x\r--x7\r\n-\0\xff";
        let word = "h\u{e9}".as_bytes();
        let body = form(&[("a: 1", word), ("b: 2", tricky), ("c: 3", b"")]);
        let parts = split(&body[..], "x7").unwrap().unwrap();
        assert_eq!(split(Slow(&body), "x7").unwrap().unwrap(), parts);
        let seen: Vec<_> = parts
            .iter()
            .map(|p| {
                let from = p.from as usize;
                (&*p.head, &body[from..from + p.size as usize], p.text)
            })
            .collect();
        let expected: Vec<(&str, &[u8], bool)> = vec![
            ("a: 1", word, true),
            ("b: 2", tricky, false),
            ("c: 3", b"", true),
        ];
        assert_eq!(seen, expected);
        assert_eq!(split(&b"--x7--"[..], "x7").unwrap(), Some(vec![]));
    }

    #[test]
    fn what_is_not_a_whole_form_has_no_parts() {
        let whole = form(&[("a: 1", b"one"), ("b: 2", b"two")]);
        for end in 0..whole.len() - 2 {
            assert_eq!(split(&whole[..end], "x7").unwrap(), None, "{end}");
        }
        let long = "a".repeat(HEAD);
        let many = vec![("a: 1", &b"x"[..]); PARTS + 1];
        let full = "a".repeat(HEAD - 4);
        let heads = vec![(&*full, &b"x"[..]); HEADS / HEAD + 1];
        for body in [
            [&whole[..], b"more"].concat(),
            [b"before", &whole[..]].concat(),
            b"--x7\r\n\r\n\r\nno head\r\n--x7--\r\n".to_vec(),
            b"--x7 \r\na: 1\r\n\r\nx\r\n--x7--\r\n".to_vec(),
            form(&[(&long, b"x")]),
            form(&many),
            form(&heads),
        ] {
            assert_eq!(split(&body[..], "x7").unwrap(), None);
        }
        assert_eq!(split(&whole[..], "").unwrap(), None);
        assert!(split(&form(&many[1..])[..], "x7").unwrap().is_some());
        assert!(split(&form(&heads[1..])[..], "x7").unwrap().is_some());
    }

    #[test]
    fn a_part_is_read_from_memory_and_from_a_file_alike() {
        let big = [&b"\xff"[..], &vec![b'z'; 3 * CHUNK]].concat();
        let body = form(&[("a: 1", b"one"), ("b: 2", &big)]);
        let until = Instant::now() + Duration::from_secs(30);
        let folder = std::env::temp_dir().canonicalize().unwrap();
        let waited = Incoming {
            file: nameless(&folder).unwrap(),
            size: body.len() as u64,
            boundary: "x7".into(),
            begun: [&body[..], b"never announced"].concat(),
        };
        let nobody = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let stream = TcpStream::connect(nobody.local_addr().unwrap()).unwrap();
        let waited = Body::from(waited.wait(&stream, until).unwrap());
        let here = Body::from(Rc::<[u8]>::from(body));
        assert!(waited.waited() && !here.waited());
        for mut body in [here, waited] {
            assert_eq!(body.parts("x7").unwrap().unwrap().len(), 2);
            assert_eq!(&*body.bytes(0, 0, 99, until).unwrap(), b"one");
            assert_eq!(&*body.bytes(0, 1, 1, until).unwrap(), b"n");
            assert_eq!(&*body.bytes(0, 9, 1, until).unwrap(), b"");
            assert_eq!(body.bytes(1, 0, i64::MAX, until).unwrap().len(), big.len());
            for (part, from, length) in [(2, 0, 1), (-1, 0, 1), (0, -1, 1), (0, 0, -1)] {
                assert_eq!(body.bytes(part, from, length, until), Err(LIMIT));
            }
            let mut output = nameless(&folder).unwrap();
            body.copy(1, &output, until).unwrap();
            output.seek(SeekFrom::Start(0)).unwrap();
            let mut copied = Vec::new();
            output.read_to_end(&mut copied).unwrap();
            assert!(copied == big);
        }
    }

    #[test]
    fn a_waiting_body_leaves_no_file() {
        let folder = std::env::temp_dir().join(format!("ks-nameless-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let mut file = nameless(&folder).unwrap();
        io::Write::write_all(&mut file, b"x").unwrap();
        #[cfg(unix)]
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        drop(file);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir(&folder).unwrap();
    }
}
