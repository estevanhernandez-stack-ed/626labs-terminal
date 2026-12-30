//! Tests of the XPC transport in one process: the rendezvous is on two
//! listeners with no name, so nothing is registered with launchd. The three
//! parts are then one program, this test program. A requirement that names
//! it passes, and one that names any other program refuses it, which is what
//! a real client that is not the Terminal meets.
//!
//! The proof across processes, with a rendezvous that launchd starts, is
//! `scripts/pipe-check-mac.sh`.

use super::*;
use std::sync::mpsc;

const SOON: Duration = Duration::from_secs(5);
/// A wait for something that must not come.
const BRIEF: Duration = Duration::from_millis(400);
/// A requirement that this program does not meet.
const ANOTHER: &str = "identifier \"dev.626labs.not-this-program\"";

/// The requirement that names this test program, by the identifier of its
/// signature. `None` when the program has no signature: then no requirement
/// can name it, and a test that needs a peer that passes cannot run. The
/// linker signs every program on Apple silicon, so this is `Some` there.
fn this_program() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let out = std::process::Command::new("/usr/bin/codesign")
        .args(["-d", "-v"])
        .arg(exe)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    let identifier = text.lines().find_map(|l| l.strip_prefix("Identifier="))?;
    Some(format!("identifier \"{identifier}\""))
}

/// The requirement of this program, or the end of the test.
macro_rules! me {
    () => {
        match this_program() {
            Some(text) => text,
            None => {
                eprintln!("not run: this test program has no signature");
                return;
            }
        }
    };
}

/// On Apple silicon no test here may end early: every program is signed.
#[cfg(target_arch = "aarch64")]
#[test]
fn this_test_program_has_a_signature_that_a_requirement_can_name() {
    let text = this_program().unwrap();
    assert!(Trust::new(&text, &text).is_ok());
}

