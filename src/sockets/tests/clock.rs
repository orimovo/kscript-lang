//! Timers, idle limits and per-address caps under a hand-driven clock. No test
//! here sleeps.
use super::{client::Host, *};
use std::net::Ipv4Addr;

const SECOND: Duration = Duration::from_secs(1);

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

struct NoLink;
impl Transport for NoLink {
    fn pull(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
    fn push(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }
    fn close(&mut self) {}
}

/// The system takes a byte now and then, as from a client that reads that much.
struct Trickle(u32);
impl Transport for Trickle {
    fn pull(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
    fn push(&mut self, _: &[u8]) -> io::Result<usize> {
        self.0 += 1;
        if self.0.is_multiple_of(4) {
            Ok(1)
        } else {
            Err(io::ErrorKind::WouldBlock.into())
        }
    }
    fn close(&mut self) {}
}

fn try_register(host: &Host, pairs: &[(&'static str, Val)]) -> Checked<Val> {
    host.sockets.register(
        Box::new(NoLink),
        Ipv4Addr::LOCALHOST.into(),
        Vec::new(),
        &request(""),
        &options(pairs),
    )
}

#[test]
fn a_five_minute_idle_close_needs_no_waiting() {
    let started = Instant::now();
    let host = Host::new();
    let mut client = host.open(&[]).unwrap();
    // At five minutes the socket is still live. Only exceeding it closes it.
    host.advance(Duration::from_millis(299_999));
    client.expect_quiet();
    assert!(host.events().is_empty());
    host.advance(Duration::from_millis(1));
    client.expect_quiet();
    assert!(host.events().is_empty());
    host.advance(Duration::from_millis(1));
    assert_eq!(client.expect_close(), POLICY);
    // The app is told, once.
    assert_eq!(host.events(), [format!("close:{POLICY}")]);
    assert!(host.events().is_empty());
    assert!(started.elapsed() < seconds(2));
}

#[test]
fn a_whole_frame_resets_the_idle_clock_and_a_trickle_does_not() {
    let host = Host::new();
    let mut busy = host.open(&[]).unwrap();
    let mut trickle = host.open(&[]).unwrap();
    for _ in 0..4 {
        host.advance(seconds(200));
        busy.send_text("still here");
        // One byte of a frame, never finished.
        trickle.send_raw(&[0x81]);
        host.events();
    }
    assert_eq!(trickle.expect_close(), PROTOCOL);
    assert!(!busy.is_closed());
    host.advance(seconds(301));
    assert_eq!(busy.expect_close(), POLICY);
}

#[test]
fn a_ping_counts_as_activity() {
    let host = Host::new();
    let mut client = host.open(&[]).unwrap();
    host.advance(seconds(250));
    client.send_ping();
    host.advance(seconds(250));
    assert_eq!(client.frame().map(|f| f.0), Some(10));
    client.expect_quiet();
}

#[test]
fn an_app_may_shorten_the_idle_limit_never_lengthen_it() {
    let host = Host::new();
    let mut quick = host.open(&[("idle", Val::Int(2000))]).unwrap();
    host.advance(seconds(3));
    assert_eq!(quick.expect_close(), POLICY);
    assert_eq!(
        try_register(&host, &[("idle", Val::Int(301_000))]).err(),
        Some(LIMIT)
    );
    // The operator can raise the host's own limit.
    host.sockets.configure(Some(600), None, None);
    assert!(host.open(&[("idle", Val::Int(500_000))]).is_ok());
    assert_eq!(
        try_register(&host, &[("idle", Val::Int(601_000))]).err(),
        Some(LIMIT)
    );
}

#[test]
fn a_one_shot_timer_fires_exactly_once() {
    let host = Host::new();
    let client = host.open(&[]).unwrap();
    host.set_timer(&client, "once", 1000, None).unwrap();
    host.advance(Duration::from_millis(999));
    assert!(host.events().is_empty());
    host.advance(Duration::from_millis(1));
    assert_eq!(host.events(), ["timer:once"]);
    host.advance(seconds(100));
    assert!(host.events().is_empty());
    assert_eq!(host.timers(&client), 0);
}

#[test]
fn a_repeating_timer_never_builds_a_backlog() {
    let host = Host::new();
    host.sockets.configure(Some(3600), None, None);
    let client = host.open(&[]).unwrap();
    host.set_timer(&client, "beat", 1000, Some(1000)).unwrap();
    host.advance(SECOND);
    assert_eq!(host.events(), ["timer:beat"]);
    // A long stall is one beat, not sixty.
    host.advance(seconds(60));
    assert_eq!(host.events(), ["timer:beat"]);
    // An undelivered beat is not queued again.
    host.advance(SECOND);
    host.advance(SECOND);
    host.advance(SECOND);
    assert_eq!(host.events(), ["timer:beat"]);
    host.advance(Duration::from_millis(500));
    assert!(host.events().is_empty());
}

#[test]
fn a_cancelled_timer_does_not_fire_even_if_queued() {
    let host = Host::new();
    let client = host.open(&[]).unwrap();
    host.set_timer(&client, "gone", 1000, None).unwrap();
    host.advance(SECOND);
    // It is queued but not yet run.
    assert!(host.cancel_timer(&client, "gone"));
    assert!(host.events().is_empty());
    host.set_timer(&client, "late", 1000, None).unwrap();
    assert!(host.cancel_timer(&client, "late"));
    assert!(!host.cancel_timer(&client, "late"));
    host.advance(seconds(10));
    assert!(host.events().is_empty());
}

#[test]
fn setting_a_timer_again_replaces_it() {
    let host = Host::new();
    let client = host.open(&[]).unwrap();
    host.set_timer(&client, "t", 1000, None).unwrap();
    host.set_timer(&client, "t", 5000, None).unwrap();
    assert_eq!(host.timers(&client), 1);
    host.advance(seconds(4));
    assert!(host.events().is_empty());
    host.advance(SECOND);
    assert_eq!(host.events(), ["timer:t"]);
}

#[test]
fn timer_values_are_bounded() {
    let host = Host::new();
    let client = host.open(&[]).unwrap();
    for bad in [0, 99, MAX_TIMER as i64 + 1, -5] {
        assert_eq!(host.set_timer(&client, "t", bad, None).err(), Some(LIMIT));
    }
    assert!(host.set_timer(&client, "t", 100, None).is_ok());
    assert_eq!(
        host.set_timer(&client, "bad key", 1000, None).err(),
        Some(ARGUMENT)
    );
    for key in ["a", "b", "c"] {
        host.set_timer(&client, key, 1000, None).unwrap();
    }
    // Four in all, and a fifth is refused. Replacing one is fine.
    assert_eq!(host.set_timer(&client, "e", 1000, None).err(), Some(LIMIT));
    assert!(host.set_timer(&client, "a", 2000, None).is_ok());
    assert_eq!(host.timers(&client), 4);
}

#[test]
fn timers_end_when_the_socket_closes_by_any_route() {
    // The app closes it.
    let host = Host::new();
    let mut client = host.open(&[]).unwrap();
    host.set_timer(&client, "a", 1000, Some(1000)).unwrap();
    host.advance(SECOND);
    host.sockets
        .act(
            "close",
            &options(&[
                ("socket", Val::Int(client.id as i64)),
                ("code", Val::Int(4001)),
            ]),
        )
        .unwrap();
    // The beat that was waiting goes with the socket.
    assert_eq!(host.timers(&client), 0);
    assert_eq!(host.events(), ["close:4001"]);
    host.advance(seconds(60));
    assert!(host.events().is_empty());
    assert_eq!(client.expect_close(), 4001);

    // The peer closes it.
    let mut peer = host.open(&[]).unwrap();
    host.set_timer(&peer, "a", 1000, Some(1000)).unwrap();
    peer.send_close(1000);
    assert_eq!(host.timers(&peer), 0);
    host.advance(seconds(60));
    assert_eq!(host.events(), ["close:1000"]);

    // The connection drops.
    let mut dropped = host.open(&[]).unwrap();
    host.set_timer(&dropped, "a", 1000, None).unwrap();
    dropped.disconnect();
    assert_eq!(host.timers(&dropped), 0);
    host.advance(seconds(60));
    assert_eq!(host.events(), [format!("close:{ABNORMAL}")]);

    // The request that opened it failed.
    let failing = host.open(&[]).unwrap();
    host.set_timer(&failing, "a", 1000, None).unwrap();
    host.sockets.fail(failing.id);
    assert_eq!(host.timers(&failing), 0);
    host.advance(seconds(60));
    assert_eq!(host.events(), ["close:1011"]);

    // Idle closes it.
    host.sockets.configure(Some(600), None, None);
    let idle = host.open(&[]).unwrap();
    host.set_timer(&idle, "a", 400_000, None).unwrap();
    host.advance(seconds(601));
    assert_eq!(host.timers(&idle), 0);
    host.advance(seconds(500));
    assert_eq!(host.events(), [format!("close:{POLICY}")]);
    // Nothing is left behind.
    host.advance(seconds(1));
    host.pump();
    assert!(host.sockets.lock().sockets.is_empty());
    assert!(host.sockets.lock().ips.is_empty());
}

#[test]
fn timers_cannot_reach_a_closed_or_unknown_socket() {
    let host = Host::new();
    let mut client = host.open(&[]).unwrap();
    client.send_close(1000);
    assert_eq!(
        host.set_timer(&client, "a", 1000, None).unwrap(),
        Val::Bool(false)
    );
    let forged = options(&[
        ("socket", Val::Int(12345)),
        ("key", Val::Str("a".into())),
        ("after", Val::Int(1000)),
    ]);
    assert_eq!(
        host.sockets.act("timer", &forged).unwrap(),
        Val::Bool(false)
    );
}

#[test]
fn the_clock_never_goes_backwards() {
    let clock = Clock::manual();
    let mut last = clock.now();
    for step in [0u64, 1, 0, 5, 0, 1_000_000] {
        clock.advance(Duration::from_nanos(step));
        let now = clock.now();
        assert!(now >= last);
        last = now;
    }
    // A huge step saturates instead of wrapping.
    clock.advance(Duration::MAX);
    assert!(clock.now() >= last);
    last = clock.now();
    clock.advance(SECOND);
    assert!(clock.now() >= last);

    // The real clock is steady across threads.
    let real = Clock::default();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let mut before = real.now();
                for _ in 0..20_000 {
                    let now = real.now();
                    assert!(now >= before);
                    before = now;
                }
            });
        }
    });
}

