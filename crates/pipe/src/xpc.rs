//! The XPC transport (macOS): the pipe for a build that carries a signing
//! identity. Each end names the program that it will talk to with a
//! code-signing requirement, and the system drops every message of a process
//! that does not meet it.
//!
//! Why not the socket of `unix.rs`: a Unix socket is a handle that a process
//! can hand on, and the system names its last user, not its owner. A process
//! of the same user can so pass any look at the peer (see the end of the
//! module comment there). An XPC message carries the identity of the process
//! that sent it, set by the kernel, and a connection cannot be handed to
//! another process.
//!
//! Three parts:
//!
//! - **The listener** is the Agent's. It has no name. Each client is held to
//!   the Terminal's requirement before its first message is read.
//! - **The rendezvous** is a small service with two Mach names, which launchd
//!   starts. The Agent leaves the endpoint of its listener at one name
//!   ([`Listener::bind`]). The Terminal fetches it at the other ([`connect`]).
//!   It keeps the endpoint for as long as the Agent's connection lives.
//! - **The stream** runs on a direct connection from the Terminal to the
//!   listener. The rendezvous carries no traffic.
//!
//! Trust does not rest on the rendezvous. Any process of the user can put a
//! service of its own at the two names. It could then hand out an endpoint of
//! its own, and the requirement on the direct connection drops all that comes
//! back from it. It could keep the Agent's endpoint, and the listener drops
//! every message of a process that is not the Terminal. What it can do is
//! keep the two apart.
//!
//! What a refused peer sees: nothing. What this end sees: one error from the
//! system, and it reports the fixed word `peer`.
//!
//! One thing reaches a false peer: the first message of a client, since a
//! requirement filters what comes in, not what goes out. That message is the
//! hello, which holds the protocol version and nothing else. No other frame
//! is written before the welcome has come in through the requirement.

use crate::protocol::{read_frame, write_frame, Message, MAX_FRAME_BYTES, PROTOCOL_VERSION};
use crate::{PipeError, HELLO_WAIT, MAX_CLIENTS};
use block2::RcBlock;
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_void, CStr, CString};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The calls of libxpc that this file uses. The library is part of the
/// system library, so nothing is linked by name.
mod sys {
    use block2::Block;
    use std::ffi::{c_char, c_int, c_void};

    pub type Obj = *mut c_void;
    pub type Handler = Block<dyn Fn(Obj)>;

    /// `XPC_CONNECTION_MACH_SERVICE_LISTENER`.
    pub const LISTENER: u64 = 1;

    extern "C" {
        pub static _xpc_type_connection: c_void;
        pub static _xpc_type_dictionary: c_void;
        pub static _xpc_type_endpoint: c_void;
        pub static _xpc_type_error: c_void;
        /// The error a connection gets in place of a message from a peer
        /// that does not meet the requirement (macOS 12).
        pub static _xpc_error_peer_code_signing_requirement: c_void;

        pub fn xpc_get_type(object: Obj) -> *const c_void;
        pub fn xpc_retain(object: Obj) -> Obj;
        pub fn xpc_release(object: Obj);

        pub fn xpc_connection_create(name: *const c_char, queue: *mut c_void) -> Obj;
        pub fn xpc_connection_create_mach_service(
            name: *const c_char,
            queue: *mut c_void,
            flags: u64,
        ) -> Obj;
        pub fn xpc_connection_create_from_endpoint(endpoint: Obj) -> Obj;
        pub fn xpc_connection_set_event_handler(connection: Obj, handler: &Handler);
        pub fn xpc_connection_set_peer_code_signing_requirement(
            connection: Obj,
            requirement: *const c_char,
        ) -> c_int;
        pub fn xpc_connection_resume(connection: Obj);
        pub fn xpc_connection_cancel(connection: Obj);
        pub fn xpc_connection_send_message(connection: Obj, message: Obj);
        pub fn xpc_connection_send_message_with_reply(
            connection: Obj,
            message: Obj,
            queue: *mut c_void,
            handler: &Handler,
        );
        pub fn xpc_endpoint_create(connection: Obj) -> Obj;

        pub fn xpc_dictionary_create(
            keys: *const *const c_char,
            values: *const Obj,
            count: usize,
        ) -> Obj;
        pub fn xpc_dictionary_create_reply(original: Obj) -> Obj;
        pub fn xpc_dictionary_set_data(
            dictionary: Obj,
            key: *const c_char,
            bytes: *const c_void,
            length: usize,
        );
        pub fn xpc_dictionary_get_data(
            dictionary: Obj,
            key: *const c_char,
            length: *mut usize,
        ) -> *const c_void;
        pub fn xpc_dictionary_set_value(dictionary: Obj, key: *const c_char, value: Obj);
        pub fn xpc_dictionary_get_value(dictionary: Obj, key: *const c_char) -> Obj;
    }
}