fn until(what: impl Fn() -> bool) -> bool {
    let end = Instant::now() + SOON;
    while Instant::now() < end {
        if what() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

struct Rig {
    refused: mpsc::Receiver<&'static str>,
    connected: mpsc::Receiver<Arc<Stream>>,
    seen: mpsc::Receiver<Message>,
}

/// Serves, and answers every Propose with a Decision. A stream is given up
/// when its client is gone.
fn run(listener: Listener) -> Rig {
    let (rtx, refused) = mpsc::channel();
    let (ctx, connected) = mpsc::channel();
    let (stx, seen) = mpsc::channel();
    let on_connected: OnConnected = Arc::new(move |stream| {
        let stx = stx.clone();
        let _ = ctx.send(Arc::clone(&stream));
        std::thread::spawn(move || {
            while let Ok(msg) = read_frame(&mut &*stream) {
                if let Message::Propose { id, .. } = &msg {
                    let d = Message::Decision {
                        id: id.clone(),
                        choice: "once".into(),
                    };
                    let _ = write_frame(&mut &*stream, &d);
                }
                let _ = stx.send(msg);
            }
        });
    });
    let on_refused: OnRefused = Arc::new(move |w| {
        let _ = rtx.send(w);
    });
    std::thread::spawn(move || listener.serve(on_connected, on_refused));
    Rig {
        refused,
        connected,
        seen,
    }
}

/// A rendezvous and a served listener that is registered at it.
fn start(rendezvous: &Trust, listener: &Trust) -> (Rendezvous, Door, Rig) {
    let (served, register, lookup) = Rendezvous::unnamed(rendezvous).unwrap();
    let listener = Listener::bind(register, listener).unwrap();
    assert!(until(|| listener.registered()));
    (served, lookup, run(listener))
}

fn propose() -> Message {
    Message::Propose {
        id: "p1".into(),
        sender_name: "Lab".into(),
        sender_kind: "oauth".into(),
        folder: "/Users/someone/repo".into(),
        command: "npm test".into(),
        recipe: None,
        choices: vec!["once".into(), "deny".into()],
        expires_at_ms: 1,
        return_result: false,
    }
}

fn decision() -> Message {
    Message::Decision {
        id: "p1".into(),
        choice: "once".into(),
    }
}

#[test]
fn hello_welcome_then_a_frame_each_way() {
    let me = me!();
    let trust = Trust::new(&me, &me).unwrap();
    let (_served, lookup, rig) = start(&trust, &trust);
    let client = connect(&lookup, &trust).unwrap();
    write_frame(&mut &*client, &propose()).unwrap();
    assert_eq!(read_frame(&mut &*client).unwrap(), decision());
    assert_eq!(rig.seen.recv_timeout(SOON).unwrap(), propose());
    assert!(rig.refused.try_recv().is_err());
}

#[test]
fn a_frame_of_the_largest_size_goes_through_whole() {
    let me = me!();
    let trust = Trust::new(&me, &me).unwrap();
    let (_served, lookup, rig) = start(&trust, &trust);
    let client = connect(&lookup, &trust).unwrap();
    let big = Message::OpenTab {
        folder: "x".repeat(MAX_FRAME_BYTES - 64),
    };
    write_frame(&mut &*client, &big).unwrap();
    assert_eq!(rig.seen.recv_timeout(SOON).unwrap(), big);
}

#[test]
fn the_listener_refuses_a_program_that_is_not_the_terminal() {
    let me = me!();
    let all = Trust::new(&me, &me).unwrap();
    let strict = Trust::new(&me, ANOTHER).unwrap();
    let (_served, lookup, rig) = start(&all, &strict);
    // The client's hello is dropped by the system, so no welcome comes.
    assert!(connect_within(&lookup, &all, Duration::from_secs(2)).is_err());
    assert_eq!(rig.refused.recv_timeout(SOON).unwrap(), "peer");
    assert!(rig.connected.try_recv().is_err());
    assert!(rig.seen.try_recv().is_err());
}

#[test]
fn the_listener_refuses_a_program_with_no_developer_id() {
    let me = me!();
    let all = Trust::new(&me, &me).unwrap();
    // The form of a release. This program is signed by no certificate.
    let terminal = developer_id_requirement("ABCDE12345", "com.626labs.terminal").unwrap();
    let strict = Trust::new(&me, &terminal).unwrap();
    let (_served, lookup, rig) = start(&all, &strict);
    assert!(connect_within(&lookup, &all, Duration::from_secs(2)).is_err());
    assert_eq!(rig.refused.recv_timeout(SOON).unwrap(), "peer");
    assert!(rig.connected.try_recv().is_err());
}

#[test]
fn the_client_refuses_a_listener_that_is_not_the_agent() {
    let me = me!();
    let trust = Trust::new(&me, &me).unwrap();
    let (_served, register, _lookup) = Rendezvous::unnamed(&trust).unwrap();
    let listener = Listener::bind(register, &trust).unwrap();
    // SAFETY: a live listener, then a live endpoint.
    let made = unsafe {
        let endpoint = Owned::made(sys::xpc_endpoint_create(listener._door.raw())).unwrap();
        sys::xpc_connection_create_from_endpoint(endpoint.0)
    };
    let _rig = run(listener);
    // A direct connection that holds the listener to another program. The
    // listener's welcome is dropped by the system.
    let stream = Stream::on(made, &CString::new(ANOTHER).unwrap(), None).unwrap();
    assert!(matches!(
        join(stream, Duration::from_secs(2)),
        Err(PipeError::Refused("peer"))
    ));
}

#[test]
fn the_client_refuses_a_rendezvous_that_is_not_the_agent() {
    let me = me!();
    let all = Trust::new(&me, &me).unwrap();
    let (_served, lookup, rig) = start(&all, &all);
    let strict = Trust::new(ANOTHER, &me).unwrap();
    assert!(matches!(
        connect_within(&lookup, &strict, Duration::from_secs(2)),
        Err(PipeError::Refused("peer"))
    ));
    assert!(rig.connected.recv_timeout(BRIEF).is_err());
}

#[test]
fn the_rendezvous_takes_no_endpoint_from_a_program_that_is_not_the_agent() {
    let me = me!();
    let all = Trust::new(&me, &me).unwrap();
    let strict = Trust::new(ANOTHER, &me).unwrap();
    let (_served, register, lookup) = Rendezvous::unnamed(&strict).unwrap();
    let listener = Listener::bind(register, &all).unwrap();
    std::thread::sleep(BRIEF);
    assert!(!listener.registered());
    // The rendezvous answers the client, and has nothing to give. The reply
    // is from this program, so the client's trust names it.
    assert!(matches!(
        connect_within(&lookup, &all, Duration::from_secs(2)),
        Err(PipeError::Io(e)) if e.kind() == io::ErrorKind::NotFound
    ));
}

#[test]
fn the_rendezvous_answers_no_program_that_is_not_the_terminal() {
    let me = me!();
    let all = Trust::new(&me, &me).unwrap();
    let strict = Trust::new(&me, ANOTHER).unwrap();
    let (_served, lookup, rig) = start(&strict, &all);
    assert!(connect_within(&lookup, &all, Duration::from_secs(2)).is_err());
    assert!(rig.connected.recv_timeout(BRIEF).is_err());
}

#[test]
fn a_requirement_that_the_system_cannot_read_is_an_error() {
    let bad = "this is not a requirement";
    for trust in [Trust::new(bad, ANOTHER), Trust::new(ANOTHER, bad)] {
        assert_eq!(trust.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
    assert!(Trust::new("identifier \"a\0b\"", ANOTHER).is_err());
    // And at the connection itself, where the peer would be held to nothing.
    // SAFETY: no name and the default queue.
    let made = unsafe { sys::xpc_connection_create(std::ptr::null(), std::ptr::null_mut()) };
    let stream = Stream::on(made, &CString::new(bad).unwrap(), None);
    assert_eq!(
        stream.err().map(|e| e.kind()),
        Some(io::ErrorKind::InvalidInput)
    );
}

#[test]
fn the_developer_id_requirement_names_the_team_and_the_program() {
    assert_eq!(
        developer_id_requirement("ABCDE12345", "com.626labs.terminal").unwrap(),
        "anchor apple generic and identifier \"com.626labs.terminal\" \
         and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
         and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
         and certificate leaf[subject.OU] = \"ABCDE12345\""
    );
    for team in ["", "ABCDE1234", "ABCDE123456", "abcde12345", "ABCDE\"2345"] {
        assert!(developer_id_requirement(team, "com.626labs.terminal").is_none());
    }
    for identifier in ["", "a b", "a\"b", "a\\b", "a/b", &"x".repeat(156)] {
        assert!(developer_id_requirement("ABCDE12345", identifier).is_none());
    }
    // The system reads the text.
    assert!(Trust::developer_id("ABCDE12345", "dev.626labs.agent", "com.626labs.terminal").is_ok());
    assert!(Trust::developer_id("nope", "dev.626labs.agent", "com.626labs.terminal").is_err());
}

#[test]
fn a_door_takes_a_plain_service_name_only() {
    assert!(Door::mach("dev.626labs.agent.pipe.lookup").is_ok());
    for name in ["", "a b", "a/b", "a\0b", &"x".repeat(121)] {
        assert!(Door::mach(name).is_err());
    }
}

#[test]
fn a_read_ends_at_its_time_limit_and_a_closed_end_reads_as_the_end() {
    let me = me!();
    let trust = Trust::new(&me, &me).unwrap();
    let (_served, lookup, rig) = start(&trust, &trust);
    let client = connect(&lookup, &trust).unwrap();
    let server = rig.connected.recv_timeout(SOON).unwrap();
    client.set_read_timeout(Some(Duration::from_millis(100)));
    let mut byte = [0u8; 1];
    let began = Instant::now();
    assert_eq!(
        (&*client).read(&mut byte).unwrap_err().kind(),
        io::ErrorKind::TimedOut
    );
    assert!(began.elapsed() < SOON);
    // The client goes. The server's reader, which waits for ever, ends.
    drop(client);
    assert!(until(|| Arc::strong_count(&server) == 1));
    assert_eq!((&*server).read(&mut byte).unwrap(), 0);
    assert_eq!(
        (&*server).write(b"x").unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    assert!(!server.refused());
}

#[test]
fn the_fifth_client_is_closed_and_a_freed_place_is_taken() {
    let me = me!();
    let trust = Trust::new(&me, &me).unwrap();
    let (_served, lookup, rig) = start(&trust, &trust);
    let mut clients: Vec<_> = (0..MAX_CLIENTS)
        .map(|_| connect(&lookup, &trust).unwrap())
        .collect();
    let servers: Vec<_> = (0..MAX_CLIENTS)
        .map(|_| rig.connected.recv_timeout(SOON).unwrap())
        .collect();
    assert!(connect_within(&lookup, &trust, Duration::from_secs(2)).is_err());
    assert!(rig.refused.try_recv().is_err());
    // One client goes, and with it the server's stream and its place.
    clients.pop();
    drop(servers);
    assert!(until(|| connect_within(
        &lookup,
        &trust,
        Duration::from_secs(2)
    )
    .is_ok()));
}

#[test]
fn the_rendezvous_forgets_an_agent_that_is_gone() {
    let me = me!();
    let trust = Trust::new(&me, &me).unwrap();
    let (_served, register, lookup) = Rendezvous::unnamed(&trust).unwrap();
    let listener = Listener::bind(register, &trust).unwrap();
    assert!(until(|| listener.registered()));
    drop(listener);
    assert!(until(|| matches!(
        connect_within(&lookup, &trust, Duration::from_secs(2)),
        Err(PipeError::Io(e)) if e.kind() == io::ErrorKind::NotFound
    )));
}

#[test]
fn the_rendezvous_ends_when_idle_and_stays_while_an_agent_is_there() {
    let me = me!();
    let trust = Trust::new(&me, &me).unwrap();
    let (served, register, _lookup) = Rendezvous::unnamed(&trust).unwrap();
    let listener = Listener::bind(register, &trust).unwrap();
    assert!(until(|| listener.registered()));
    let (tx, ended) = mpsc::channel();
    std::thread::spawn(move || {
        served.run_until_idle(Duration::from_millis(100));
        let _ = tx.send(());
    });
    assert!(ended.recv_timeout(BRIEF).is_err());
    drop(listener);
    assert!(ended.recv_timeout(SOON).is_ok());
}

#[test]
fn an_inbox_takes_no_more_than_its_limit_and_nothing_after_its_end() {
    let shared = Shared::new();
    let chunk = vec![7u8; MAX_FRAME_BYTES];
    for _ in 0..INBOX_BYTES / MAX_FRAME_BYTES {
        assert!(shared.push(&chunk));
    }
    assert!(!shared.push(&[1]));
    assert_eq!(lock(&shared.inbox).bytes.len(), INBOX_BYTES);
    let shared = Shared::new();
    shared.finish(End::Refused);
    shared.finish(End::Closed);
    assert!(!shared.push(&[1]));
    assert_eq!(lock(&shared.inbox).end, Some(End::Refused));
}
