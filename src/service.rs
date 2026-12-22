// One grant, one private child per active server worker. No socket, argv
// secrets, ambient environment or automatic replay of failed operations.
use crate::{
    gc::Shared,
    values::{MAX_BYTES, Val},
};
use std::{
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Instant,
};

type Checked<T> = Result<T, &'static str>;
const IO: &str = "KS_SERVICE";
const LIMIT: &str = "KS_VALUE_LIMIT";
const TIMEOUT: &str = "KS_TIMEOUT";
const MAX_FIELDS: usize = 8192;
/// Sent before the operation of a read. A provider that does not know it
/// finds no operation of this name and refuses, so an old one never runs a
/// read without its own check that nothing is written. It is a request, not a
/// proof: an ordinary call can send the same fields.
const READ: &str = "read";
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}
struct Channel {
    child: Option<Child>,
    permit: Arc<Permit>,
    requests: mpsc::Sender<Vec<u8>>,
    responses: mpsc::Receiver<Vec<u8>>,
}
impl Drop for Channel {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            crate::process::terminate(child, Arc::clone(&self.permit));
        }
    }
}

fn transfer(input: &mut impl Write, output: &mut impl Read, request: &[u8]) -> Option<Vec<u8>> {
    input.write_all(request).ok()?;
    input.flush().ok()?;
    let mut header = [0; 4];
    output.read_exact(&mut header).ok()?;
    let size = u32::from_le_bytes(header) as usize;
    if !(4..=MAX_BYTES).contains(&size) {
        return None;
    }
    let mut response = vec![0; size];
    output.read_exact(&mut response).ok()?;
    Some(response)
}

impl Channel {
    fn start(path: &Path) -> Checked<Self> {
        ACTIVE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 32).then_some(n + 1)
            })
            .map_err(|_| LIMIT)?;
        let permit = Arc::new(Permit);
        let mut child = Command::new(path)
            .current_dir(path.parent().ok_or(IO)?)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| IO)?;
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (requests, rx) = mpsc::channel::<Vec<u8>>();
        let (tx, responses) = mpsc::channel();
        let channel = Self {
            child: Some(child),
            permit: Arc::clone(&permit),
            requests,
            responses,
        };
        // At most one outstanding request. A child that never drains its
        // stdin or stalls midway through a reply cannot block the caller.
        thread::Builder::new()
            .spawn(move || {
                let _permit = permit;
                for request in rx {
                    let Some(response) = transfer(&mut input, &mut output, &request) else {
                        break;
                    };
                    if tx.send(response).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| IO)?;
        Ok(channel)
    }

    fn exchange(&self, request: Vec<u8>, deadline: Instant) -> Checked<Val> {
        let budget = deadline
            .checked_duration_since(Instant::now())
            .ok_or(TIMEOUT)?;
        self.requests.send(request).map_err(|_| IO)?;
        let reply = self
            .responses
            .recv_timeout(budget)
            .map_err(|err| match err {
                mpsc::RecvTimeoutError::Timeout => TIMEOUT,
                mpsc::RecvTimeoutError::Disconnected => IO,
            })?;
        decode(&reply)
    }
}

fn field<'a>(bytes: &mut &'a [u8]) -> Checked<&'a str> {
    let (prefix, rest) = bytes.split_first_chunk::<4>().ok_or(IO)?;
    let (text, tail) = rest
        .split_at_checked(u32::from_le_bytes(*prefix) as usize)
        .ok_or(IO)?;
    *bytes = tail;
    std::str::from_utf8(text).map_err(|_| IO)
}

fn decode(mut bytes: &[u8]) -> Checked<Val> {
    let code = field(&mut bytes)?;
    if code.len() > 64
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || (!code.is_empty() && !bytes.is_empty())
    {
        return Err(IO);
    }
    let mut values = vec![];
    while !bytes.is_empty() {
        if values.len() == MAX_FIELDS {
            return Err(LIMIT);
        }
        values.push(Val::Str(field(&mut bytes)?.into()));
    }
    Ok(Val::Map(Shared::new(std::collections::BTreeMap::from([
        ("ok".into(), Val::Bool(code.is_empty())),
        ("code".into(), Val::Str(code.into())),
        ("values".into(), Val::List(Shared::new(values))),
    ]))))
}

// The provider operations that only read, by exact name. The host cannot tell
// whether SQL text writes: the provider must run a marked query read-only.
fn reads(fields: &[Val]) -> bool {
    let text = |index: usize| match fields.get(index) {
        Some(Val::Str(text)) => &**text,
        _ => "",
    };
    match text(0) {
        "sql.query" => true,
        "http.request" => matches!(text(1), "GET" | "HEAD"),
        _ => false,
    }
}