use sys::Obj;

/// The key of a stream message: bytes of the stream.
const BYTES: &CStr = c"b";
/// The key of the rendezvous: the endpoint of the Agent's listener.
const ENDPOINT: &CStr = c"e";

/// The most bytes that wait unread on one stream. A peer that sends more is
/// closed: the reader takes each frame as it comes, so only a flood gets here.
const INBOX_BYTES: usize = 8 * MAX_FRAME_BYTES;

fn refusal() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "pipe peer refused")
}

fn no_agent() -> io::Error {
    io::ErrorKind::NotFound.into()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

// ---- Objects.

/// One reference to an XPC object, given back when this is dropped.
struct Owned(Obj);

// SAFETY: XPC objects are reference counted with atomic counts, and every
// call that this file makes on one is documented as safe from any thread.
unsafe impl Send for Owned {}
// SAFETY: as above.
unsafe impl Sync for Owned {}

impl Owned {
    /// Takes a reference of its own to an object that the system lent.
    fn keep(lent: Obj) -> Owned {
        // SAFETY: `lent` is a live object for the length of the handler that
        // received it, and every caller is such a handler.
        Owned(unsafe { sys::xpc_retain(lent) })
    }

    /// Takes over the one reference of a call that made an object. `None`
    /// when the call made nothing.
    fn made(object: Obj) -> Option<Owned> {
        (!object.is_null()).then_some(Owned(object))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this holds one reference, and gives it back once.
        unsafe { sys::xpc_release(self.0) }
    }
}

fn is(object: Obj, kind: *const c_void) -> bool {
    // SAFETY: `object` is a live XPC object.
    !object.is_null() && unsafe { sys::xpc_get_type(object) } == kind
}

/// What a handler was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Message,
    /// A new client of a listener.
    Client,
    /// The peer does not meet the requirement. Its message was dropped.
    Forbidden,
    /// The connection is over, or lost its other end.
    Over,
}

fn kind(event: Obj) -> Kind {
    // Only the addresses of the system's type objects and of its error.
    if is(event, &raw const sys::_xpc_type_connection) {
        Kind::Client
    } else if is(event, &raw const sys::_xpc_type_dictionary) {
        Kind::Message
    } else if std::ptr::eq(
        event,
        &raw const sys::_xpc_error_peer_code_signing_requirement,
    ) {
        Kind::Forbidden
    } else {
        Kind::Over
    }
}

fn empty() -> io::Result<Owned> {
    // SAFETY: no keys and no values, with a count of 0.
    let made = unsafe { sys::xpc_dictionary_create(std::ptr::null(), std::ptr::null(), 0) };
    Owned::made(made).ok_or_else(|| io::ErrorKind::OutOfMemory.into())
}

/// A connection that was set up and started. Dropping it cancels it.
struct Conn(Owned);

impl Conn {
    fn raw(&self) -> Obj {
        (self.0).0
    }

