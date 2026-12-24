// One grant, one private child per active server worker. No socket, argv
// secrets, ambient environment or automatic replay of failed operations.
use crate::{
    system::Reply,
    values::{MAX_BYTES, Val},
};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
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
/// Before the mark, if the provider lists it: an id and the time left, so that
/// the read can be stopped without stopping the provider.
const WITHIN: &str = "within";
/// Before `sql.begin`: this host sends `done` when the run or request ends,
/// however it ends. A provider begins no transaction without it.
const HELD: &str = "held";
/// Time to acknowledge a cancel, past the deadline. Then the provider goes.
const GRACE: Duration = Duration::from_millis(500);
/// How often a helper thread looks for a stop while it waits for a reply.
const POLL: Duration = Duration::from_millis(5);
/// Provider processes at once, one for each worker and what is over.
const MAX_ACTIVE: usize = 32;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// Those of helper threads, counted in `ACTIVE` too.
static HELPING: AtomicUsize = AtomicUsize::new(0);
/// Whether it belongs to a helper thread.
struct Permit(bool);
impl Permit {
    /// A helper leaves a place for every worker, so reading ahead never takes
    /// the process a worker still has to start.
    fn take(helper: Option<usize>) -> Checked<Self> {
        let add = |count: &AtomicUsize, limit: usize| {
            count
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < limit).then_some(n + 1)
                })
                .is_ok()
        };
        if let Some(workers) = helper
            && !add(&HELPING, MAX_ACTIVE.saturating_sub(workers))
        {
            return Err(LIMIT);
        }
        if !add(&ACTIVE, MAX_ACTIVE) {
            if helper.is_some() {
                HELPING.fetch_sub(1, Ordering::Relaxed);
            }
            return Err(LIMIT);
        }
        Ok(Permit(helper.is_some()))
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
        if self.0 {
            HELPING.fetch_sub(1, Ordering::Relaxed);
        }
    }
}
struct Channel {
    child: Option<Child>,
    permit: Arc<Permit>,
    requests: mpsc::Sender<Vec<u8>>,
    responses: mpsc::Receiver<Vec<u8>>,
    /// Whether the provider can stop a read. Asked before its first one.
    stops: Option<bool>,
    /// The last read. A cancel names it, so a late one matches no other.
    id: u64,
    /// The run began a transaction, so the provider is told when it ends.
    held: bool,
}
impl Drop for Channel {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            crate::process::terminate(child, Arc::clone(&self.permit));
        }
    }
}