#[test]
fn one_address_cannot_take_every_slot() {
    let host = Host::new();
    host.sockets.configure(None, None, Some(3));
    let a: IpAddr = Ipv4Addr::new(10, 0, 0, 1).into();
    let b: IpAddr = Ipv4Addr::new(10, 0, 0, 2).into();
    let mut held = Vec::new();
    for _ in 0..3 {
        held.push(host.open_from(a, "", &[]).unwrap());
    }
    assert_eq!(host.open_from(a, "", &[]).err(), Some(UNAVAILABLE));
    // Another address is untouched.
    let _other = host.open_from(b, "", &[]).unwrap();
    // A slot frees when its socket ends.
    held[0].send_close(1000);
    host.events();
    host.pump();
    assert!(host.open_from(a, "", &[]).is_ok());
    // Silent sockets are taken back by the idle limit.
    host.advance(seconds(400));
    host.advance(seconds(1));
    host.events();
    host.pump();
    assert!(host.sockets.lock().sockets.is_empty());
    assert!(host.open_from(a, "", &[]).is_ok());
}

#[test]
fn a_peer_close_with_a_code_from_1012_to_1014_is_echoed() {
    let host = Host::new();
    for code in [1012u16, 1013, 1014] {
        let mut client = host.open(&[]).unwrap();
        client.send_close(code);
        assert_eq!(client.expect_close(), code);
        assert_eq!(host.events(), [format!("close:{code}")]);
    }
    // 1015 stays reserved.
    let mut client = host.open(&[]).unwrap();
    client.send_close(1015);
    assert_eq!(client.expect_close(), PROTOCOL);
}