    /// Starts `made`, a connection fresh from the system, with `handler`. A
    /// connection must have a handler and be started before it is let go, so
    /// one that cannot have its requirement is started deaf and then dropped.
    fn start(
        made: Obj,
        requirement: Option<&CStr>,
        handler: impl Fn(Obj) + 'static,
    ) -> io::Result<Conn> {
        let conn = Conn(Owned::made(made).ok_or(io::ErrorKind::OutOfMemory)?);
        // The system gives a nonzero code for a text that it cannot read, and
        // then holds the peer to nothing. That must never count as set.
        let set = requirement.is_none_or(|text| {
            // SAFETY: a live connection that is not started yet, and a C string.
            unsafe {
                sys::xpc_connection_set_peer_code_signing_requirement(conn.raw(), text.as_ptr())
                    == 0
            }
        });
        let block = RcBlock::new(move |event: Obj| {
            if set {
                handler(event);
            }
        });
        // SAFETY: the connection is live. The system copies the block.
        unsafe {
            sys::xpc_connection_set_event_handler(conn.raw(), &block);
            sys::xpc_connection_resume(conn.raw());
        }
        if set {
            Ok(conn)
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "pipe requirement not readable",
            ))
        }
    }

    fn send(&self, message: &Owned) {
        // SAFETY: both are live objects.
        unsafe { sys::xpc_connection_send_message(self.raw(), message.0) }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        // SAFETY: the connection is live until the reference goes, after this.
        unsafe { sys::xpc_connection_cancel(self.raw()) }
    }
}

/// Cancels the connection whose handler is running. `own` is its address: the
/// system keeps a connection alive while it calls its handler.
fn cancel_from_handler(own: usize) {
    // SAFETY: see above. To cancel twice is allowed.
    unsafe { sys::xpc_connection_cancel(own as Obj) }
}

// ---- Who may talk.

/// The two requirements, in the system's requirement language.
#[derive(Debug, Clone)]
pub struct Trust {
    /// What the Agent's program must meet. The rendezvous is the Agent's
    /// program too.
    agent: CString,
    /// What the Terminal's program must meet.
    terminal: CString,
}

impl Trust {
    /// Fails when the system cannot read one of the two texts.
    pub fn new(agent: &str, terminal: &str) -> io::Result<Trust> {
        let text = |s: &str| CString::new(s).map_err(|_| io::ErrorKind::InvalidInput);
        let trust = Trust {
            agent: text(agent)?,
            terminal: text(terminal)?,
        };
        for text in [&trust.agent, &trust.terminal] {
            // A connection with no name and no peer, made only to ask.
            // SAFETY: no name and the default queue.
            let made =
                unsafe { sys::xpc_connection_create(std::ptr::null(), std::ptr::null_mut()) };
            Conn::start(made, Some(text), |_| {})?;
        }
        Ok(trust)
    }

    /// The trust of a release: both programs signed with a Developer ID
    /// certificate of `team`, under their bundle identifiers.
    pub fn developer_id(team: &str, agent: &str, terminal: &str) -> io::Result<Trust> {
        let (Some(agent), Some(terminal)) = (
            developer_id_requirement(team, agent),
            developer_id_requirement(team, terminal),
        ) else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        Trust::new(&agent, &terminal)
    }
}

/// The requirement that names one program of one Developer ID team: Apple's
/// root, the Developer ID intermediate, a Developer ID Application leaf, the
/// team, and the signing identifier. `None` for a team or an identifier that
/// is not in its plain form, so no text can end the quotes.
pub fn developer_id_requirement(team: &str, identifier: &str) -> Option<String> {
    let team_ok = team.len() == 10
        && team
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let identifier_ok = !identifier.is_empty()
        && identifier.len() <= 155
        && identifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    (team_ok && identifier_ok).then(|| {
        format!(
            "anchor apple generic and identifier \"{identifier}\" \
             and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
             and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
             and certificate leaf[subject.OU] = \"{team}\""
        )
    })
}

// ---- Where the rendezvous is.

#[derive(Clone)]
enum Place {
    /// A Mach name that launchd holds for the rendezvous.
    Mach(CString),
    /// The endpoint of a listener with no name: the tests' rendezvous.
    #[cfg(test)]
    Endpoint(Arc<Owned>),
}

/// One of the two names of the rendezvous.
#[derive(Clone)]
pub struct Door(Place);

