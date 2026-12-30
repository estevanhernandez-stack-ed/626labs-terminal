//! The Unix transport: a Unix domain socket in the Agent home that only the
//! current user can reach, with a check of the program on the other end. It
//! has the shape of `win.rs`, and each rule there has its form here.
//!
//! A macOS build that carries a signing identity does not use the socket. Its
//! [`Server`] and [`connect_client`] go to the XPC transport (`signed.rs`,
//! `xpc.rs`), which holds each program to its signature, and nothing below
//! about the socket's peer applies to it. The socket is the transport of a
//! build with no team: a developer's build, the tests and the smoke runs.
//!
//! Where: `pipe.sock` in the Agent home (`~/.626labs/agent`), with
//! `pipe.lock` beside it. What Windows calls the pipe name is that folder.
//! Every function takes it as an argument; `pipe_name` alone reads `HOME`.
//!
//! The folder: the server makes it when it is missing (mode 0700, and
//! `.626labs` above it too). It refuses a folder that is a link, is not the
//! user's or is open to group or other, and it changes nothing on a folder
//! that is there. The client makes nothing.
//!
//! One server: it holds an `flock` on `pipe.lock` for its life, and only with
//! that lock does it remove the socket of a dead server.
//!
//! The peer, on both ends, before any byte: the same user (`getpeereid`), and
//! the program of its process (`LOCAL_PEERPID`, then `proc_pidpath`) must be
//! the expected one. The kernel names the process that last used the socket,
//! not the one that opened it. So each side looks again after the hello or
//! the welcome, and the peer's audit token must be the one seen before. That
//! refuses a greeting from a second process that is still the last user, an
//! `exec` between the two looks, and a process id that went to a new process.
//! A refused peer is dropped and reported with a fixed word; its path is
//! never logged.
//!
//! What this does not stop: a process of the same user that means to pass.
//! It can write the hello, keep the socket in a helper and then `exec` the
//! real program. Both looks see the real program, and the helper talks from
//! then on. It has to hold up the first look until the `exec` is done, which
//! it can do to a process of its own user. Windows has no `exec` and fixes
//! the process at the connect, so this check is weaker than the one in
//! `win.rs`. Code that runs as the user can already write the Agent's own
//! files. The check stops another user, and a program that just opens the
//! socket.

use crate::protocol::{read_frame, write_frame, Message, PROTOCOL_VERSION};
use crate::{PipeError, HELLO_WAIT, MAX_CLIENTS};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const SOCKET: &str = "pipe.sock";
const LOCK: &str = "pipe.lock";
/// The room for a socket's path on macOS (`sun_path`), with its zero byte.
const SOCKET_PATH_BYTES: usize = 104;
const BACKLOG: libc::c_int = 16;
/// The Agent's helper app inside the Terminal's bundle.
const AGENT_HELPER: &str = "626 Labs Agent.app";

fn refusal(word: &'static str) -> io::Error {
    io::Error::other(word)
}

/// The Agent home under a home folder. The same folder as the Agent's
/// `paths::agent_home_dir`, and a test there holds the two together.
pub fn folder_in(home: &Path) -> PathBuf {
    home.join(".626labs").join("agent")
}

fn folder_for(home: Option<std::ffi::OsString>) -> io::Result<String> {
    home.map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .and_then(|h| folder_in(&h).into_os_string().into_string().ok())
        .ok_or_else(|| refusal("home"))
}

/// The folder both programs use on this machine for this user.
pub fn pipe_name() -> io::Result<String> {
    folder_for(std::env::var_os("HOME"))
}

// ---- Which program is expected.

/// The program that is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Agent,
    Terminal,
}

impl Role {
    fn file(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Terminal => "terminal",
        }
    }
}

fn is_app(name: &std::ffi::OsStr) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

fn named(path: &Path, name: &str) -> bool {
    path.file_name().is_some_and(|n| n == name)
}

/// The `.app` whose `Contents/MacOS` is `dir`, if it is one.
fn app_of(dir: &Path) -> Option<&Path> {
    let contents = dir.parent()?;
    let app = contents.parent()?;
    let fits = named(dir, "MacOS") && named(contents, "Contents") && is_app(app.file_name()?);
    fits.then_some(app)
}

