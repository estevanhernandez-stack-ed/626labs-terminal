//! Real sockets in short folders under `/tmp`. The peer of a test in one
//! process is the test program itself, so the expected program is given: this
//! program to pass, `/bin/ls` to be refused.

use super::*;
use crate::protocol::{encode, FrameError};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Instant;

/// A new folder `/tmp/626p-<pid>-<n>`, removed at the end of the test. The
/// temporary folder of macOS is too long for a socket's path.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let path = PathBuf::from(format!("/tmp/626p-{}-{n}", std::process::id()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap();
        Tmp(path)
    }

    /// The Agent home in it, not made yet.
    fn home(&self) -> PathBuf {
        folder_in(&self.0)
    }

    fn name(&self) -> String {
        self.home().to_str().unwrap().to_owned()
    }

    fn socket(&self) -> PathBuf {
        self.home().join(SOCKET)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn this_program() -> PathBuf {
    std::env::current_exe().unwrap()
}

fn another_program() -> &'static Path {
    Path::new("/bin/ls")
}

fn mode_of(path: &Path) -> u32 {
    look(path).unwrap().mode
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn word<T>(result: io::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(e) => e.to_string(),
    }
}

const SOON: Duration = Duration::from_secs(5);

struct Rig {
    refused: mpsc::Receiver<&'static str>,
    connected: mpsc::Receiver<()>,
    seen: mpsc::Receiver<Message>,
}

/// Serves, and answers every Propose with a Decision.
fn run(server: Server) -> Rig {
    let (rtx, refused) = mpsc::channel();
    let (ctx, connected) = mpsc::channel();
    let (stx, seen) = mpsc::channel();
    let on_connected: OnConnected = Arc::new(move |stream| {
        let _ = ctx.send(());
        let stx = stx.clone();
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
    std::thread::spawn(move || server.serve(on_connected, on_refused));
    Rig {
        refused,
        connected,
        seen,
    }
}

fn start(tmp: &Tmp, expected: &Path) -> Rig {
    run(Server::bind(&tmp.name(), expected).unwrap())
}

/// So a test cannot hang. macOS refuses the call when the other end has
/// closed already, and then a read ends by itself.
fn not_for_ever(s: &UnixStream) {
    let _ = s.set_read_timeout(Some(SOON));
}

/// A client with no checks and no hello of its own.
fn raw_client(tmp: &Tmp) -> UnixStream {
    let s = UnixStream::connect(tmp.socket()).unwrap();
    not_for_ever(&s);
    s
}

/// The bytes a raw end got before the other end closed.
fn all_received(mut s: &UnixStream) -> Vec<u8> {
    let mut got = Vec::new();
    let mut buf = [0u8; 256];
    loop {
        match s.read(&mut buf) {
            Ok(0) => return got,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => return got,
            Err(e) => panic!("the other end did not close: {:?}", e.kind()),
        }
    }
}

/// A server with no checks: it accepts one client and gives it to `then`.
fn raw_server<T: Send + 'static>(
    tmp: &Tmp,
    then: impl FnOnce(UnixStream) -> T + Send + 'static,
) -> std::thread::JoinHandle<T> {
    make_home(&tmp.home()).unwrap();
    let listener = UnixListener::bind(tmp.socket()).unwrap();
    std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        not_for_ever(&s);
        then(s)
    })
}