#[test]
fn a_repeated_list_header_still_upgrades() {
    let host = Host::new();
    assert!(
        host.open_from(
            Ipv4Addr::LOCALHOST.into(),
            "X-Forwarded-For: 1.1.1.1\r\nX-Forwarded-For: 2.2.2.2\r\n",
            &[]
        )
        .is_ok()
    );
    assert_eq!(
        host.open_from(
            Ipv4Addr::LOCALHOST.into(),
            "Origin: a\r\nOrigin: b\r\n",
            &[]
        )
        .err(),
        Some(BAD_REQUEST)
    );
}

#[test]
fn the_app_sends_to_a_client_by_handle_and_a_timer_event_can_answer() {
    let host = Host::new();
    let mut client = host.open(&[]).unwrap();
    host.set_timer(&client, "ping", 1000, None).unwrap();
    host.advance(SECOND);
    assert_eq!(host.events(), ["timer:ping"]);
    // What the app does on that event.
    host.sockets
        .act(
            "send",
            &options(&[
                ("socket", Val::Int(client.id as i64)),
                ("text", Val::Str("tick".into())),
            ]),
        )
        .unwrap();
    assert_eq!(client.expect_text(), "tick");
}

/// Lets `by` pass as it does for a host that is not held up.
fn pass(host: &Host, by: Duration) {
    for _ in 0..by.as_millis().div_ceil(20) {
        host.advance(Duration::from_millis(20));
    }
}