/// Where the `wanted` program is, seen from `own`, the path of the other one.
/// Text only, on a canonical path. There are two layouts and no other: both
/// programs in one folder outside any app, or the Terminal as the program of
/// an app and the Agent in its helper app. A path inside an app never gives a
/// program outside that app. The words are `path` and `layout`.
pub fn expected_program(own: &Path, wanted: Role) -> Result<PathBuf, &'static str> {
    let plain = own.is_absolute()
        && own
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    if !plain {
        return Err("path");
    }
    let other = match wanted {
        Role::Agent => Role::Terminal,
        Role::Terminal => Role::Agent,
    };
    if !named(own, other.file()) {
        return Err("layout");
    }
    let dir = own.parent().ok_or("layout")?;
    if !dir.components().any(|c| is_app(c.as_os_str())) {
        return Ok(dir.join(wanted.file()));
    }
    let app = app_of(dir).ok_or("layout")?;
    match wanted {
        Role::Agent => Ok(app
            .join("Contents/Helpers")
            .join(AGENT_HELPER)
            .join("Contents/MacOS")
            .join(wanted.file())),
        Role::Terminal => {
            let helpers = app.parent().ok_or("layout")?;
            let contents = helpers.parent().ok_or("layout")?;
            let outer = contents.parent().ok_or("layout")?;
            let fits = named(app, AGENT_HELPER)
                && named(helpers, "Helpers")
                && named(contents, "Contents")
                && outer.file_name().is_some_and(is_app);
            if !fits {
                return Err("layout");
            }
            Ok(outer.join("Contents/MacOS").join(wanted.file()))
        }
    }
}

/// The app that holds both programs, seen from either one in the bundle
/// layout. None in one folder and for every other place. Text only.
pub fn outer_bundle(own: &Path) -> Option<PathBuf> {
    let terminal = match expected_program(own, Role::Terminal) {
        Ok(found) => found,
        Err(_) => expected_program(own, Role::Agent)
            .ok()
            .map(|_| own.to_owned())?,
    };
    app_of(terminal.parent()?).map(Path::to_owned)
}

/// The bundle of `own` when it is installed: in `/Applications` or in the
/// `Applications` folder of `home`, the two places the installer offers. A
/// build folder, a download and a translocated copy are not. The update
/// library takes the first `.app/` of the path for the bundle, so that one
/// must be this bundle. Text only, on a canonical path.
pub fn installed_bundle(own: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let app = outer_bundle(own)?;
    let in_home = home
        .filter(|h| h.is_absolute())
        .is_some_and(|h| app.starts_with(h.join("Applications")));
    let text = own.to_str()?;
    let first = &text[..text.find(".app/")? + ".app".len()];
    let fits = (app.starts_with("/Applications") || in_home) && Path::new(first) == app;
    fits.then_some(app)
}

/// [`installed_bundle`] of the running program.
pub fn running_installed() -> Option<PathBuf> {
    let own = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    installed_bundle(&own, home.as_deref())
}

/// The path of the other program, seen from the running one. The callers name
/// it as on Windows (`agent.exe`, `terminal.exe`); the `.exe` is dropped.
/// Whether the file is there is the caller's question.
pub fn sibling_exe(file: &str) -> io::Result<PathBuf> {
    let wanted = match file.strip_suffix(".exe").unwrap_or(file) {
        "agent" => Role::Agent,
        "terminal" => Role::Terminal,
        _ => return Err(refusal("layout")),
    };
    sibling_from(&std::env::current_exe()?, wanted)
}

/// [`expected_program`] for a program path as the system gave it: links are
/// resolved first.
fn sibling_from(own: &Path, wanted: Role) -> io::Result<PathBuf> {
    let own = std::fs::canonicalize(own)?;
    expected_program(&own, wanted).map_err(refusal)
}

/// True when both paths resolve to the same file: canonical, as the disk
/// gives them. A path that does not resolve never matches.
pub fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

// ---- The folder, the lock and the socket.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Folder,
    Link,
    Socket,
    File,
    Other,
}