/// A Mach service name in its plain form, as a C string.
fn service_name(name: &str) -> io::Result<CString> {
    let ok = !name.is_empty()
        && name.len() <= 120
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    if !ok {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    CString::new(name).map_err(|_| io::ErrorKind::InvalidInput.into())
}

impl Door {
    /// A Mach service name, such as `dev.626labs.agent.pipe.lookup`.
    pub fn mach(name: &str) -> io::Result<Door> {
        Ok(Door(Place::Mach(service_name(name)?)))
    }

    /// A connection to the service behind the door, not started.
    fn dial(&self) -> Obj {
        match &self.0 {
            // SAFETY: a C string, the default queue and no flag.
            Place::Mach(name) => unsafe {
                sys::xpc_connection_create_mach_service(name.as_ptr(), std::ptr::null_mut(), 0)
            },
            // SAFETY: a live endpoint.
            #[cfg(test)]
            Place::Endpoint(endpoint) => unsafe {
                sys::xpc_connection_create_from_endpoint(endpoint.0)
            },
        }
    }
}

/// What came back for a message that asked for a reply.
enum Reply {
    Message(Owned),
    Forbidden,
    Over,
}

/// Sends `message` and waits up to `wait` for its reply.
fn ask(conn: &Conn, message: &Owned, wait: Duration) -> io::Result<Owned> {
    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |reply: Obj| {
        let _ = tx.send(match kind(reply) {
            Kind::Message => Reply::Message(Owned::keep(reply)),
            Kind::Forbidden => Reply::Forbidden,
            Kind::Client | Kind::Over => Reply::Over,
        });
    });
    // SAFETY: live objects and the default queue. The system copies the block
    // and calls it once.
    unsafe {
        sys::xpc_connection_send_message_with_reply(
            conn.raw(),
            message.0,
            std::ptr::null_mut(),
            &block,
        );
    }
    match rx.recv_timeout(wait) {
        Ok(Reply::Message(reply)) => Ok(reply),
        Ok(Reply::Forbidden) => Err(refusal()),
        Ok(Reply::Over) => Err(no_agent()),
        Err(_) => Err(io::ErrorKind::TimedOut.into()),
    }
}

// ---- The stream.

/// How a stream ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Closed,
    /// The peer does not meet the requirement.
    Refused,
}

struct Inbox {
    bytes: VecDeque<u8>,
    end: Option<End>,
}

/// What the handler of a stream's connection fills and its reader empties.
struct Shared {
    inbox: Mutex<Inbox>,
    ready: Condvar,
}

impl Shared {
    fn new() -> Arc<Shared> {
        Arc::new(Shared {
            inbox: Mutex::new(Inbox {
                bytes: VecDeque::new(),
                end: None,
            }),
            ready: Condvar::new(),
        })
    }

    /// False when the bytes do not fit, and then none were taken.
    fn push(&self, data: &[u8]) -> bool {
        let mut inbox = lock(&self.inbox);
        if inbox.end.is_some() || inbox.bytes.len() + data.len() > INBOX_BYTES {
            return false;
        }
        inbox.bytes.extend(data);
        self.ready.notify_all();
        true
    }

    /// The first end stays.
    fn finish(&self, end: End) {
        let mut inbox = lock(&self.inbox);
        inbox.end.get_or_insert(end);
        self.ready.notify_all();
    }
}

/// One of the listener's [`MAX_CLIENTS`] places.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    /// Only the listener's handler takes a place, and the system runs it one
    /// call at a time, so the count cannot pass the limit.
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
/// the socket, a read can have a time limit and a write has none.
pub struct Stream {
    conn: Conn,
    shared: Arc<Shared>,
    limit: Mutex<Option<Duration>>,
    /// The listener's place, freed after the connection above is cancelled.
    _slot: Option<Slot>,
}

impl Stream {
    /// A stream on `made`, a connection fresh from the system, whose peer
    /// must meet `requirement`.
    fn on(made: Obj, requirement: &CStr, slot: Option<Slot>) -> io::Result<Stream> {
        let shared = Shared::new();
        let inbox = Arc::clone(&shared);
        let own = made as usize;
        let conn = Conn::start(made, Some(requirement), move |event| match kind(event) {
            Kind::Message => {
                let mut len = 0;
                // SAFETY: a live dictionary and a C string. The bytes belong
                // to the dictionary, which lives for this call.
                let data = unsafe {
                    let at = sys::xpc_dictionary_get_data(event, BYTES.as_ptr(), &mut len);
                    if at.is_null() {
                        return;
                    }
                    std::slice::from_raw_parts(at.cast::<u8>(), len)
                };
                if !inbox.push(data) {
                    inbox.finish(End::Closed);
                    cancel_from_handler(own);
                }
            }
            Kind::Forbidden => {
                inbox.finish(End::Refused);
                cancel_from_handler(own);
            }
            // A direct connection has no second life: lost is over, and the
            // system has ended it already.
            Kind::Client | Kind::Over => inbox.finish(End::Closed),
        })?;
        Ok(Stream {
            conn,
            shared,
            limit: Mutex::new(None),
            _slot: slot,
        })
    }