/// The start of a message, or all of it, in one frame of 60,000 bytes.
fn large(first: u8, there: usize) -> Vec<u8> {
    let mut frame = vec![first, 0xfe];
    frame.extend(60_000u16.to_be_bytes());
    frame.extend([0; 4]);
    frame.extend(vec![b'a'; there]);
    frame
}

/// Two sockets with half a message each, and bytes of both that wait. The
/// first one has its turn.
fn two_unfinished(host: &Host) -> [super::client::Client; 2] {
    let mut clients = [host.open(&[]).unwrap(), host.open(&[]).unwrap()];
    for client in &mut clients {
        client.send_raw(&large(0x01, 40_000));
        for _ in 0..8 {
            host.pump();
        }
    }
    host.sockets.lock().limits.share = 50_000;
    for client in &mut clients {
        client.send_raw(&[b'a'; 1000]);
    }
    clients
}

#[test]
fn a_pause_of_the_host_ends_no_turn() {
    let host = Host::new();
    let clients = two_unfinished(&host);
    host.sockets.lock().first = Some(clients[0].id);
    host.advance(seconds(5));
    let table = host.sockets.lock();
    assert_eq!(table.first, Some(clients[0].id));
    assert!(!table.sockets[&clients[0].id].pace.passed);
    assert_eq!(table.sockets.len(), 2);
}

/// The app has enough messages of the first socket, so the host does not read it.
#[test]
fn a_socket_that_was_late_once_does_not_pay_for_the_workers() {
    for (there, stays) in [(GOES_ON, true), (GOES_ON - 1, false)] {
        let host = Host::new();
        let mut clients = two_unfinished(&host);
        host.sockets.lock().first = Some(clients[0].id);
        pass(&host, TURN + Duration::from_millis(40));
        {
            let mut table = host.sockets.lock();
            let late = table.sockets.get_mut(&clients[0].id).unwrap();
            assert!(late.pace.passed);
            for _ in 0..MAX_PENDING {
                late.pending.push_back(Event::Message(String::new()));
            }
        }
        clients[0].send_raw(&vec![b'a'; there]);
        pass(&host, seconds(2));
        let table = host.sockets.lock();
        let late = &table.sockets[&clients[0].id];
        assert_eq!(late.state == State::Open, stays);
        assert_eq!(late.kept() > 0, stays);
    }
}