#[derive(Default)]
pub struct Service(Option<Channel>);
impl Service {
    /// With `read`, only an operation known to read is sent, marked as one.
    pub fn call(&mut self, path: &Path, args: &Val, read: bool, deadline: Instant) -> Checked<Val> {
        let Val::List(fields) = args else {
            return Err("KS_TYPE");
        };
        if fields.is_empty() || fields.len() + usize::from(read) > MAX_FIELDS {
            return Err(LIMIT);
        }
        if read && !reads(fields) {
            return Err("KS_READ_ONLY");
        }
        let mark = read.then(|| Val::Str(READ.into()));
        let mut request = vec![0u8; 4];
        for value in mark.iter().chain(fields.iter()) {
            let Val::Str(s) = value else {
                return Err("KS_TYPE");
            };
            if request.len() + s.len() > MAX_BYTES {
                return Err(LIMIT);
            }
            request.extend_from_slice(&(s.len() as u32).to_le_bytes());
            request.extend_from_slice(s.as_bytes());
        }
        let size = (request.len() - 4) as u32;
        request[..4].copy_from_slice(&size.to_le_bytes());
        if deadline <= Instant::now() {
            return Err(TIMEOUT);
        }
        if self.0.is_none() {
            self.0 = Some(Channel::start(path)?);
        }
        let result = self.0.as_ref().unwrap().exchange(request, deadline);
        if result.is_err() {
            self.0 = None;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn malformed_or_oversized_replies_fail_closed() {
        for bytes in [
            vec![],
            vec![3, 0, 0, 0],
            vec![0xff; 4],
            vec![5, 0, 0, 0, 0, 0, 0, 0],
        ] {
            let mut output = Vec::new();
            assert!(transfer(&mut output, &mut Cursor::new(bytes), b"once").is_none());
            assert_eq!(output, b"once");
        }
        for bytes in [
            vec![0, 0, 0, 0, 1],
            vec![0, 0, 0, 0, 1, 0, 0, 0, 0xff],
            vec![1, 0, 0, 0, b' '],
            vec![1, 0, 0, 0, b'e', 0, 0, 0, 0],
        ] {
            assert!(matches!(decode(&bytes), Err(IO)));
        }
        assert!(matches!(decode(&vec![0; (MAX_FIELDS + 2) * 4]), Err(LIMIT)));
        assert!(decode(&[0; 8]).is_ok());
        assert!(decode(&[1, 0, 0, 0, b'e']).is_ok());
    }

    #[test]
    fn only_listed_operations_are_reads() {
        let fields = |all: &[&str]| {
            all.iter()
                .map(|s| Val::Str((*s).into()))
                .collect::<Vec<_>>()
        };
        for read in [
            &["sql.query", "SELECT 1", "0"][..],
            &["http.request", "GET", "https://a.test"],
            &["http.request", "HEAD", "https://a.test"],
        ] {
            assert!(reads(&fields(read)), "{read:?}");
        }
        for other in [
            &[][..],
            &[""],
            &["read"],
            &["read", "sql.query"],
            &["SQL.QUERY"],
            &[" sql.query"],
            &["sql.query "],
            &["sql.query\0"],
            &["sql.execute"],
            &["sql.transaction"],
            &["sql.migrate"],
            &["http.request"],
            &["http.request", "get"],
            &["http.request", "POST", "GET"],
            &["http.request", "DELETE"],
            &["http.request", "OPTIONS"],
            &["http.jsonString"],
            &["auth.user"],
            &["queue.claim"],
        ] {
            assert!(!reads(&fields(other)), "{other:?}");
        }
        assert!(!reads(&[Val::Null, Val::Str("sql.query".into())]));
    }

    // Nothing starts: the path does not exist, so an attempt would be KS_SERVICE.
    #[test]
    fn an_operation_that_is_not_a_read_never_reaches_the_provider() {
        let mut service = Service::default();
        let mut call = |field: Val, read| {
            let args = Val::List(Shared::new(vec![field]));
            let deadline = Instant::now() + std::time::Duration::from_secs(30);
            service.call(Path::new("/missing/provider"), &args, read, deadline)
        };
        let text = |s: &str| Val::Str(s.into());
        assert!(matches!(
            call(text("sql.execute"), true),
            Err("KS_READ_ONLY")
        ));
        assert!(matches!(call(Val::Null, true), Err("KS_READ_ONLY")));
        assert!(matches!(call(text("sql.query"), true), Err(IO)));
        assert!(matches!(call(text("sql.execute"), false), Err(IO)));
    }

    #[cfg(unix)]
    #[test]
    fn timeout_discards_channel_without_replay() {
        use std::{fs, os::unix::fs::PermissionsExt, time::Duration};
        let root = std::env::temp_dir().join(format!("service-timeout-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let provider = root.join("provider");
        let log = root.join("starts");
        fs::write(
            &provider,
            r#"#!/bin/sh
if [ ! -e starts ]; then
    echo first > starts
    printf '\004\000\000\000\000\000\000\000'
    read -r ignored
else
    echo next >> starts
    printf '\004\000\000\000\000\000\000\000'
    read -r ignored
fi
"#,
        )
        .unwrap();
        fs::set_permissions(&provider, fs::Permissions::from_mode(0o700)).unwrap();
        let mut service = Service::default();
        let args = Val::List(Shared::new(vec![Val::Str("check".into())]));
        // Only the unanswered call has a short deadline. Answering once first
        // proves the child is running, so process startup cannot race it.
        let patient = || Instant::now() + Duration::from_secs(30);
        assert!(service.call(&provider, &args, false, patient()).is_ok());
        let start = Instant::now();
        assert!(matches!(
            service.call(&provider, &args, false, start + Duration::from_millis(500)),
            Err(TIMEOUT)
        ));
        assert!(start.elapsed() < Duration::from_secs(3));
        assert!(service.0.is_none());
        assert_eq!(fs::read_to_string(&log).unwrap(), "first\n");
        assert!(service.call(&provider, &args, false, patient()).is_ok());
        assert_eq!(fs::read_to_string(&log).unwrap(), "first\nnext\n");
        fs::remove_dir_all(root).unwrap();
    }
}