    /// `None` waits for ever.
    pub fn set_read_timeout(&self, t: Option<Duration>) {
        *lock(&self.limit) = t;
    }

    /// True when the system dropped a message of the peer: it is not the
    /// expected program.
    pub fn refused(&self) -> bool {
        lock(&self.shared.inbox).end == Some(End::Refused)
    }

    fn read_some(&self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let until = lock(&self.limit).map(|d| Instant::now() + d);
        let mut inbox = lock(&self.shared.inbox);
        loop {
            if !inbox.bytes.is_empty() {
                let n = buf.len().min(inbox.bytes.len());
                for (to, from) in buf.iter_mut().zip(inbox.bytes.drain(..n)) {
                    *to = from;
                }
                return Ok(n);
            }
            match inbox.end {
                Some(End::Refused) => return Err(refusal()),
                Some(End::Closed) => return Ok(0),
                None => {}
            }
            inbox = match until {
                None => self
                    .shared
                    .ready
                    .wait(inbox)
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                Some(at) => {
                    let left = at.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    self.shared
                        .ready
                        .wait_timeout(inbox, left)
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .0
                }
            };
        }
    }

    fn write_some(&self, buf: &[u8]) -> io::Result<usize> {
        match lock(&self.shared.inbox).end {
            Some(End::Refused) => return Err(refusal()),
            Some(End::Closed) => return Err(io::ErrorKind::BrokenPipe.into()),
            None => {}
        }
        let message = empty()?;
        // SAFETY: a live dictionary, a C string, and `buf` for its length.
        // The dictionary copies the bytes.
        unsafe {
            sys::xpc_dictionary_set_data(message.0, BYTES.as_ptr(), buf.as_ptr().cast(), buf.len());
        }
        self.conn.send(&message);
        Ok(buf.len())
    }
}

impl Read for &Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_some(buf)
    }
}