/// `/bin/cat` writes `message` into the socket: a second process that holds
/// the peer's end.
fn another_process_writes(tmp: &Tmp, socket: &UnixStream, message: &Message) {
    let file = tmp.0.join("frame");
    std::fs::write(&file, encode(message).unwrap()).unwrap();
    let end = OwnedFd::from(socket.try_clone().unwrap());
    let done = Command::new("/bin/cat")
        .arg(&file)
        .stdout(Stdio::from(end))
        .status()
        .unwrap();
    assert!(done.success());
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

#[test]
fn hello_welcome_then_a_frame_each_way() {
    let tmp = Tmp::new();
    let rig = start(&tmp, &this_program());
    let client = connect_client(&tmp.name(), &this_program()).unwrap();
    write_frame(&mut &*client, &propose()).unwrap();
    assert_eq!(
        read_frame(&mut &*client).unwrap(),
        Message::Decision {
            id: "p1".into(),
            choice: "once".into()
        }
    );
    assert_eq!(rig.seen.recv_timeout(SOON).unwrap(), propose());
}

#[test]
fn a_second_server_fails_while_the_first_lives() {
    let tmp = Tmp::new();
    let first = Server::bind(&tmp.name(), &this_program()).unwrap();
    let second = Server::bind(&tmp.name(), &this_program()).err().unwrap();
    assert_eq!(second.kind(), io::ErrorKind::AddrInUse);
    assert_eq!(second.to_string(), "taken");
    // The refused server removed nothing.
    assert_eq!(look(&tmp.socket()).unwrap().kind, Kind::Socket);
    drop(first);
    // Another test may be between its fork and exec, with a copy of the lock.
    let end = Instant::now() + SOON;
    while let Err(e) = Server::bind(&tmp.name(), &this_program()) {
        assert!(Instant::now() < end, "{e}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_dropped_server_removes_only_the_socket_it_made() {
    let tmp = Tmp::new();
    let server = Server::bind(&tmp.name(), &this_program()).unwrap();
    drop(server);
    assert!(look(&tmp.socket()).is_err());

    let other = Tmp::new();
    let server = Server::bind(&other.name(), &this_program()).unwrap();
    std::fs::remove_file(other.socket()).unwrap();
    std::fs::write(other.socket(), "not ours").unwrap();
    drop(server);
    assert_eq!(std::fs::read(other.socket()).unwrap(), b"not ours");
}

#[test]
fn a_stale_socket_of_a_dead_server_is_replaced() {
    let tmp = Tmp::new();
    make_home(&tmp.home()).unwrap();
    // A dropped listener leaves its file.
    drop(UnixListener::bind(tmp.socket()).unwrap());
    assert_eq!(look(&tmp.socket()).unwrap().kind, Kind::Socket);
    let rig = start(&tmp, &this_program());
    connect_client(&tmp.name(), &this_program()).unwrap();
    rig.connected.recv_timeout(SOON).unwrap();
}

#[test]
fn what_is_not_a_socket_at_the_socket_name_is_left_alone() {
    for thing in ["file", "folder", "link"] {
        let tmp = Tmp::new();
        make_home(&tmp.home()).unwrap();
        match thing {
            "file" => std::fs::write(tmp.socket(), "keep").unwrap(),
            "folder" => std::fs::create_dir(tmp.socket()).unwrap(),
            _ => std::os::unix::fs::symlink("elsewhere", tmp.socket()).unwrap(),
        }
        let before = look(&tmp.socket()).unwrap().kind;
        let got = word(Server::bind(&tmp.name(), &this_program()));
        assert_eq!(got, "socket", "{thing}");
        assert_eq!(look(&tmp.socket()).unwrap().kind, before, "{thing}");
        if thing == "file" {
            assert_eq!(std::fs::read(tmp.socket()).unwrap(), b"keep");
        }
    }
}

#[test]
fn a_new_home_is_0700_and_the_socket_and_lock_0600() {
    let tmp = Tmp::new();
    let _server = Server::bind(&tmp.name(), &this_program()).unwrap();
    assert_eq!(mode_of(&tmp.0.join(".626labs")), 0o700);
    assert_eq!(mode_of(&tmp.home()), 0o700);
    assert_eq!(mode_of(&tmp.socket()), 0o600);
    assert_eq!(mode_of(&tmp.home().join(LOCK)), 0o600);
}

#[test]
fn a_folder_open_to_group_or_other_is_refused_and_not_changed() {
    for mode in [0o755, 0o770, 0o707, 0o710, 0o701] {
        let tmp = Tmp::new();
        make_home(&tmp.home()).unwrap();
        set_mode(&tmp.home(), mode);
        let got = word(Server::bind(&tmp.name(), &this_program()));
        assert_eq!(got, "folder", "{mode:o}");
        assert_eq!(mode_of(&tmp.home()), mode);
        assert!(look(&tmp.home().join(LOCK)).is_err());
        assert!(look(&tmp.socket()).is_err());
    }
}

#[test]
fn a_parent_that_others_may_write_is_refused() {
    for mode in [0o770, 0o707, 0o777] {
        let tmp = Tmp::new();
        let parent = tmp.0.join(".626labs");
        std::fs::create_dir(&parent).unwrap();
        set_mode(&parent, mode);
        let got = word(Server::bind(&tmp.name(), &this_program()));
        assert_eq!(got, "parent", "{mode:o}");
        assert!(look(&tmp.home()).is_err(), "{mode:o}");
    }
    // Read and search for others is how other programs may leave it.
    let tmp = Tmp::new();
    let parent = tmp.0.join(".626labs");
    std::fs::create_dir(&parent).unwrap();
    set_mode(&parent, 0o755);
    Server::bind(&tmp.name(), &this_program()).unwrap();
    assert_eq!(mode_of(&parent), 0o755);
}

#[test]
fn a_link_in_place_of_the_folder_or_its_parent_is_refused() {
    // The folder is a link to a good folder.
    let tmp = Tmp::new();
    let real = tmp.0.join("real");
    make_folder(&tmp.0.join(".626labs")).unwrap();
    make_folder(&real).unwrap();
    std::os::unix::fs::symlink(&real, tmp.home()).unwrap();
    assert_eq!(word(Server::bind(&tmp.name(), &this_program())), "folder");
    assert!(look(&real.join(LOCK)).is_err());

    // The parent is a link: nothing is made through it.
    let tmp = Tmp::new();
    let real = tmp.0.join("real");
    make_folder(&real).unwrap();
    std::os::unix::fs::symlink(&real, tmp.0.join(".626labs")).unwrap();
    assert_eq!(word(Server::bind(&tmp.name(), &this_program())), "parent");
    assert!(look(&real.join("agent")).is_err());
}

/// Another owner needs a second user or root, so the rules are a table.
#[test]
fn the_folder_and_socket_rules() {
    let me = 501;
    let at = |kind, uid, mode| Found { kind, uid, mode };
    for (found, home, parent, stale) in [
        (at(Kind::Folder, me, 0o700), true, true, false),
        (at(Kind::Folder, me, 0o500), true, true, false),
        (at(Kind::Folder, me, 0o755), false, true, false),
        (at(Kind::Folder, me, 0o775), false, false, false),
        (at(Kind::Folder, me, 0o702), false, false, false),
        (at(Kind::Folder, 0, 0o700), false, false, false),
        (at(Kind::Folder, 502, 0o700), false, false, false),
        (at(Kind::Link, me, 0o700), false, false, false),
        (at(Kind::File, me, 0o600), false, false, false),
        (at(Kind::Socket, me, 0o600), false, false, true),
        (at(Kind::Socket, 502, 0o600), false, false, false),
        (at(Kind::Other, me, 0o600), false, false, false),
    ] {
        assert_eq!(home_ok(found, me), home, "{found:?}");
        assert_eq!(parent_ok(found, me), parent, "{found:?}");
        assert_eq!(stale_ok(found, me), stale, "{found:?}");
    }
}

#[test]
fn a_lock_that_is_a_link_or_a_folder_is_refused() {
    let tmp = Tmp::new();
    make_home(&tmp.home()).unwrap();
    let target = tmp.0.join("target");
    std::os::unix::fs::symlink(&target, tmp.home().join(LOCK)).unwrap();
    assert_eq!(word(Server::bind(&tmp.name(), &this_program())), "lock");
    // Nothing was made through the link.
    assert!(look(&target).is_err());

    let tmp = Tmp::new();
    make_home(&tmp.home()).unwrap();
    std::fs::create_dir(tmp.home().join(LOCK)).unwrap();
    assert_eq!(word(Server::bind(&tmp.name(), &this_program())), "lock");
}

#[test]
fn the_client_makes_nothing_when_there_is_no_agent() {
    let tmp = Tmp::new();
    let err = connect_client(&tmp.name(), &this_program()).err().unwrap();
    assert!(matches!(err, PipeError::Io(ref e) if e.kind() == io::ErrorKind::NotFound));
    assert!(look(&tmp.0.join(".626labs")).is_err());
}

#[test]
fn the_server_refuses_another_program_before_it_reads_a_byte() {
    let tmp = Tmp::new();
    let rig = start(&tmp, another_program());
    let mut client = raw_client(&tmp);
    // Garbage at once: a server that read it first would say `handshake`.
    let _ = client.write_all(&[0xff; 64]);
    assert_eq!(rig.refused.recv_timeout(SOON), Ok("peer"));
    assert_eq!(all_received(&client), Vec::<u8>::new());
    // The real client sees the close and gets no welcome.
    assert!(connect_client(&tmp.name(), &this_program()).is_err());
    assert_eq!(rig.refused.recv_timeout(SOON), Ok("peer"));
    assert!(rig.connected.try_recv().is_err());
}

#[test]
fn the_client_refuses_another_program_before_it_sends_a_byte() {
    let tmp = Tmp::new();
    let server = raw_server(&tmp, |mut s| {
        let _ = s.write_all(&[0xff; 64]);
        all_received(&s)
    });
    let err = connect_client(&tmp.name(), another_program())
        .err()
        .unwrap();
    assert!(matches!(err, PipeError::Refused("peer")), "{err}");
    assert_eq!(server.join().unwrap(), Vec::<u8>::new());
}

#[test]
fn another_version_is_refused_with_version() {
    let tmp = Tmp::new();
    let rig = start(&tmp, &this_program());
    let mut client = raw_client(&tmp);
    let hello = Message::Hello {
        version: PROTOCOL_VERSION + 1,
    };
    write_frame(&mut client, &hello).unwrap();
    assert_eq!(rig.refused.recv_timeout(SOON), Ok("version"));
    assert_eq!(all_received(&client), Vec::<u8>::new());

    let tmp = Tmp::new();
    let server = raw_server(&tmp, |mut s| {
        read_frame(&mut s).unwrap();
        let welcome = Message::Welcome {
            version: PROTOCOL_VERSION + 1,
        };
        write_frame(&mut s, &welcome).unwrap();
        all_received(&s)
    });
    let err = connect_client(&tmp.name(), &this_program()).err().unwrap();
    assert!(matches!(err, PipeError::Refused("version")), "{err}");
    server.join().unwrap();
}

#[test]
fn a_first_message_that_is_not_the_greeting_gets_handshake() {
    let tmp = Tmp::new();
    let rig = start(&tmp, &this_program());
    let mut client = raw_client(&tmp);
    write_frame(&mut client, &Message::Withdraw { id: "a".into() }).unwrap();
    assert_eq!(rig.refused.recv_timeout(SOON), Ok("handshake"));

    let tmp = Tmp::new();
    let server = raw_server(&tmp, |mut s| {
        read_frame(&mut s).unwrap();
        write_frame(&mut s, &Message::Withdraw { id: "a".into() }).unwrap();
        all_received(&s)
    });
    let err = connect_client(&tmp.name(), &this_program()).err().unwrap();
    assert!(matches!(err, PipeError::Refused("handshake")), "{err}");
    server.join().unwrap();
}

#[test]
fn silence_ends_after_the_hello_wait() {
    let short = Duration::from_millis(200);
    let tmp = Tmp::new();
    let mut server = Server::bind(&tmp.name(), &this_program()).unwrap();
    assert_eq!(server.hello_wait, HELLO_WAIT);
    server.hello_wait = short;
    let rig = run(server);
    let silent = raw_client(&tmp);
    assert_eq!(rig.refused.recv_timeout(SOON), Ok("handshake"));
    assert_eq!(all_received(&silent), Vec::<u8>::new());

    // The client gives up too, with the timeout that Windows gives.
    let tmp = Tmp::new();
    let server = raw_server(&tmp, |s| all_received(&s));
    let err = connect_within(&tmp.name(), &this_program(), short)
        .err()
        .unwrap();
    assert!(
        matches!(err, PipeError::Frame(FrameError::Io(ref e)) if e.kind() == io::ErrorKind::TimedOut),
        "{err}"
    );
    server.join().unwrap();
}

#[test]
fn a_hello_that_another_process_writes_is_refused_with_peer() {
    let tmp = Tmp::new();
    let rig = start(&tmp, &this_program());
    let client = raw_client(&tmp);
    // Time for the first look, which this program passes.
    std::thread::sleep(Duration::from_millis(300));
    let hello = Message::Hello {
        version: PROTOCOL_VERSION,
    };
    another_process_writes(&tmp, &client, &hello);
    assert_eq!(rig.refused.recv_timeout(SOON), Ok("peer"));
    assert!(rig.connected.try_recv().is_err());
}

#[test]
fn a_welcome_that_another_process_writes_is_refused_with_peer() {
    let tmp = Tmp::new();
    let home = Tmp(tmp.0.join("writer"));
    std::fs::create_dir(&home.0).unwrap();
    let (done, wait) = mpsc::channel::<()>();
    let server = raw_server(&tmp, move |mut s| {
        // The client's hello comes after its first look.
        read_frame(&mut s).unwrap();
        let welcome = Message::Welcome {
            version: PROTOCOL_VERSION,
        };
        another_process_writes(&home, &s, &welcome);
        // The other process stays the last user of the socket.
        let _ = wait.recv_timeout(SOON);
    });
    let err = connect_client(&tmp.name(), &this_program()).err().unwrap();
    assert!(matches!(err, PipeError::Refused("peer")), "{err}");
    drop(done);
    server.join().unwrap();
}

#[test]
fn the_fifth_client_is_closed_and_a_freed_place_is_taken() {
    let tmp = Tmp::new();
    let rig = start(&tmp, &this_program());
    let mut clients: Vec<_> = (0..MAX_CLIENTS)
        .map(|_| connect_client(&tmp.name(), &this_program()).unwrap())
        .collect();
    for _ in 0..MAX_CLIENTS {
        rig.connected.recv_timeout(SOON).unwrap();
    }
    let fifth = connect_client(&tmp.name(), &this_program()).err().unwrap();
    // A full server is not a refused peer.
    assert!(!matches!(fifth, PipeError::Refused(_)), "{fifth}");
    assert!(rig.refused.try_recv().is_err());
    assert!(rig.connected.try_recv().is_err());

    clients.pop();
    let end = Instant::now() + SOON;
    loop {
        match connect_client(&tmp.name(), &this_program()) {
            Ok(c) => break clients.push(c),
            Err(e) => assert!(Instant::now() < end, "{e}"),
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_socket_path_that_does_not_fit_is_refused_and_nothing_is_made() {
    // The room is the system's own.
    assert_eq!(
        std::mem::size_of::<libc::sockaddr_un>()
            - std::mem::offset_of!(libc::sockaddr_un, sun_path),
        SOCKET_PATH_BYTES
    );
    // With its zero byte: 103 bytes of path fit, 104 do not.
    let folder = |len: usize| PathBuf::from(format!("/{}", "a".repeat(len - 2 - SOCKET.len())));
    let fits = socket_path(&folder(SOCKET_PATH_BYTES - 1)).unwrap();
    assert_eq!(fits.as_os_str().len(), SOCKET_PATH_BYTES - 1);
    assert_eq!(word(socket_path(&folder(SOCKET_PATH_BYTES))), "path");
    assert_eq!(word(socket_path(Path::new("relative"))), "path");

    let tmp = Tmp::new();
    let long = tmp.0.join("x".repeat(90)).join("agent");
    let long = long.to_str().unwrap();
    assert_eq!(word(Server::bind(long, &this_program())), "path");
    let err = connect_client(long, &this_program()).err().unwrap();
    assert!(
        matches!(err, PipeError::Io(ref e) if e.to_string() == "path"),
        "{err}"
    );
    assert_eq!(std::fs::read_dir(&tmp.0).unwrap().count(), 0);
}

/// The listener of a server on the socket: what every test here binds.
fn listener(server: &Server) -> &UnixListener {
    match &server.door {
        Door::Socket { listener, .. } => listener,
        #[cfg(target_os = "macos")]
        Door::Signed(_) => panic!("a test build has no team"),
    }
}

/// The server's end of one connection, held open.
fn connected_pair(tmp: &Tmp) -> (Server, Arc<PipeStream>, PipeStream) {
    let server = Server::bind(&tmp.name(), &this_program()).unwrap();
    let accept = listener(&server).try_clone().unwrap();
    let thread = std::thread::spawn(move || {
        let (s, _) = accept.accept().unwrap();
        let stream = PipeStream::new(s, None).unwrap();
        read_frame(&mut &stream).unwrap();
        let welcome = Message::Welcome {
            version: PROTOCOL_VERSION,
        };
        write_frame(&mut &stream, &welcome).unwrap();
        stream
    });
    let client = connect_client(&tmp.name(), &this_program()).unwrap();
    (server, client, thread.join().unwrap())
}

fn descriptors(server: &Server, client: &PipeStream, accepted: &PipeStream) -> [RawFd; 4] {
    [
        listener(server).as_raw_fd(),
        server._lock.as_raw_fd(),
        client.fd(),
        accepted.fd(),
    ]
}

#[test]
fn every_descriptor_closes_on_exec_and_no_socket_raises_sigpipe() {
    let tmp = Tmp::new();
    let (server, client, accepted) = connected_pair(&tmp);
    for fd in descriptors(&server, &client, &accepted) {
        // SAFETY: F_GETFD takes no value.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0, "{fd}");
    }
    for fd in [client.fd(), accepted.fd()] {
        let mut on: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: the value is one int and `len` is its size.
        let done = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_NOSIGPIPE,
                std::ptr::addr_of_mut!(on).cast(),
                &mut len,
            )
        };
        assert!(done == 0 && on != 0, "{fd}");
    }
}

/// True when a shell that this process starts has `fd` open.
fn a_child_has(fd: RawFd) -> bool {
    let seen = Command::new("/bin/sh")
        .args(["-c", "[ -e \"/dev/fd/$1\" ]", "sh"])
        .arg(fd.to_string())
        .status()
        .unwrap();
    seen.success()
}

#[test]
fn a_child_process_does_not_get_the_link() {
    let tmp = Tmp::new();
    let (server, client, accepted) = connected_pair(&tmp);
    // The control: a descriptor without close-on-exec is seen, so the check
    // can fail.
    let plain = File::open("/dev/null").unwrap();
    // SAFETY: dup gives a new descriptor without close-on-exec, and it is
    // owned at once.
    let copy = unsafe { OwnedFd::from_raw_fd(libc::dup(plain.as_raw_fd())) };
    assert!(a_child_has(copy.as_raw_fd()));
    for fd in descriptors(&server, &client, &accepted) {
        assert!(!a_child_has(fd), "{fd}");
    }
}

#[test]
fn the_folder_is_under_the_home_folder() {
    let got = folder_for(Some("/Users/someone".into())).unwrap();
    assert_eq!(got, "/Users/someone/.626labs/agent");
    for home in [None, Some(""), Some("relative/home")] {
        assert_eq!(word(folder_for(home.map(Into::into))), "home", "{home:?}");
    }
}

#[test]
fn same_path_follows_links_and_needs_both_to_be_there() {
    let tmp = Tmp::new();
    let link = tmp.0.join("link");
    std::os::unix::fs::symlink(another_program(), &link).unwrap();
    assert!(same_path(&link, another_program()));
    assert!(!same_path(&this_program(), another_program()));
    let gone = tmp.0.join("gone");
    assert!(!same_path(&gone, &gone));
}

fn expected(own: &str, wanted: Role) -> Result<PathBuf, &'static str> {
    expected_program(Path::new(own), wanted)
}

#[test]
fn the_other_program_beside_it_outside_any_app() {
    let dir = "/Users/someone/repo/target/debug";
    assert_eq!(
        expected(&format!("{dir}/terminal"), Role::Agent),
        Ok(format!("{dir}/agent").into())
    );
    assert_eq!(
        expected(&format!("{dir}/agent"), Role::Terminal),
        Ok(format!("{dir}/terminal").into())
    );
}

#[test]
fn the_other_program_of_the_same_bundle() {
    for app in [
        "/Applications/Terminal 626.app",
        "/Users/someone/My Apps é/Terminal 626.app",
    ] {
        let terminal = format!("{app}/Contents/MacOS/terminal");
        let agent = format!("{app}/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent");
        assert_eq!(expected(&terminal, Role::Agent), Ok(PathBuf::from(&agent)));
        assert_eq!(expected(&agent, Role::Terminal), Ok(terminal.into()));
    }
}

#[test]
fn a_bundle_never_gives_a_program_of_another_one_or_of_a_plain_folder() {
    let one = expected("/x/One.app/Contents/MacOS/terminal", Role::Agent).unwrap();
    let two = expected("/x/Two.app/Contents/MacOS/terminal", Role::Agent).unwrap();
    let fake = expected("/x/Fake.app/Contents/MacOS/terminal", Role::Agent).unwrap();
    assert!(one.starts_with("/x/One.app") && two.starts_with("/x/Two.app"));
    assert!(fake.starts_with("/x/Fake.app"));
    assert!(one != two && one != fake);
    // Not the program that sits beside it in the same folder.
    assert_ne!(one, Path::new("/x/One.app/Contents/MacOS/agent"));
}

#[test]
fn a_program_in_another_place_is_refused() {
    let helper = "Contents/Helpers/626 Labs Agent.app/Contents/MacOS";
    for (own, wanted) in [
        // An Agent that is no helper of an app.
        ("/x/A.app/Contents/MacOS/agent".to_owned(), Role::Terminal),
        (
            "/x/A.app/Contents/Resources/agent".to_owned(),
            Role::Terminal,
        ),
        ("/x/A.app/Contents/Helpers/agent".to_owned(), Role::Terminal),
        (
            "/x/A.app/Contents/Helpers/Other.app/Contents/MacOS/agent".to_owned(),
            Role::Terminal,
        ),
        (
            "/x/A.app/Contents/PlugIns/626 Labs Agent.app/Contents/MacOS/agent".to_owned(),
            Role::Terminal,
        ),
        (format!("/x/folder/{helper}/agent"), Role::Terminal),
        (
            "/x/626 Labs Agent.app/Contents/MacOS/agent".to_owned(),
            Role::Terminal,
        ),
        // A Terminal that is not the program of its app.
        (
            "/x/A.app/Contents/Resources/terminal".to_owned(),
            Role::Agent,
        ),
        ("/x/A.app/terminal".to_owned(), Role::Agent),
        ("/x/A.APP/Contents/Helpers/terminal".to_owned(), Role::Agent),
        // The asking program is not the other one.
        ("/x/debug/agent".to_owned(), Role::Agent),
        ("/x/debug/cmd".to_owned(), Role::Terminal),
    ] {
        assert_eq!(expected(&own, wanted), Err("layout"), "{own}");
    }
    for own in [
        "/x/A.app/Contents/MacOS/../MacOS/terminal",
        "/x/debug/../terminal",
        "debug/terminal",
        "",
    ] {
        assert_eq!(expected(own, Role::Agent), Err("path"), "{own}");
    }
}

#[test]
fn a_sibling_is_named_as_on_windows_and_no_other_name_is_taken() {
    assert_eq!(word(sibling_exe("cmd.exe")), "layout");
    assert_eq!(word(sibling_exe("")), "layout");
    // This test program is neither of the two.
    assert_eq!(word(sibling_exe("agent.exe")), "layout");
}

/// A real tree for each layout, and the wrong ones.
#[test]
fn each_layout_on_disk_names_the_other_program() {
    let tmp = Tmp::new();
    let root = std::fs::canonicalize(&tmp.0).unwrap();
    let make = |path: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        file
    };
    let app = "Applications/Terminal 626.app/Contents";
    let terminal = make(&format!("{app}/MacOS/terminal"));
    let agent = make(&format!(
        "{app}/Helpers/626 Labs Agent.app/Contents/MacOS/agent"
    ));
    assert_eq!(sibling_from(&terminal, Role::Agent).unwrap(), agent);
    assert_eq!(sibling_from(&agent, Role::Terminal).unwrap(), terminal);
    let dev_terminal = make("debug/terminal");
    let dev_agent = make("debug/agent");
    assert_eq!(sibling_from(&dev_terminal, Role::Agent).unwrap(), dev_agent);
    assert_eq!(
        sibling_from(&dev_agent, Role::Terminal).unwrap(),
        dev_terminal
    );
    // A link in the path is resolved first, to a program and to an app.
    std::os::unix::fs::symlink(&agent, root.join("agent")).unwrap();
    assert_eq!(
        sibling_from(&root.join("agent"), Role::Terminal).unwrap(),
        terminal
    );
    std::os::unix::fs::symlink(root.join("Applications"), root.join("apps")).unwrap();
    let through = root.join("apps/Terminal 626.app/Contents/MacOS/terminal");
    assert_eq!(sibling_from(&through, Role::Agent).unwrap(), agent);
    // A link that leads out of the bundle takes the bundle's answer with it.
    let outside = make("elsewhere/agent");
    let linked = root.join("Other.app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS");
    std::fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(&outside, linked.join("agent")).unwrap();
    assert_eq!(
        sibling_from(&linked.join("agent"), Role::Terminal).unwrap(),
        root.join("elsewhere/terminal")
    );
    // The helper of another app never gives this app's Terminal.
    let other = make("Two.app/Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent");
    assert_eq!(
        sibling_from(&other, Role::Terminal).unwrap(),
        root.join("Two.app/Contents/MacOS/terminal")
    );
    // A helper that is in no app.
    let loose = make("626 Labs Agent.app/Contents/MacOS/agent");
    assert!(sibling_from(&loose, Role::Terminal).is_err());
}

#[test]
fn installed_is_a_bundle_in_one_of_the_two_applications_folders() {
    let home = Some(Path::new("/Users/someone"));
    let helper = "Contents/Helpers/626 Labs Agent.app/Contents/MacOS/agent";
    for app in [
        "/Applications/Terminal 626.app",
        "/Users/someone/Applications/Terminal 626.app",
    ] {
        for own in [
            format!("{app}/{helper}"),
            format!("{app}/Contents/MacOS/terminal"),
        ] {
            assert_eq!(outer_bundle(Path::new(&own)), Some(app.into()), "{own}");
            let got = installed_bundle(Path::new(&own), home);
            assert_eq!(got, Some(app.into()), "{own}");
        }
    }
    for app in [
        "/Users/someone/repo/target/package-mac/Terminal 626.app",
        "/Users/someone/Downloads/Terminal 626.app",
        "/private/var/folders/ab/cd/T/AppTranslocation/12AB/d/Terminal 626.app",
        "/Users/another/Applications/Terminal 626.app",
        "/ApplicationsX/Terminal 626.app",
        "/Applications/Folder.app/Terminal 626.app",
    ] {
        let own = format!("{app}/{helper}");
        assert_eq!(installed_bundle(Path::new(&own), home), None, "{own}");
    }
    for own in ["/Applications/debug/agent", "/Applications/debug/terminal"] {
        assert_eq!(outer_bundle(Path::new(own)), None, "{own}");
    }
    let own = format!("/Users/someone/Applications/A.app/{helper}");
    assert_eq!(installed_bundle(Path::new(&own), None), None);
}

#[test]
fn the_trust_line_names_the_transport() {
    assert_eq!(trust_line_for(None), "pipe trust: socket (no team)");
    assert_eq!(
        trust_line_for(Some("ABCDE12345")),
        "pipe trust: xpc, team ABCDE12345"
    );
    // A test build is given no team, so its line is the socket's.
    assert_eq!(trust_line(), "pipe trust: socket (no team)");
    assert_eq!(trust_report(), "pipe trust: socket (no team)");
}

/// A build with a team must have no path to the socket. Each of the two ways
/// in asks for the team first and returns from inside that branch.
#[cfg(target_os = "macos")]
#[test]
fn a_build_with_a_team_never_reaches_the_socket() {
    let code = include_str!("../unix.rs").replace('\r', "");
    let body = |from: &str| {
        let at = code.find(from).unwrap_or_else(|| panic!("{from}"));
        let rest = &code[at..];
        rest[..rest.find("\n}\n").unwrap()].to_owned()
    };
    let bind = body("    pub fn bind(folder: &str, expected_peer: &Path)");
    let team = bind.find("if let Some(team) = signed::team() {").unwrap();
    let back = bind.find("return Ok(Server {").unwrap();
    let socket = bind.find("socket_path(folder)").unwrap();
    assert!(team < back && back < socket, "{bind}");
    // Inside the branch, a failure leaves with `?`: there is no way on.
    assert!(bind[team..socket].contains("signed::listen(folder, team)?"));
    assert!(!bind[team..socket].contains("listen_at"));

    let connect = body("pub fn connect_client(");
    let team = connect
        .find("if let Some(team) = signed::team() {")
        .unwrap();
    let back = connect.find("return signed::connect(team)").unwrap();
    let socket = connect.find("connect_within(").unwrap();
    assert!(team < back && back < socket, "{connect}");
}
