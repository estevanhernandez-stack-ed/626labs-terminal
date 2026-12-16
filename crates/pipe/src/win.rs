//! The Windows transport: a named pipe that only the current user may open,
//! with a check of the program on the other end.
//!
//! The server creates the first instance with `FILE_FLAG_FIRST_PIPE_INSTANCE`
//! (a squatter that got there first makes the create fail), refuses remote
//! clients, and allows only the current user's SID in a protected DACL. Each
//! side then reads the other's process image path and accepts only the
//! expected program. A refused peer is disconnected and reported with a fixed
//! word; its path is never logged.
//!
//! Handles are overlapped, so one thread can sit in a read while another
//! writes (a synchronous handle would serialize them).

use crate::protocol::{read_frame, write_frame, Message, PROTOCOL_VERSION};
use crate::PipeError;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE,
    FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const MAX_INSTANCES: u32 = 4;
const HELLO_WAIT: Duration = Duration::from_secs(5);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `\\.\pipe\626labs-agent-<sid>`. Pure.
pub fn pipe_name_for(sid: &str) -> String {
    format!(r"\\.\pipe\626labs-agent-{sid}")
}

/// A protected DACL with one entry: full access for this SID, nobody else
/// (no SYSTEM, no Administrators, nothing inherited). Pure.
pub fn sddl_for(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}

/// The current user's SID as text, from the process token.
pub fn current_user_sid() -> io::Result<String> {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let mut len = 0u32;
            GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len);
            if len == 0 {
                return Err(io::Error::last_os_error());
            }
            // u64 storage keeps the TOKEN_USER view aligned.
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            if GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) == 0 {
                return Err(io::Error::last_os_error());
            }
            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut text: *mut u16 = null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut n = 0;
            while *text.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
            LocalFree(text.cast());
            Ok(s)
        })();
        CloseHandle(token);
        result
    }
}

/// The pipe both programs use on this machine for this user.
pub fn pipe_name() -> io::Result<String> {
    Ok(pipe_name_for(&current_user_sid()?))
}

/// The folder of the running exe, joined with `file`.
pub fn sibling_exe(file: &str) -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    exe.parent()
        .map(|p| p.join(file))
        .ok_or_else(|| io::Error::other("no parent folder"))
}

/// Owns a security descriptor built from SDDL; frees it with `LocalFree`.
struct Descriptor(PSECURITY_DESCRIPTOR);

unsafe impl Send for Descriptor {}
unsafe impl Sync for Descriptor {}

impl Descriptor {
    fn from_sddl(sddl: &str) -> io::Result<Self> {
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // 1 is SDDL_REVISION_1.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                1,
                &mut sd,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(sd))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

/// One end of the pipe. Reads and writes may run on different threads.
pub struct PipeStream {
    handle: HANDLE,
    server: bool,
    read_timeout_ms: AtomicU32,
}

unsafe impl Send for PipeStream {}
unsafe impl Sync for PipeStream {}

impl PipeStream {
    fn new(handle: HANDLE, server: bool) -> Self {
        Self {
            handle,
            server,
            read_timeout_ms: AtomicU32::new(INFINITE),
        }
    }

    /// `None` waits for ever.
    pub fn set_read_timeout(&self, t: Option<Duration>) {
        let ms = t.map_or(INFINITE, |d| {
            d.as_millis().min(u128::from(INFINITE - 1)) as u32
        });
        self.read_timeout_ms.store(ms, Ordering::SeqCst);
    }

    /// Runs one overlapped call and waits for it (up to `timeout_ms`).
    fn overlapped(
        &self,
        timeout_ms: u32,
        start: impl FnOnce(*mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        unsafe {
            let event = CreateEventW(null(), 1, 0, null());
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = event;
            let mut done = 0u32;
            let result = (|| {
                if start(&mut ov) == 0 {
                    let e = GetLastError();
                    if e == ERROR_PIPE_CONNECTED {
                        return Ok(0);
                    }
                    if e != ERROR_IO_PENDING {
                        return Err(io::Error::from_raw_os_error(e as i32));
                    }
                    if WaitForSingleObject(event, timeout_ms) == WAIT_TIMEOUT {
                        CancelIoEx(self.handle, &ov);
                        GetOverlappedResult(self.handle, &ov, &mut done, 1);
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                if GetOverlappedResult(self.handle, &ov, &mut done, 0) == 0 {
                    return Err(io::Error::from_raw_os_error(GetLastError() as i32));
                }
                Ok(done as usize)
            })();
            CloseHandle(event);
            result
        }
    }

    fn read_some(&self, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize) as u32;
        let ptr = buf.as_mut_ptr();
        let timeout = self.read_timeout_ms.load(Ordering::SeqCst);
        let r = self.overlapped(timeout, |ov| unsafe {
            ReadFile(self.handle, ptr.cast(), len, null_mut(), ov)
        });
        match r {
            Err(e)
                if matches!(
                    e.raw_os_error().map(|c| c as u32),
                    Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED)
                ) =>
            {
                Ok(0)
            }
            other => other,
        }
    }

    fn write_some(&self, buf: &[u8]) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize) as u32;
        let ptr = buf.as_ptr();
        self.overlapped(INFINITE, |ov| unsafe {
            WriteFile(self.handle, ptr.cast(), len, null_mut(), ov)
        })
    }