/// What is at a path, the link itself and never where it leads.
#[derive(Debug, Clone, Copy)]
struct Found {
    kind: Kind,
    uid: u32,
    mode: u32,
}

fn look(path: &Path) -> io::Result<Found> {
    let meta = std::fs::symlink_metadata(path)?;
    let t = meta.file_type();
    let kind = if t.is_symlink() {
        Kind::Link
    } else if t.is_dir() {
        Kind::Folder
    } else if t.is_socket() {
        Kind::Socket
    } else if t.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    Ok(Found {
        kind,
        uid: meta.uid(),
        mode: meta.mode() & 0o7777,
    })
}

/// The Agent home: the user's folder, with no bit for group or other.
fn home_ok(f: Found, me: u32) -> bool {
    f.kind == Kind::Folder && f.uid == me && f.mode & 0o077 == 0
}

/// `.626labs`: the user's folder that nobody else may write in.
fn parent_ok(f: Found, me: u32) -> bool {
    f.kind == Kind::Folder && f.uid == me && f.mode & 0o022 == 0
}

/// A socket that a dead server of this user may have left.
fn stale_ok(f: Found, me: u32) -> bool {
    f.kind == Kind::Socket && f.uid == me
}

/// The effective user id of this process.
fn me() -> u32 {
    // SAFETY: geteuid takes nothing and cannot fail.
    unsafe { libc::geteuid() }
}

fn make_folder(dir: &Path) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

/// Makes the Agent home and `.626labs` above it when they are missing, both
/// with mode 0700, and checks both. A folder that is there is not changed.
/// The words are `parent` and `folder`.
pub fn make_home(folder: &Path) -> io::Result<()> {
    let parent = folder.parent().ok_or_else(|| refusal("parent"))?;
    make_folder(parent)?;
    // Before the folder is made, so nothing is made through a link.
    if !parent_ok(look(parent)?, me()) {
        return Err(refusal("parent"));
    }
    make_folder(folder)?;
    if !home_ok(look(folder)?, me()) {
        return Err(refusal("folder"));
    }
    Ok(())
}

/// The socket's path in `folder`. It must fit the address that the system
/// takes: a longer one is refused with `path`, never cut short.
fn socket_path(folder: &Path) -> io::Result<PathBuf> {
    let path = folder.join(SOCKET);
    let bytes = path.as_os_str().as_bytes();
    if !folder.is_absolute() || bytes.len() >= SOCKET_PATH_BYTES || bytes.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path"));
    }
    Ok(path)
}

/// Opens `pipe.lock` and takes it. `taken` when another server holds it,
/// `lock` when the name is not a plain file of this user. The system releases
/// it when the file closes or the process ends.
fn take_lock(folder: &Path) -> io::Result<File> {
    // The standard library opens every file close-on-exec.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(folder.join(LOCK))
        .map_err(|_| refusal("lock"))?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != me() {
        return Err(refusal("lock"));
    }
    // SAFETY: flock acts on a descriptor that `file` keeps open.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let e = io::Error::last_os_error();
        return Err(if e.kind() == io::ErrorKind::WouldBlock {
            io::Error::new(io::ErrorKind::AddrInUse, "taken")
        } else {
            e
        });
    }
    Ok(file)
}