#[test]
fn a_socket_that_is_not_read_has_no_turn() {
    for had in [false, true] {
        let host = Host::new();
        let clients = two_unfinished(&host);
        let mut table = host.sockets.lock();
        let busy = table.sockets.get_mut(&clients[0].id).unwrap();
        for _ in 0..MAX_PENDING {
            busy.pending.push_back(Event::Message(String::new()));
        }
        table.first = had.then_some(clients[0].id);
        table.arrived = table.received();
        table.pick();
        assert_eq!(table.first, Some(clients[1].id));
    }
}

#[test]
fn a_socket_that_reads_nothing_gives_way_to_one_that_does() {
    let host = Host::new();
    let idle = host.open(&[]).unwrap();
    let mut reads = host.open(&[]).unwrap();
    let send = |client: &super::client::Client| {
        let socket = ("socket", Val::Int(client.id as i64));
        let text = ("text", Val::Str("a".repeat(1000).into()));
        host.sockets.act("send", &options(&[socket, text]))
    };
    {
        // Its client takes next to nothing.
        let mut table = host.sockets.lock();
        table.limits.share = 1500;
        table.sockets.get_mut(&idle.id).unwrap().stream = Box::new(Trickle(0));
    }
    assert_eq!(send(&idle), Ok(Val::Bool(true)));
    pass(&host, Duration::from_millis(500));
    // It has a second. Neither a pause of the host nor a client at rest counts.
    assert_eq!(send(&reads), Err(LIMIT));
    host.advance(seconds(5));
    assert_eq!(send(&reads), Err(LIMIT));
    pass(&host, SECOND);
    assert_eq!(send(&reads), Ok(Val::Bool(true)));
    assert_eq!(reads.expect_text().len(), 1000);
    assert_eq!(host.events(), [format!("close:{LATER}")]);
    assert_eq!(host.sockets.lock().out_total, 0);
}

#[test]
fn an_unfinished_message_gives_way_when_there_is_no_room() {
    let host = Host::new();
    host.sockets.lock().limits.share = 100_000;
    let mut first = host.open(&[]).unwrap();
    let mut idle = host.open(&[]).unwrap();
    let begin = |length: u16| {
        let mut start = vec![0x01, 0xfe];
        start.extend(length.to_be_bytes());
        start.extend([0; 4]);
        start.extend(vec![b'a'; 60_000]);
        start
    };
    first.send_raw(&begin(60_000));
    host.pump();
    // Nobody else needs the room yet.
    pass(&host, seconds(3));
    first.expect_quiet();
    let mut second = host.open(&[]).unwrap();
    second.send_raw(&begin(60_001));
    host.pump();
    host.pump();
    // The one that began first is behind, the other is not.
    assert_eq!(first.expect_close(), LATER);
    second.expect_quiet();
    idle.expect_quiet();
}

#[test]
fn a_whole_message_does_not_wait_for_an_unfinished_one() {
    let host = Host::new();
    host.sockets.lock().limits.share = 50_000;
    let mut held = host.open(&[]).unwrap();
    let mut whole = host.open(&[]).unwrap();
    let frame = |first: u8| {
        let mut frame = vec![first, 0xfe];
        frame.extend(60_000u16.to_be_bytes());
        frame.extend([0; 4]);
        frame.extend(vec![b'a'; 60_000]);
        frame
    };
    held.send_raw(&frame(0x01));
    host.pump();
    // No time passes, and the other one has no more than its share.
    whole.send_raw(&frame(0x81));
    for _ in 0..8 {
        host.pump();
    }
    assert_eq!(host.events().len(), 1);
    held.expect_quiet();
    whole.expect_quiet();
}

#[test]
fn external_clock_steps_are_absolute_bounded_and_forward_only() {
    assert_eq!(clock_step(0, [0, 0, 0, 1]), Some(1));
    assert_eq!(clock_step(1, [0, 0, 0, 1]), None);
    assert_eq!(clock_step(2, [0, 0, 0, 1]), None);
    assert_eq!(clock_step(0, 86_400_000u32.to_be_bytes()), Some(86_400_000));
    assert_eq!(clock_step(0, 86_400_001u32.to_be_bytes()), None);
}