    fn connect(&self) -> io::Result<()> {
        self.overlapped(INFINITE, |ov| unsafe { ConnectNamedPipe(self.handle, ov) })
            .map(|_| ())
    }

    fn client_pid(&self) -> io::Result<u32> {
        let mut pid = 0u32;
        if unsafe { GetNamedPipeClientProcessId(self.handle, &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
    }

    fn server_pid(&self) -> io::Result<u32> {
        let mut pid = 0u32;
        if unsafe { GetNamedPipeServerProcessId(self.handle, &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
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

impl Drop for PipeStream {
    fn drop(&mut self) {
        unsafe {
            if self.server {
                FlushFileBuffers(self.handle);
                DisconnectNamedPipe(self.handle);
            }
            CloseHandle(self.handle);
        }
    }
}

/// The full image path of process `pid`.
fn image_path(pid: u32) -> io::Result<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        let err = io::Error::last_os_error();
        CloseHandle(h);
        if ok == 0 {
            return Err(err);
        }
        Ok(PathBuf::from(String::from_utf16_lossy(
            &buf[..len as usize],
        )))
    }
}

/// True when both paths resolve to the same file: canonical, compared without
/// regard to case. A path that does not resolve never matches.
pub fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase(),
        _ => false,
    }
}

fn peer_is(pid: io::Result<u32>, expected: &Path) -> bool {
    match pid.and_then(image_path) {
        Ok(p) => same_path(&p, expected),
        Err(_) => false,
    }
}

fn create_instance(name: &str, sd: &Descriptor, first: bool) -> io::Result<HANDLE> {
    let attrs = sd.attributes();
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let h = unsafe {
        CreateNamedPipeW(
            wide(name).as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            &attrs,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(h)
}

/// What the server calls when a client passed both checks and said hello.
pub type OnConnected = Arc<dyn Fn(Arc<PipeStream>) + Send + Sync>;
/// What the server calls when it refuses a client. The word is fixed.
pub type OnRefused = Arc<dyn Fn(&'static str) + Send + Sync>;

pub struct Server {
    name: String,
    expected_peer: PathBuf,
    sd: Descriptor,
    first: Option<HANDLE>,
}

unsafe impl Send for Server {}

impl Server {
    /// Creates the first instance. Fails when the name is already taken, so a
    /// second server (or a squatter that started earlier) is never silent.
    pub fn bind(name: &str, expected_peer: &Path) -> io::Result<Server> {
        let sid = current_user_sid()?;
        let sd = Descriptor::from_sddl(&sddl_for(&sid))?;
        let first = create_instance(name, &sd, true)?;
        Ok(Server {
            name: name.to_owned(),
            expected_peer: expected_peer.to_owned(),
            sd,
            first: Some(first),
        })
    }

    /// Accepts clients for ever, one thread each. Blocks the caller: run it on
    /// a background thread.
    pub fn serve(mut self, on_connected: OnConnected, on_refused: OnRefused) {
        loop {
            let handle = match self.first.take() {
                Some(h) => h,
                None => match create_instance(&self.name, &self.sd, false) {
                    Ok(h) => h,
                    Err(e) => {
                        // Four clients are connected, or Windows is busy: wait.
                        let wait = if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) {
                            100
                        } else {
                            1000
                        };
                        std::thread::sleep(Duration::from_millis(wait));
                        continue;
                    }
                },
            };
            let stream = PipeStream::new(handle, true);
            if stream.connect().is_err() {
                continue;
            }
            let expected = self.expected_peer.clone();
            let (ok, refused) = (Arc::clone(&on_connected), Arc::clone(&on_refused));
            std::thread::spawn(move || serve_client(stream, &expected, ok, refused));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(h) = self.first.take() {
            unsafe { CloseHandle(h) };
        }
    }
}

fn serve_client(stream: PipeStream, expected: &Path, ok: OnConnected, refused: OnRefused) {
    if !peer_is(stream.client_pid(), expected) {
        refused("peer");
        return;
    }
    stream.set_read_timeout(Some(HELLO_WAIT));
    match read_frame(&mut &stream) {
        Ok(Message::Hello { version }) if version == PROTOCOL_VERSION => {}
        Ok(Message::Hello { .. }) => return refused("version"),
        _ => return refused("handshake"),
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
/// other end, then says hello and waits up to 5 s for the welcome.
pub fn connect_client(name: &str, expected_server: &Path) -> Result<Arc<PipeStream>, PipeError> {
    let h = unsafe {
        CreateFileW(
            wide(name).as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            // The server may learn who we are but may not act as us.
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    let stream = PipeStream::new(h, false);
    if !peer_is(stream.server_pid(), expected_server) {
        return Err(PipeError::Refused("peer"));
    }
    stream.set_read_timeout(Some(HELLO_WAIT));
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
    stream.set_read_timeout(None);
    Ok(Arc::new(stream))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc;

    static N: AtomicU32 = AtomicU32::new(0);

    fn test_name() -> String {
        format!(
            r"\\.\pipe\626labs-agent-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        )
    }

    fn me() -> PathBuf {
        std::env::current_exe().unwrap()
    }

    #[test]
    fn name_and_sddl_are_built_from_the_sid() {
        assert_eq!(
            pipe_name_for("S-1-5-21-1-2-3-1001"),
            r"\\.\pipe\626labs-agent-S-1-5-21-1-2-3-1001"
        );
        assert_eq!(sddl_for("S-1-5-21-1"), "D:P(A;;GA;;;S-1-5-21-1)");
    }

    #[test]
    fn the_real_sid_has_the_sid_shape() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
        assert!(sid
            .chars()
            .all(|c| c.is_ascii_digit() || c == '-' || c == 'S'));
        assert_eq!(pipe_name().unwrap(), pipe_name_for(&sid));
    }

    #[test]
    fn same_path_ignores_case_and_form() {
        let exe = me();
        let upper = PathBuf::from(exe.to_string_lossy().to_uppercase());
        assert!(same_path(&exe, &upper));
        assert!(!same_path(&exe, Path::new(r"C:\Windows\System32\cmd.exe")));
        assert!(!same_path(&exe, Path::new(r"C:\no\such\file.exe")));
    }

    struct Rig {
        refused: mpsc::Receiver<&'static str>,
        seen: mpsc::Receiver<Message>,
    }

    /// A server whose handler answers every Propose with a Decision.
    fn start_server(name: &str, expected: &Path) -> Rig {
        let server = Server::bind(name, expected).unwrap();
        let (rtx, refused) = mpsc::channel();
        let (stx, seen) = mpsc::channel();
        let on_connected: OnConnected = Arc::new(move |stream| {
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
        Rig { refused, seen }
    }

    fn propose() -> Message {
        Message::Propose {
            id: "p1".into(),
            sender_name: "Lab".into(),
            sender_kind: "oauth".into(),
            folder: r"C:\repo".into(),
            command: "npm test".into(),
            recipe: None,
            choices: vec!["once".into(), "deny".into()],
            expires_at_ms: 1,
            return_result: false,
        }
    }

    #[test]
    fn hello_welcome_then_propose_and_decision() {
        let name = test_name();
        let rig = start_server(&name, &me());
        let client = connect_client(&name, &me()).unwrap();
        write_frame(&mut &*client, &propose()).unwrap();
        let got = read_frame(&mut &*client).unwrap();
        assert_eq!(
            got,
            Message::Decision {
                id: "p1".into(),
                choice: "once".into()
            }
        );
        assert_eq!(
            rig.seen.recv_timeout(Duration::from_secs(5)).unwrap(),
            propose()
        );
    }

    #[test]
    fn a_second_first_instance_on_the_same_name_fails() {
        let name = test_name();
        let first = Server::bind(&name, &me()).unwrap();
        assert!(Server::bind(&name, &me()).is_err());
        drop(first);
    }

    #[test]
    fn the_client_refuses_a_server_that_is_not_the_expected_program() {
        let name = test_name();
        let _rig = start_server(&name, &me());
        let err = connect_client(&name, Path::new(r"C:\Windows\System32\cmd.exe"))
            .err()
            .unwrap();
        assert!(matches!(err, PipeError::Refused("peer")), "{err}");
    }

    #[test]
    fn the_server_refuses_a_client_that_is_not_the_expected_program() {
        let name = test_name();
        let rig = start_server(&name, Path::new(r"C:\Windows\System32\cmd.exe"));
        // The client's own check passes (the server is this exe), so the
        // server's refusal shows as a closed stream during the hello.
        assert!(connect_client(&name, &me()).is_err());
        assert_eq!(rig.refused.recv_timeout(Duration::from_secs(5)), Ok("peer"));
    }

    #[test]
    fn a_silent_client_is_dropped_after_the_hello_wait() {
        let name = test_name();
        let rig = start_server(&name, &me());
        let h = unsafe {
            CreateFileW(
                wide(&name).as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        assert_ne!(h, INVALID_HANDLE_VALUE);
        let silent = PipeStream::new(h, false);
        assert_eq!(
            rig.refused.recv_timeout(Duration::from_secs(10)),
            Ok("handshake")
        );
        drop(silent);
    }
}