/// Removes what a dead server left at the socket's name. Call it only with
/// the lock held. Anything but a socket of this user stays, with `socket`.
fn clear_stale(path: &Path) -> io::Result<()> {
    match look(path) {
        Ok(f) if stale_ok(f, me()) => std::fs::remove_file(path),
        Ok(_) => Err(refusal("socket")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Binds, sets the socket to 0600 and only then listens. The standard library
/// binds and listens in one call, so this is by hand.
///
/// Between `bind` and `chmod` the file has the mode that the process umask
/// gives. No other user can reach it, because the folder above it is 0700
/// (checked by the caller), and it takes no connection before `listen`. The
/// umask is not changed: it is shared by all threads of the Agent, and a file
/// or folder made meanwhile would get the wrong mode.
fn listen_at(path: &Path) -> io::Result<UnixListener> {
    // SAFETY: sockaddr_un is plain numbers, and all zero is a value of it.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let bytes = path.as_os_str().as_bytes();
    if bytes.len() >= address.sun_path.len() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path"));
    }
    for (to, from) in address.sun_path.iter_mut().zip(bytes) {
        *to = *from as libc::c_char;
    }
    // SAFETY: socket takes three numbers and gives a new descriptor or -1.
    let raw = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is open and nothing else owns it.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // macOS cannot ask for close-on-exec in the call that makes the socket.
    // SAFETY: F_SETFD takes one number.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let size = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    // SAFETY: `address` lives over the call and `size` is its size.
    let bound = unsafe { libc::bind(fd.as_raw_fd(), std::ptr::addr_of!(address).cast(), size) };
    if bound != 0 {
        return Err(io::Error::last_os_error());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    // SAFETY: listen takes two numbers.
    if unsafe { libc::listen(fd.as_raw_fd(), BACKLOG) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(UnixListener::from(fd))
}

// ---- The peer.

/// The peer's audit token, as the kernel gave it. It is compared whole and
/// never read apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen([u8; 32]);

/// Why a peer did not pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum No {
    /// The other end closed before it could be looked at.
    Gone,
    /// It is not the user's, or not the expected program.
    Refused,
}

impl From<No> for PipeError {
    fn from(why: No) -> Self {
        match why {
            No::Gone => Self::Io(io::ErrorKind::ConnectionAborted.into()),
            No::Refused => Self::Refused("peer"),
        }
    }
}

#[cfg(target_os = "macos")]
mod peer {
    use super::{me, same_path, No, Seen};
    use std::ffi::OsStr;
    use std::io;
    use std::os::fd::RawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    fn gone_or_refused() -> No {
        if io::Error::last_os_error().raw_os_error() == Some(libc::ENOTCONN) {
            No::Gone
        } else {
            No::Refused
        }
    }

    /// One local socket option that fills exactly `N` bytes.
    fn option<const N: usize>(fd: RawFd, name: libc::c_int) -> Result<[u8; N], No> {
        let mut out = [0u8; N];
        let mut len = N as libc::socklen_t;
        // SAFETY: `out` has room for `len` bytes and both live over the call.
        let done = unsafe {
            libc::getsockopt(fd, libc::SOL_LOCAL, name, out.as_mut_ptr().cast(), &mut len)
        };
        if done != 0 {
            return Err(gone_or_refused());
        }
        if len as usize != N {
            return Err(No::Refused);
        }
        Ok(out)
    }

    fn same_user(fd: RawFd) -> Result<(), No> {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: both pointers are to locals that live over the call.
        if unsafe { libc::getpeereid(fd, &mut uid, &mut gid) } != 0 {
            return Err(gone_or_refused());
        }
        if uid != me() {
            return Err(No::Refused);
        }
        Ok(())
    }

    fn token(fd: RawFd) -> Result<Seen, No> {
        option::<32>(fd, libc::LOCAL_PEERTOKEN).map(Seen)
    }

    /// The program file of process `pid`.
    fn program(pid: libc::pid_t) -> Option<PathBuf> {
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the length given is the length of `buf`.
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
        Some(PathBuf::from(OsStr::from_bytes(buf.get(..n)?)))
    }

    /// The peer is this user's and runs `expected`.
    pub fn check(fd: RawFd, expected: &Path) -> Result<Seen, No> {
        same_user(fd)?;
        let seen = token(fd)?;
        let pid = libc::pid_t::from_ne_bytes(option::<4>(fd, libc::LOCAL_PEERPID)?);
        let program = program(pid).ok_or(No::Refused)?;
        // The same token after the path: the path is of that process.
        if !same_path(&program, expected) || token(fd)? != seen {
            return Err(No::Refused);
        }
        Ok(seen)
    }

    pub fn still(fd: RawFd, seen: Seen) -> bool {
        token(fd) == Ok(seen)
    }
}

/// No way to name the peer's program here, so every peer is refused. The port
/// is for macOS; another Unix gets its own look when it is built.
#[cfg(not(target_os = "macos"))]
mod peer {
    use super::{No, Seen};
    use std::os::fd::RawFd;
    use std::path::Path;

    pub fn check(_fd: RawFd, _expected: &Path) -> Result<Seen, No> {
        Err(No::Refused)
    }

    pub fn still(_fd: RawFd, _seen: Seen) -> bool {
        false
    }
}

/// A write to a peer that went away gives an error and no signal. The
/// standard library sets this on a socket that it makes, but not on one
/// accepted from a listener made by hand.
fn no_sigpipe(socket: &UnixStream) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let on: libc::c_int = 1;
        // SAFETY: the value is one int and lives over the call.
        let done = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_NOSIGPIPE,
                std::ptr::addr_of!(on).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = socket;
    Ok(())
}

// ---- The stream.

/// One of the server's [`MAX_CLIENTS`] places.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    /// Only the accept loop takes a place, so the count cannot pass the limit.
    fn take(count: &Arc<AtomicUsize>) -> Option<Slot> {
        if count.load(Ordering::SeqCst) >= MAX_CLIENTS {
            return None;
        }
        count.fetch_add(1, Ordering::SeqCst);
        Some(Slot(Arc::clone(count)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One end of the pipe. Reads and writes may run on different threads. As on
/// Windows, a read can have a time limit and a write has none.
pub struct PipeStream {
    link: Link,
    /// The server's place, freed after the socket above is closed.
    _slot: Option<Slot>,
}

/// What a stream runs on.
enum Link {
    Socket(UnixStream),
    /// The stream of a signed build, which keeps its own place.
    #[cfg(target_os = "macos")]
    Signed(Arc<crate::xpc::Stream>),
}

impl PipeStream {
    fn new(socket: UnixStream, slot: Option<Slot>) -> io::Result<Self> {
        no_sigpipe(&socket)?;
        Ok(Self {
            link: Link::Socket(socket),
            _slot: slot,
        })
    }

    #[cfg(target_os = "macos")]
    fn signed(stream: Arc<crate::xpc::Stream>) -> Self {
        Self {
            link: Link::Signed(stream),
            _slot: None,
        }
    }

    /// The socket, for the look at its peer. A signed stream has none, and
    /// the number it gives makes every such look refuse.
    fn fd(&self) -> RawFd {
        match &self.link {
            Link::Socket(socket) => socket.as_raw_fd(),
            #[cfg(target_os = "macos")]
            Link::Signed(_) => -1,
        }
    }

    fn limit_reads(&self, t: Option<Duration>) -> io::Result<()> {
        match &self.link {
            // The system takes no zero time.
            Link::Socket(socket) => {
                socket.set_read_timeout(t.map(|d| d.max(Duration::from_millis(1))))
            }
            #[cfg(target_os = "macos")]
            Link::Signed(stream) => {
                stream.set_read_timeout(t);
                Ok(())
            }
        }
    }

    /// `None` waits for ever.
    pub fn set_read_timeout(&self, t: Option<Duration>) {
        // It fails only when the other end has closed, and then a read ends.
        let _ = self.limit_reads(t);
    }

    fn read_some(&self, buf: &mut [u8]) -> io::Result<usize> {
        let socket = match &self.link {
            Link::Socket(socket) => socket,
            #[cfg(target_os = "macos")]
            Link::Signed(stream) => return (&**stream).read(buf),
        };
        match (&*socket).read(buf) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Err(io::ErrorKind::TimedOut.into()),
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => Ok(0),
            other => other,
        }
    }

    fn write_some(&self, buf: &[u8]) -> io::Result<usize> {
        match &self.link {
            Link::Socket(socket) => (&*socket).write(buf),
            #[cfg(target_os = "macos")]
            Link::Signed(stream) => (&**stream).write(buf),
        }
    }
}

impl Read for &PipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_some(buf)
    }
}

impl Write for &PipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_some(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for PipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_some(buf)
    }
}

impl Write for PipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_some(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// ---- The server and the client.

/// What the server calls when a client passed both checks and said hello.
pub type OnConnected = Arc<dyn Fn(Arc<PipeStream>) + Send + Sync>;
/// What the server calls when it refuses a client. The word is fixed.
pub type OnRefused = Arc<dyn Fn(&'static str) + Send + Sync>;

pub struct Server {
    door: Door,
    /// Held for the server's life: closing it releases the lock.
    _lock: File,
    hello_wait: Duration,
}

/// What a server listens on.
enum Door {
    Socket {
        listener: UnixListener,
        socket: PathBuf,
        /// The device and file number of the socket this server made.
        made: (u64, u64),
        expected_peer: PathBuf,
    },
    /// The listener of a signed build. It makes no socket.
    #[cfg(target_os = "macos")]
    Signed(crate::xpc::Listener),
}

impl Server {
    /// Takes the folder's lock and listens. Fails when another server holds
    /// the lock, so a second server is never silent.
    ///
    /// In a signed build the peer is named by its signature, and
    /// `expected_peer` is not looked at. The lock is the same.
    pub fn bind(folder: &str, expected_peer: &Path) -> io::Result<Server> {
        let folder = Path::new(folder);
        #[cfg(target_os = "macos")]
        if let Some(team) = signed::team() {
            make_home(folder)?;
            let lock = take_lock(folder)?;
            return Ok(Server {
                door: Door::Signed(signed::listen(folder, team)?),
                _lock: lock,
                hello_wait: HELLO_WAIT,
            });
        }
        // First, so a path that cannot work makes nothing.
        let socket = socket_path(folder)?;
        make_home(folder)?;
        let lock = take_lock(folder)?;
        clear_stale(&socket)?;
        let listener = listen_at(&socket)?;
        let meta = std::fs::symlink_metadata(&socket)?;
        Ok(Server {
            door: Door::Socket {
                listener,
                socket,
                made: (meta.dev(), meta.ino()),
                expected_peer: expected_peer.to_owned(),
            },
            _lock: lock,
            hello_wait: HELLO_WAIT,
        })
    }

    /// Accepts clients for ever, one thread each. Blocks the caller: run it on
    /// a background thread. A client over the limit is closed with no word,
    /// as Windows refuses it with a busy pipe and no log line.
    pub fn serve(self, on_connected: OnConnected, on_refused: OnRefused) {
        let (listener, expected_peer) = match &self.door {
            Door::Socket {
                listener,
                expected_peer,
                ..
            } => (listener, expected_peer),
            #[cfg(target_os = "macos")]
            Door::Signed(listener) => {
                let ok: crate::xpc::OnConnected =
                    Arc::new(move |stream| on_connected(Arc::new(PipeStream::signed(stream))));
                return listener.serve(ok, on_refused);
            }
        };
        let clients = Arc::new(AtomicUsize::new(0));
        loop {
            let Ok((socket, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            };
            let Some(slot) = Slot::take(&clients) else {
                continue;
            };
            let Ok(stream) = PipeStream::new(socket, Some(slot)) else {
                continue;
            };
            let expected = expected_peer.clone();
            let wait = self.hello_wait;
            let (ok, refused) = (Arc::clone(&on_connected), Arc::clone(&on_refused));
            std::thread::spawn(move || serve_client(stream, &expected, wait, ok, refused));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let (socket, made) = match &self.door {
            Door::Socket { socket, made, .. } => (socket, made),
            #[cfg(target_os = "macos")]
            Door::Signed(_) => return,
        };
        // Only the socket this server made. The lock is still held here.
        let ours = std::fs::symlink_metadata(socket)
            .is_ok_and(|m| (m.dev(), m.ino()) == *made && m.file_type().is_socket());
        if ours {
            let _ = std::fs::remove_file(socket);
        }
    }
}

fn serve_client(
    stream: PipeStream,
    expected: &Path,
    wait: Duration,
    ok: OnConnected,
    refused: OnRefused,
) {
    let Ok(seen) = peer::check(stream.fd(), expected) else {
        return refused("peer");
    };
    if stream.limit_reads(Some(wait)).is_err() {
        return refused("handshake");
    }
    match read_frame(&mut &stream) {
        Ok(Message::Hello { version }) if version == PROTOCOL_VERSION => {}
        Ok(Message::Hello { .. }) => return refused("version"),
        _ => return refused("handshake"),
    }
    // The hello may come from another process that holds the socket.
    // See the module comment for what this second look cannot see.
    if !peer::still(stream.fd(), seen) {
        return refused("peer");
    }
    let welcome = Message::Welcome {
        version: PROTOCOL_VERSION,
    };
    if write_frame(&mut &stream, &welcome).is_err() {
        return refused("handshake");
    }
    stream.set_read_timeout(None);
    ok(Arc::new(stream));
}

/// Connects to the server, checks that `expected_server` is the program on the
/// other end, then says hello and waits up to 5 s for the welcome. Nothing is
/// made when the folder or the socket is missing: there is no Agent.
///
/// In a signed build the server is found at the rendezvous and named by its
/// signature. The two arguments are not looked at.
pub fn connect_client(folder: &str, expected_server: &Path) -> Result<Arc<PipeStream>, PipeError> {
    #[cfg(target_os = "macos")]
    if let Some(team) = signed::team() {
        return signed::connect(team).map(|stream| Arc::new(PipeStream::signed(stream)));
    }
    connect_within(folder, expected_server, HELLO_WAIT)
}

// ---- A signed build (macOS).

#[cfg(target_os = "macos")]
mod signed;

/// The argument that starts the Agent's program as the rendezvous.
#[cfg(target_os = "macos")]
pub use signed::RENDEZVOUS_ARG;

/// The argument that makes a program print [`trust_report`] and end.
pub const TRUST_ARG: &str = "--pipe-trust";

/// The line for a build with `team`, or with none.
fn trust_line_for(team: Option<&str>) -> String {
    match team {
        Some(team) => format!("pipe trust: xpc, team {team}"),
        None => "pipe trust: socket (no team)".to_owned(),
    }
}

/// One line that says which transport this build has. The build and release
/// scripts read it, so a release cannot go out with the socket.
pub fn trust_line() -> String {
    #[cfg(target_os = "macos")]
    let team = signed::team();
    #[cfg(not(target_os = "macos"))]
    let team = None;
    trust_line_for(team)
}

/// What a program prints for [`TRUST_ARG`]: [`trust_line`], and in a build
/// with a team two more lines, `agent ` and `terminal ` each with the
/// requirement text that the pipe holds that program to.
pub fn trust_report() -> String {
    #[cfg(target_os = "macos")]
    if let Some((agent, terminal)) = signed::team().and_then(signed::requirements) {
        return format!("{}\nagent {agent}\nterminal {terminal}", trust_line());
    }
    trust_line()
}

/// The rendezvous: what the Agent's program does when launchd starts it with
/// [`RENDEZVOUS_ARG`]. Gives the exit code. A build with no team has no
/// rendezvous and ends at once.
#[cfg(target_os = "macos")]
pub fn rendezvous_main() -> i32 {
    match signed::team().map(signed::rendezvous) {
        Some(Ok(())) | None => 0,
        Some(Err(_)) => 1,
    }
}

/// Takes the rendezvous job off: the Agent calls it when a person quits it,
/// so a Terminal that then looks for an Agent starts nothing. A build with no
/// team has no job, and this does nothing.
#[cfg(target_os = "macos")]
pub fn rendezvous_off() {
    if signed::team().is_some() {
        if let Ok(folder) = pipe_name() {
            let _ = signed::off(Path::new(&folder));
        }
    }
}

fn connect_within(
    folder: &str,
    expected_server: &Path,
    wait: Duration,
) -> Result<Arc<PipeStream>, PipeError> {
    let socket = socket_path(Path::new(folder))?;
    let stream = PipeStream::new(UnixStream::connect(socket)?, None)?;
    let seen = peer::check(stream.fd(), expected_server)?;
    stream.limit_reads(Some(wait))?;
    write_frame(
        &mut &stream,
        &Message::Hello {
            version: PROTOCOL_VERSION,
        },
    )?;
    match read_frame(&mut &stream)? {
        Message::Welcome { version } if version == PROTOCOL_VERSION => {}
        Message::Welcome { .. } => return Err(PipeError::Refused("version")),
        _ => return Err(PipeError::Refused("handshake")),
    }
    if !peer::still(stream.fd(), seen) {
        return Err(PipeError::Refused("peer"));
    }
    stream.set_read_timeout(None);
    Ok(Arc::new(stream))
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