impl Write for &Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_some(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_some(buf)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_some(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// ---- The rendezvous.

struct Desk {
    /// The Agent's endpoint, and the connection that left it.
    held: Option<(usize, Owned)>,
    /// The clients of both names, by the address of their connection.
    clients: HashMap<usize, Conn>,
    /// The last time something happened.
    busy: Instant,
}

/// The service at the two names. It runs in the program that launchd starts
/// for them, and holds no traffic and no secret.
pub struct Rendezvous {
    desk: Arc<Mutex<Desk>>,
    _register: Conn,
    _lookup: Conn,
}

/// Which of the two names a listener serves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Name {
    Register,
    Lookup,
}

impl Rendezvous {
    /// Takes the two Mach names. Only the program that launchd started for
    /// them can: in any other program the names give nothing, and no client
    /// ever arrives.
    pub fn mach(register: &str, lookup: &str, trust: &Trust) -> io::Result<Rendezvous> {
        // Both names are read before a listener is made, so none is made
        // and then let go without a start.
        let (register, lookup) = (service_name(register)?, service_name(lookup)?);
        let listener = |name: &CStr| {
            // SAFETY: a C string, the default queue and the listener flag.
            unsafe {
                sys::xpc_connection_create_mach_service(
                    name.as_ptr(),
                    std::ptr::null_mut(),
                    sys::LISTENER,
                )
            }
        };
        Rendezvous::serve(listener(&register), listener(&lookup), trust)
    }

    fn serve(register: Obj, lookup: Obj, trust: &Trust) -> io::Result<Rendezvous> {
        let desk = Arc::new(Mutex::new(Desk {
            held: None,
            clients: HashMap::new(),
            busy: Instant::now(),
        }));
        let start = |made: Obj, name: Name, wanted: &CString| {
            let desk = Arc::clone(&desk);
            let wanted = wanted.clone();
            Conn::start(made, None, move |event| {
                if kind(event) == Kind::Client {
                    admit(&desk, event, name, &wanted);
                }
            })
        };
        // Both are started before either can fail, so neither is let go
        // without a start.
        let register = start(register, Name::Register, &trust.agent);
        let lookup = start(lookup, Name::Lookup, &trust.terminal);
        Ok(Rendezvous {
            _register: register?,
            _lookup: lookup?,
            desk,
        })
    }

    /// A rendezvous on two listeners with no name, and the doors to them.
    /// The tests' form: no launchd.
    #[cfg(test)]
    fn unnamed(trust: &Trust) -> io::Result<(Rendezvous, Door, Door)> {
        // SAFETY: no name and the default queue, twice.
        let (register, lookup) = unsafe {
            (
                sys::xpc_connection_create(std::ptr::null(), std::ptr::null_mut()),
                sys::xpc_connection_create(std::ptr::null(), std::ptr::null_mut()),
            )
        };
        let served = Rendezvous::serve(register, lookup, trust)?;
        let door = |listener: &Conn| {
            // SAFETY: a live listener.
            let endpoint = Owned::made(unsafe { sys::xpc_endpoint_create(listener.raw()) })
                .ok_or(io::ErrorKind::OutOfMemory)?;
            io::Result::Ok(Door(Place::Endpoint(Arc::new(endpoint))))
        };
        let (register, lookup) = (door(&served._register)?, door(&served._lookup)?);
        Ok((served, register, lookup))
    }

    /// Returns once nothing is held and nothing happened for `idle`. The
    /// program then ends, and launchd starts it again at the next message.
    pub fn run_until_idle(&self, idle: Duration) {
        let step = (idle / 4).clamp(Duration::from_millis(10), Duration::from_secs(1));
        loop {
            std::thread::sleep(step);
            let mut desk = lock(&self.desk);
            if desk.held.is_some() {
                desk.busy = Instant::now();
            } else if desk.busy.elapsed() >= idle {
                return;
            }
        }
    }
}

/// A new client of one of the two names: held to `wanted`, then served.
fn admit(desk: &Arc<Mutex<Desk>>, client: Obj, name: Name, wanted: &CStr) {
    let own = client as usize;
    let made = Owned::keep(client);
    let raw = made.0;
    // `Conn::start` takes the reference over.
    std::mem::forget(made);
    let shared = Arc::clone(desk);
    // Held until the client is in the list: its handler takes the same lock
    // first, so it cannot look for itself there before it is in.
    let mut list = lock(desk);
    let started = Conn::start(raw, Some(wanted), move |event| {
        let mut desk = lock(&shared);
        desk.busy = Instant::now();
        match kind(event) {
            Kind::Message => {
                // SAFETY: a live dictionary. A message that wants no reply
                // gives none, and then there is nothing to do.
                let Some(reply) = Owned::made(unsafe { sys::xpc_dictionary_create_reply(event) })
                else {
                    return;
                };
                match name {
                    Name::Register => {
                        // SAFETY: a live dictionary and a C string. The value
                        // is lent for this call.
                        let value =
                            unsafe { sys::xpc_dictionary_get_value(event, ENDPOINT.as_ptr()) };
                        if is(value, &raw const sys::_xpc_type_endpoint) {
                            desk.held = Some((own, Owned::keep(value)));
                        }
                    }
                    Name::Lookup => {
                        if let Some((_, endpoint)) = &desk.held {
                            // SAFETY: live objects and a C string.
                            unsafe {
                                sys::xpc_dictionary_set_value(
                                    reply.0,
                                    ENDPOINT.as_ptr(),
                                    endpoint.0,
                                );
                            }
                        }
                    }
                }
                // SAFETY: the connection whose handler this is, and a reply
                // made from a message that it received.
                unsafe { sys::xpc_connection_send_message(own as Obj, reply.0) }
            }
            Kind::Forbidden | Kind::Over | Kind::Client => {
                // The endpoint of an Agent that is gone leads nowhere.
                if desk.held.as_ref().is_some_and(|(by, _)| *by == own) {
                    desk.held = None;
                }
                let gone = desk.clients.remove(&own);
                // Dropped after the lock: the drop cancels the connection.
                drop(desk);
                drop(gone);
            }
        }
    });
    if let Ok(conn) = started {
        list.clients.insert(own, conn);
    }
}

// ---- The Agent's listener.

/// What the listener calls when a client met the requirement and said hello.
pub type OnConnected = Arc<dyn Fn(Arc<Stream>) + Send + Sync>;
/// What the listener calls when it refuses a client. The word is fixed.
pub type OnRefused = Arc<dyn Fn(&'static str) + Send + Sync>;

enum Note {
    /// The registration of this number lost the rendezvous.
    Lost(u64),
    Stop,
}

/// The Agent's end: a listener with no name, and the thread that keeps its
/// endpoint at the rendezvous.
pub struct Listener {
    incoming: mpsc::Receiver<Stream>,
    registered: Arc<AtomicBool>,
    notes: mpsc::Sender<Note>,
    keeper: Option<std::thread::JoinHandle<()>>,
    hello_wait: Duration,
    _door: Arc<Conn>,
}

impl Listener {
    /// Makes the listener and starts to leave its endpoint at `register`. It
    /// does not wait for the rendezvous: a rendezvous that is not there yet,
    /// or that ends, is tried again for the listener's life.
    pub fn bind(register: Door, trust: &Trust) -> io::Result<Listener> {
        let (tx, incoming) = mpsc::channel();
        let clients = Arc::new(AtomicUsize::new(0));
        let wanted = trust.terminal.clone();
        // SAFETY: no name and the default queue: a listener of its own.
        let made = unsafe { sys::xpc_connection_create(std::ptr::null(), std::ptr::null_mut()) };
        let door = Arc::new(Conn::start(made, None, move |event| {
            if kind(event) != Kind::Client {
                return;
            }
            let made = Owned::keep(event);
            let raw = made.0;
            // The connection that is started takes the reference over.
            std::mem::forget(made);
            match Slot::take(&clients) {
                // Over the limit: closed with no word, as on the socket.
                None => drop(Conn::start(raw, Some(&wanted), |_| {})),
                Some(slot) => {
                    if let Ok(stream) = Stream::on(raw, &wanted, Some(slot)) {
                        let _ = tx.send(stream);
                    }
                }
            }
        })?);
        let registered = Arc::new(AtomicBool::new(false));
        let (notes, inbox) = mpsc::channel();
        let keeper = {
            let (door, agent) = (Arc::clone(&door), trust.agent.clone());
            let (registered, notes) = (Arc::clone(&registered), notes.clone());
            std::thread::spawn(move || keep(&register, &agent, &door, &registered, &notes, &inbox))
        };
        Ok(Listener {
            incoming,
            registered,
            notes,
            keeper: Some(keeper),
            hello_wait: HELLO_WAIT,
            _door: door,
        })
    }

    /// True while the rendezvous holds this listener's endpoint.
    pub fn registered(&self) -> bool {
        self.registered.load(Ordering::SeqCst)
    }

    /// Greets clients for ever, one thread each. Blocks the caller: run it on
    /// a background thread.
    pub fn serve(&self, on_connected: OnConnected, on_refused: OnRefused) {
        while let Ok(stream) = self.incoming.recv() {
            let wait = self.hello_wait;
            let (ok, refused) = (Arc::clone(&on_connected), Arc::clone(&on_refused));
            std::thread::spawn(move || match greet(&stream, wait) {
                Ok(()) => ok(Arc::new(stream)),
                Err(word) => refused(word),
            });
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.notes.send(Note::Stop);
        if let Some(keeper) = self.keeper.take() {
            let _ = keeper.join();
        }
    }
}

/// The server's half of the greeting.
fn greet(stream: &Stream, wait: Duration) -> Result<(), &'static str> {
    stream.set_read_timeout(Some(wait));
    match read_frame(&mut &*stream) {
        Ok(Message::Hello { version }) if version == PROTOCOL_VERSION => {}
        Ok(Message::Hello { .. }) => return Err("version"),
        _ if stream.refused() => return Err("peer"),
        _ => return Err("handshake"),
    }
    let welcome = Message::Welcome {
        version: PROTOCOL_VERSION,
    };
    if write_frame(&mut &*stream, &welcome).is_err() {
        return Err("handshake");
    }
    stream.set_read_timeout(None);
    Ok(())
}

/// Leaves the endpoint of `door` at the rendezvous once. The connection that
/// comes back must live: the rendezvous forgets the endpoint when it ends.
fn register_once(
    register: &Door,
    agent: &CStr,
    door: &Conn,
    number: u64,
    notes: &mpsc::Sender<Note>,
) -> io::Result<Conn> {
    let message = empty()?;
    // SAFETY: a live listener.
    let endpoint = Owned::made(unsafe { sys::xpc_endpoint_create(door.raw()) })
        .ok_or(io::ErrorKind::OutOfMemory)?;
    // SAFETY: live objects and a C string.
    unsafe { sys::xpc_dictionary_set_value(message.0, ENDPOINT.as_ptr(), endpoint.0) }
    let notes = notes.clone();
    let conn = Conn::start(register.dial(), Some(agent), move |event| {
        if kind(event) != Kind::Message {
            let _ = notes.send(Note::Lost(number));
        }
    })?;
    ask(&conn, &message, HELLO_WAIT)?;
    Ok(conn)
}

/// Keeps the endpoint at the rendezvous until a `Stop`.
fn keep(
    register: &Door,
    agent: &CStr,
    door: &Conn,
    registered: &AtomicBool,
    notes: &mpsc::Sender<Note>,
    inbox: &mpsc::Receiver<Note>,
) {
    let mut backoff = crate::Backoff::new();
    let mut number = 0;
    loop {
        number += 1;
        let held = register_once(register, agent, door, number, notes).ok();
        registered.store(held.is_some(), Ordering::SeqCst);
        if held.is_some() {
            backoff.reset();
            loop {
                match inbox.recv() {
                    Ok(Note::Lost(n)) if n == number => break,
                    Ok(Note::Lost(_)) => {}
                    Ok(Note::Stop) | Err(_) => return,
                }
            }
            registered.store(false, Ordering::SeqCst);
        }
        drop(held);
        let until = Instant::now() + backoff.next_delay();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match inbox.recv_timeout(left) {
                Ok(Note::Lost(_)) => {}
                Ok(Note::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
            }
        }
    }
}

// ---- The Terminal's end.

/// Fetches the Agent's endpoint at `lookup`, connects to it, says hello and
/// waits up to 5 s for the welcome. `NotFound` when there is no rendezvous or
/// no Agent at it.
pub fn connect(lookup: &Door, trust: &Trust) -> Result<Arc<Stream>, PipeError> {
    connect_within(lookup, trust, HELLO_WAIT)
}

fn connect_within(lookup: &Door, trust: &Trust, wait: Duration) -> Result<Arc<Stream>, PipeError> {
    let asked = {
        // The rendezvous is the Agent's program.
        let conn = Conn::start(lookup.dial(), Some(&trust.agent), |_| {})?;
        ask(&conn, &empty()?, wait)
    };
    let reply = match asked {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            return Err(PipeError::Refused("peer"))
        }
        other => other?,
    };
    // SAFETY: a live dictionary and a C string. The value is lent while
    // `reply` lives.
    let endpoint = unsafe { sys::xpc_dictionary_get_value(reply.0, ENDPOINT.as_ptr()) };
    if !is(endpoint, &raw const sys::_xpc_type_endpoint) {
        return Err(no_agent().into());
    }
    // SAFETY: a live endpoint.
    let made = unsafe { sys::xpc_connection_create_from_endpoint(endpoint) };
    join(Stream::on(made, &trust.agent, None)?, wait)
}

/// The client's half of the greeting.
fn join(stream: Stream, wait: Duration) -> Result<Arc<Stream>, PipeError> {
    stream.set_read_timeout(Some(wait));
    let hello = Message::Hello {
        version: PROTOCOL_VERSION,
    };
    write_frame(&mut &stream, &hello)?;
    match read_frame(&mut &stream) {
        Ok(Message::Welcome { version }) if version == PROTOCOL_VERSION => {}
        Ok(Message::Welcome { .. }) => return Err(PipeError::Refused("version")),
        Ok(_) => return Err(PipeError::Refused("handshake")),
        Err(_) if stream.refused() => return Err(PipeError::Refused("peer")),
        Err(e) => return Err(e.into()),
    }
    stream.set_read_timeout(None);
    Ok(Arc::new(stream))
}

pub mod job;

#[cfg(test)]
mod tests;