fn receive(output: &mut impl Read) -> Option<Vec<u8>> {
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
    fn start(path: &Path, helper: Option<usize>) -> Checked<Self> {
        let permit = Arc::new(Permit::take(helper)?);
        let mut command = Command::new(path);
        command
            .current_dir(path.parent().ok_or(IO)?)
            .env_clear()
            .envs([crate::system::FRAMES])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = crate::process::start(&mut command).map_err(|_| IO)?;
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (requests, rx) = mpsc::channel::<Vec<u8>>();
        let (sent, expected) = mpsc::channel();
        let (tx, responses) = mpsc::channel();
        let channel = Self {
            child: Some(child),
            permit: Arc::clone(&permit),
            requests,
            responses,
            stops: None,
            id: 0,
            held: false,
        };
        // At most one outstanding request, and a cancel behind it. A child
        // that never drains its stdin or stalls midway through a reply cannot
        // block the caller.
        let held = Arc::clone(&permit);
        thread::Builder::new()
            .spawn(move || {
                let _permit = held;
                for request in rx {
                    if input
                        .write_all(&request)
                        .and_then(|()| input.flush())
                        .is_err()
                        || sent.send(()).is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|_| IO)?;
        // One reply is read for each frame sent, never one more.
        thread::Builder::new()
            .spawn(move || {
                let _permit = permit;
                for () in expected {
                    let Some(response) = receive(&mut output) else {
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

    fn ended(&mut self) -> bool {
        let state = self.child.as_mut().map(Child::try_wait);
        !matches!(state, Some(Ok(None)))
    }

    // The writing thread frees it.
    fn send(&self, request: Vec<u8>) -> Checked<()> {
        crate::memory::sent(request.capacity());
        self.requests.send(request).map_err(|_| IO)
    }

    fn exchange(&self, request: Vec<u8>, deadline: Instant) -> Checked<Reply> {
        if deadline <= Instant::now() {
            return Err(TIMEOUT);
        }
        self.send(request)?;
        self.reply(deadline)
    }

    fn reply(&self, deadline: Instant) -> Checked<Reply> {
        let budget = deadline.saturating_duration_since(Instant::now());
        let reply = self
            .responses
            .recv_timeout(budget)
            .map_err(|err| match err {
                mpsc::RecvTimeoutError::Timeout => TIMEOUT,
                mpsc::RecvTimeoutError::Disconnected => IO,
            })?;
        // The reading thread made it.
        crate::memory::received(reply.capacity());
        decode(&reply)
    }

    /// As `reply`. A helper thread that is told to stop gives up early, which
    /// its caller handles as a deadline.
    fn answer(&self, deadline: Instant) -> Checked<Reply> {
        if !crate::ahead::helping() {
            return self.reply(deadline);
        }
        loop {
            if crate::ahead::stopped() {
                return Err(TIMEOUT);
            }
            let next = deadline.min(Instant::now() + POLL);
            match self.reply(next) {
                Err(TIMEOUT) if next < deadline => {}
                other => return other,
            }
        }
    }

    /// Learns whether the provider can stop a read. An older one knows no
    /// such operation and says so.
    fn features(&mut self, deadline: Instant) -> Checked<()> {
        if self.stops.is_none() {
            self.send(frame(&["features"], &[])?)?;
            self.stops = Some(lists(&self.answer(deadline)?, WITHIN));
        }
        Ok(())
    }

    /// Sends a read once. The error is final: nothing is sent again. The flag
    /// says whether the provider is still in step and can be kept.
    fn read(&mut self, fields: &[u8], deadline: Instant) -> Result<Reply, (&'static str, bool)> {
        let lost = |code| (code, false);
        self.features(deadline).map_err(lost)?;
        if self.stops != Some(true) {
            let request = frame(&[READ], fields).map_err(lost)?;
            if deadline <= Instant::now() {
                return Err(lost(TIMEOUT));
            }
            self.send(request).map_err(lost)?;
            return self.answer(deadline).map_err(lost);
        }
        // Rounded up: the provider must not end a read the host still awaits.
        let left = deadline.saturating_duration_since(Instant::now());
        let left = (left.as_millis() + 1).to_string();
        self.id += 1;
        let id = self.id.to_string();
        // Nothing was sent, so the provider is still in step.
        let request = frame(&[WITHIN, &id, &left, READ], fields).map_err(|code| (code, true))?;
        if deadline <= Instant::now() {
            return Err((TIMEOUT, true));
        }
        self.send(request).map_err(lost)?;
        match self.answer(deadline) {
            Err(TIMEOUT) => Err((TIMEOUT, self.cancel(&id))),
            other => other.map_err(lost),
        }
    }

    /// True once both the read and the cancel are answered, whatever they say.
    fn cancel(&self, id: &str) -> bool {
        let until = Instant::now() + GRACE;
        frame(&["cancel", id], &[])
            .and_then(|request| self.exchange(request, until))
            .and_then(|_| self.reply(until))
            .is_ok()
    }
}

/// The size, the leading fields and then fields already encoded.
fn frame(first: &[&str], fields: &[u8]) -> Checked<Vec<u8>> {
    let mut request = vec![0; 4];
    for text in first {
        put(&mut request, text);
    }
    request.extend_from_slice(fields);
    let size = request.len() - 4;
    if size > MAX_BYTES {
        return Err(LIMIT);
    }
    request[..4].copy_from_slice(&(size as u32).to_le_bytes());
    Ok(request)
}

fn put(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}

fn lists(reply: &Reply, feature: &str) -> bool {
    matches!(reply, Reply::Provider(_, values) if values.iter().any(|value| value == feature))
}

fn field<'a>(bytes: &mut &'a [u8]) -> Checked<&'a str> {
    let (prefix, rest) = bytes.split_first_chunk::<4>().ok_or(IO)?;
    let (text, tail) = rest
        .split_at_checked(u32::from_le_bytes(*prefix) as usize)
        .ok_or(IO)?;
    *bytes = tail;
    std::str::from_utf8(text).map_err(|_| IO)
}

fn decode(mut bytes: &[u8]) -> Checked<Reply> {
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
        values.push(field(&mut bytes)?.to_owned());
    }
    Ok(Reply::Provider(code.to_owned(), values))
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

fn operation(fields: &[Val]) -> &str {
    match fields.first() {
        Some(Val::Str(text)) => text,
        _ => "",
    }
}

#[derive(Default)]
pub struct Service {
    channel: Option<Channel>,
    /// For a helper thread: the workers of the process, and the provider the
    /// channel leads to.
    helper: Option<(usize, PathBuf)>,
}
impl Service {
    pub fn help(&mut self, workers: usize) {
        let path = self.helper.take().map(|(_, path)| path);
        self.helper = Some((workers, path.unwrap_or_default()));
    }

    /// The run or request is over. What it left open must not become part of
    /// the next one, so a provider that does not answer goes.
    pub fn done(&mut self) {
        let Some(channel) = self.channel.as_mut().filter(|channel| channel.held) else {
            return;
        };
        channel.held = false;
        let told = frame(&["done"], &[])
            .and_then(|request| channel.exchange(request, Instant::now() + GRACE));
        if told.is_err() {
            self.channel = None;
        }
    }

    /// Whether a helper thread has a provider that answers. Asked before it
    /// claims a read, so one that cannot start is never the block's answer.
    /// What is not a read starts nothing: `call` refuses it.
    pub fn ready(&mut self, path: &Path, args: &[Val], deadline: Instant) -> bool {
        if !matches!(args, [Val::List(fields)] if reads(fields)) {
            return true;
        }
        let Some((workers, open)) = &mut self.helper else {
            return true;
        };
        if open != path {
            self.channel = None;
            *open = path.to_owned();
        }
        // It may have ended since the last block.
        if self.channel.as_mut().is_some_and(Channel::ended) {
            self.channel = None;
        }
        if self.channel.is_none() {
            self.channel = Channel::start(path, Some(*workers)).ok();
        }
        let answers = self
            .channel
            .as_mut()
            .is_some_and(|channel| channel.features(deadline).is_ok());
        if !answers {
            self.channel = None;
        }
        answers
    }

    /// With `read`, only an operation known to read is sent, marked as one.
    pub fn call(
        &mut self,
        path: &Path,
        args: &Val,
        read: bool,
        deadline: Instant,
    ) -> Checked<Reply> {
        let Val::List(fields) = args else {
            return Err("KS_TYPE");
        };
        let begins = matches!(operation(fields), "sql.begin" | HELD);
        // The provider counts the fields in front of a read too.
        let first = if read { 4 } else { usize::from(begins) };
        if fields.is_empty() || fields.len() + first > MAX_FIELDS {
            return Err(LIMIT);
        }
        if read && !reads(fields) {
            return Err("KS_READ_ONLY");
        }
        let mut encoded = Vec::new();
        for value in fields.iter() {
            let Val::Str(s) = value else {
                return Err("KS_TYPE");
            };
            if encoded.len() + 4 + s.len() > MAX_BYTES {
                return Err(LIMIT);
            }
            put(&mut encoded, s);
        }
        if deadline <= Instant::now() {
            return Err(TIMEOUT);
        }
        if self.channel.is_none() {
            let helper = self.helper.as_ref().map(|(workers, _)| *workers);
            self.channel = Some(Channel::start(path, helper)?);
        }
        let channel = self.channel.as_mut().unwrap();
        let result = if read {
            channel.read(&encoded, deadline)
        } else {
            let mark: &[&str] = if begins { &[HELD] } else { &[] };
            channel.held |= begins;
            frame(mark, &encoded)
                .and_then(|request| channel.exchange(request, deadline))
                .map_err(|code| (code, false))
        };
        result.map_err(|(code, keep)| {
            if !keep {
                self.channel = None;
            }
            code
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::Shared;
    use std::io::Cursor;

    #[test]
    fn malformed_or_oversized_replies_fail_closed() {
        for bytes in [
            vec![],
            vec![3, 0, 0, 0],
            vec![0xff; 4],
            vec![5, 0, 0, 0, 0, 0, 0, 0],
        ] {
            assert!(receive(&mut Cursor::new(bytes)).is_none());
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
            let deadline = Instant::now() + Duration::from_secs(30);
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

    /// Keeps the frames it gets. Never answers a field `slow` before a cancel,
    /// and then as `MODE` says.
    #[cfg(unix)]
    const STOPPABLE: &str = r#"#!/bin/sh
echo start >> starts
empty() { printf '\004\000\000\000\000\000\000\000'; }
failed() { printf '\015\000\000\000\011\000\000\000cancelled'; }
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" of=last 2>/dev/null
    cat last >> frames
    case "$(tr -d '\000-\037' < last)" in
    features)
        if [ MODE = old ]; then
            printf '\015\000\000\000\011\000\000\000operation'
        else
            printf '\016\000\000\000\000\000\000\000\006\000\000\000within'
        fi ;;
    cancel*)
        case MODE in
        both) failed; empty ;;
        one) failed ;;
        broken) failed; printf '\001\000\000\000x' ;;
        esac ;;
    *slow*) ;;
    done) [ -e silent ] || empty ;;
    *) empty ;;
    esac
done
"#;

    #[cfg(unix)]
    struct Stoppable(std::path::PathBuf);
    #[cfg(unix)]
    impl Drop for Stoppable {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[cfg(unix)]
    impl Stoppable {
        fn new(mode: &str) -> Self {
            use std::{fs, os::unix::fs::PermissionsExt};
            let name = format!("service-stop-{mode}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            fs::create_dir(&root).unwrap();
            let path = root.join("provider");
            fs::write(&path, STOPPABLE.replace("MODE", mode)).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            Self(root)
        }

        fn read(&self, service: &mut Service, text: &str, budget: Duration) -> Checked<Reply> {
            let fields = ["sql.query", text].map(|s| Val::Str(s.into()));
            let args = Val::List(Shared::new(fields.to_vec()));
            let deadline = Instant::now() + budget;
            service.call(&self.0.join("provider"), &args, true, deadline)
        }

        fn starts(&self) -> usize {
            let starts = std::fs::read_to_string(self.0.join("starts")).unwrap();
            starts.lines().count()
        }

        /// The fields of every frame, with the time left out.
        fn frames(&self) -> Vec<String> {
            let bytes = std::fs::read(self.0.join("frames")).unwrap();
            let (mut rest, mut all) = (&bytes[..], vec![]);
            while !rest.is_empty() {
                all.push(field(&mut rest).unwrap().to_owned());
            }
            for index in 0..all.len() {
                if all[index] == WITHIN {
                    let left: u64 = all[index + 2].parse().unwrap();
                    assert!((1..=30_001).contains(&left), "{left}");
                    all[index + 2] = "ms".into();
                }
            }
            all
        }
    }

    #[cfg(unix)]
    const PATIENT: Duration = Duration::from_secs(30);
    #[cfg(unix)]
    const SHORT: Duration = Duration::from_millis(500);

    #[cfg(unix)]
    #[test]
    fn a_stopped_read_keeps_the_provider_and_is_not_sent_again() {
        let provider = Stoppable::new("both");
        let mut service = Service::default();
        assert!(provider.read(&mut service, "fast", PATIENT).is_ok());
        let slow = provider.read(&mut service, "slow", SHORT);
        assert!(matches!(slow, Err(TIMEOUT)));
        assert!(service.channel.is_some());
        // The answers to the stopped read are not taken for this one's.
        assert!(matches!(
            provider.read(&mut service, "after", PATIENT),
            Ok(Reply::Provider(code, _)) if code.is_empty()
        ));
        assert_eq!(provider.starts(), 1);
        assert_eq!(
            provider.frames().join(" "),
            "features within 1 ms read sql.query fast within 2 ms read sql.query slow \
             cancel 2 within 3 ms read sql.query after"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_run_that_began_a_transaction_says_when_it_is_over() {
        let provider = Stoppable::new("held");
        let mut service = Service::default();
        let write = |service: &mut Service, fields: &[&str]| {
            let fields = fields.iter().map(|s| Val::Str((*s).into())).collect();
            let args = Val::List(Shared::new(fields));
            let path = provider.0.join("provider");
            service.call(&path, &args, false, Instant::now() + PATIENT)
        };
        // Nothing to end, and nothing starts for it.
        service.done();
        assert!(service.channel.is_none());
        assert!(write(&mut service, &["sql.execute", "one"]).is_ok());
        service.done();
        assert!(write(&mut service, &["sql.begin", "5000"]).is_ok());
        assert!(write(&mut service, &["sql.execute", "two"]).is_ok());
        service.done();
        service.done();
        // The mark is the host's own word.
        assert!(write(&mut service, &["held", "sql.begin"]).is_ok());
        service.done();
        assert_eq!(
            provider.frames().join(" "),
            "sql.execute one held sql.begin 5000 sql.execute two done held held sql.begin done"
        );
        assert_eq!(provider.starts(), 1);
        // One that does not answer is stopped, and its transaction with it.
        assert!(write(&mut service, &["sql.begin", "5000"]).is_ok());
        std::fs::write(provider.0.join("silent"), "").unwrap();
        service.done();
        assert!(service.channel.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn an_unacknowledged_cancel_stops_the_provider() {
        for mode in ["none", "one", "broken"] {
            let provider = Stoppable::new(mode);
            let mut service = Service::default();
            assert!(provider.read(&mut service, "fast", PATIENT).is_ok());
            let start = Instant::now();
            let slow = provider.read(&mut service, "slow", SHORT);
            assert!(matches!(slow, Err(TIMEOUT)), "{mode}");
            assert!(start.elapsed() < SHORT + GRACE + Duration::from_secs(2));
            assert!(service.channel.is_none(), "{mode}");
            assert!(provider.read(&mut service, "after", PATIENT).is_ok());
            assert_eq!(provider.starts(), 2, "{mode}");
            // A new process has its own ids and is asked again.
            assert_eq!(
                provider.frames().join(" "),
                "features within 1 ms read sql.query fast within 2 ms read sql.query slow \
                 cancel 2 features within 1 ms read sql.query after",
                "{mode}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_replaces_a_provider_that_ended_and_starts_none_for_a_write() {
        // The name is also its folder, and this one is no mode of the script.
        let provider = Stoppable::new("ended");
        let path = provider.0.join("provider");
        let args = |op: &str| [Val::List(Shared::new(vec![Val::Str(op.into())]))];
        let deadline = Instant::now() + PATIENT;
        let mut service = Service::default();
        service.help(1);
        assert!(service.ready(&path, &args("sql.execute"), deadline));
        assert!(service.channel.is_none());
        for starts in 1..=2 {
            assert!(service.ready(&path, &args("sql.query"), deadline));
            assert!(provider.read(&mut service, "fast", PATIENT).is_ok());
            assert_eq!(provider.starts(), starts);
            let child = service.channel.as_mut().and_then(|c| c.child.as_mut());
            let child = child.unwrap();
            child.kill().unwrap();
            child.wait().unwrap();
        }
        // Each worker's own provider comes first.
        let mut full = Service::default();
        full.help(MAX_ACTIVE);
        assert!(!full.ready(&path, &args("sql.query"), deadline));
    }

    // A program that a provider leaves behind on its pipe keeps the place, so
    // a failing provider cannot fill the machine. Its end gives the place back.
    #[cfg(unix)]
    #[test]
    fn what_providers_leave_behind_counts_towards_the_limit() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let name = format!("service-places-{}", std::process::id());
        let root = Stoppable(std::env::temp_dir().join(name));
        let (hold, provider) = (root.0.join("hold"), root.0.join("provider"));
        fs::create_dir_all(&hold).unwrap();
        // It answers its first request only, after the other program started
        // with both pipes.
        fs::write(
            &provider,
            "#!/bin/sh\necho > hold/$$\nexec 3<&0\nwhile [ -e hold ]; do sleep 0.05; done &\n\
             read -r ignored\nprintf '\\004\\0\\0\\0\\0\\0\\0\\0'\nread -r ignored\n",
        )
        .unwrap();
        fs::set_permissions(&provider, fs::Permissions::from_mode(0o700)).unwrap();
        let args = Val::List(Shared::new(vec![Val::Str("x\n".into())]));
        // Starts one and drops it with a request that it does not answer.
        let start = || {
            let mut service = Service::default();
            service.call(&provider, &args, false, Instant::now() + PATIENT)?;
            service.channel.unwrap().send(frame(&["x"], &[])?)
        };
        let started = || fs::read_dir(&hold).unwrap().count();
        while start() != Err(LIMIT) {
            assert!(started() <= 32);
        }
        // Under `cargo test` the tests beside this one take a few places too.
        assert!(started() > 24);
        fs::remove_dir_all(&hold).unwrap();
        let end = Instant::now() + PATIENT;
        while start() == Err(LIMIT) {
            assert!(Instant::now() < end);
            thread::sleep(POLL);
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_older_provider_gets_only_the_mark_and_is_stopped_at_the_deadline() {
        let provider = Stoppable::new("old");
        let mut service = Service::default();
        for text in ["one", "two"] {
            assert!(provider.read(&mut service, text, PATIENT).is_ok());
        }
        let slow = provider.read(&mut service, "slow", SHORT);
        assert!(matches!(slow, Err(TIMEOUT)));
        assert!(service.channel.is_none());
        assert_eq!(
            provider.frames().join(" "),
            "features read sql.query one read sql.query two read sql.query slow"
        );
    }

    #[cfg(unix)]
    #[test]
    fn timeout_discards_channel_without_replay() {
        use std::{fs, os::unix::fs::PermissionsExt};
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
        assert!(service.channel.is_none());
        assert_eq!(fs::read_to_string(&log).unwrap(), "first\n");
        assert!(service.call(&provider, &args, false, patient()).is_ok());
        assert_eq!(fs::read_to_string(&log).unwrap(), "first\nnext\n");
        fs::remove_dir_all(root).unwrap();
    }
}
