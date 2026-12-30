//! Named-pipe IPC transport for Windows (port stage W1).
//!
//! Mirrors the Unix socket semantics: one request per connection, one
//! NDJSON response, per-call read/write timeouts, a size-capped line reader
//! (shared `read_line_capped`). Security mirrors the Linux double barrier
//! (0700 runtime dir + SO_PEERCRED): the pipe DACL grants access to the
//! current user's SID only, and the server additionally verifies the client
//! process token SID (fail-closed on any API error).
//!
//! All handles are overlapped so reads/writes honor deadlines; the listener
//! accepts blocking in a dedicated server thread (see flystationd ipc.rs).

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND,
    ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_SEM_TIMEOUT, GENERIC_READ,
    GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    EqualSid, GetLengthSid, GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcess, OpenProcessToken, ResetEvent,
    WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const PIPE_BUFFER: u32 = 64 * 1024;

/// Per-user pipe name derived from the account SID — not the spoofable
/// USERNAME env var: deterministic and unique per user, so the server and
/// all its clients agree without sharing environment. The DACL and the
/// token checks enforce security; the name only avoids collisions.
pub fn pipe_name() -> String {
    match current_user_sid_string() {
        Ok(sid) => format!(r"\\.\pipe\flystation-{sid}"),
        // Without a SID the user-only DACL cannot be built either (bind
        // fails); clients get a name nobody serves -> honest NotFound.
        Err(_) => r"\\.\pipe\flystation-unknown-user".into(),
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> io::Error {
    io::Error::last_os_error()
}

// ---------------------------------------------------------------------------
// Security: current-user SID, user-only DACL, client token check
// ---------------------------------------------------------------------------

/// Raw SID bytes of the current process token user.
fn current_user_sid() -> io::Result<Vec<u8>> {
    // SAFETY: standard token-query sequence; every handle is closed on all
    // paths, buffers are sized by the first GetTokenInformation call.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(last_error());
        }
        let mut len = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            len,
            &mut len,
        );
        CloseHandle(token);
        if ok == 0 {
            return Err(last_error());
        }
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let sid_len = GetLengthSid(tu.User.Sid) as usize;
        Ok(std::slice::from_raw_parts(tu.User.Sid as *const u8, sid_len).to_vec())
    }
}

/// String form of the current process token user SID ("S-1-5-21-...").
fn current_user_sid_string() -> io::Result<String> {
    // SAFETY: ConvertSidToStringSidW allocates with LocalAlloc; we copy the
    // string and free it with LocalFree.
    unsafe {
        let sid = current_user_sid()?;
        let mut raw: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(sid.as_ptr() as *mut core::ffi::c_void, &mut raw) == 0 {
            return Err(last_error());
        }
        let mut len = 0usize;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(raw, len));
        LocalFree(raw as *mut core::ffi::c_void);
        Ok(s)
    }
}

/// SDDL granting GENERIC_ALL to the current user only ("D:P(A;;GA;;;<sid>)").
fn user_only_sddl() -> io::Result<String> {
    Ok(format!("D:P(A;;GA;;;{})", current_user_sid_string()?))
}

/// SECURITY_ATTRIBUTES from an SDDL string. The returned descriptor must be
/// released with LocalFree by the caller after use.
fn security_attributes(sddl: &str) -> io::Result<(SECURITY_ATTRIBUTES, *mut core::ffi::c_void)> {
    // SAFETY: the wide SDDL string lives for the whole call; the descriptor
    // is allocated by the API and owned by the caller (LocalFree).
    unsafe {
        let wsddl = wide(sddl);
        let mut sd: *mut core::ffi::c_void = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wsddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(last_error());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        Ok((sa, sd))
    }
}

/// Fail-closed same-user check for a process token: the PID's user SID must
/// equal ours. Any API failure rejects (Linux SO_PEERCRED semantics, audit
/// 2026-12-10). Shared by both directions of the pipe identity check.
fn pid_is_current_user(pid: u32) -> bool {
    // SAFETY: process/token lifetimes are scoped; every opened handle is
    // closed before returning.
    unsafe {
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return false;
        }
        let mut token: HANDLE = std::ptr::null_mut();
        let ok = OpenProcessToken(proc, TOKEN_QUERY, &mut token) != 0;
        let mut equal = false;
        if ok {
            if let (Ok(peer_sid), Ok(own_sid)) = (token_sid(token), current_user_sid()) {
                equal = EqualSid(
                    peer_sid.as_ptr() as *mut core::ffi::c_void,
                    own_sid.as_ptr() as *mut core::ffi::c_void,
                ) != 0;
            }
            CloseHandle(token);
        }
        CloseHandle(proc);
        equal
    }
}

/// Server side: the client process token SID must equal ours.
pub fn client_is_same_user(stream: &PipeStream) -> bool {
    // SAFETY: handle is a connected server-side pipe instance.
    unsafe {
        let mut pid = 0u32;
        if GetNamedPipeClientProcessId(stream.handle, &mut pid) == 0 {
            return false;
        }
        pid_is_current_user(pid)
    }
}

/// Client side: the server process token SID must equal ours — the mirror
/// of client_is_same_user. Without it a pipe squatter (another user who
/// pre-created our per-user name, or an impostor) could pose as the daemon
/// and feed the client crafted responses. Fail-closed on any API error
/// (audit 2026-12-18, P2-5).
fn server_is_same_user(stream: &PipeStream) -> bool {
    // SAFETY: handle is a connected client-side pipe instance.
    unsafe {
        let mut pid = 0u32;
        if GetNamedPipeServerProcessId(stream.handle, &mut pid) == 0 {
            return false;
        }
        pid_is_current_user(pid)
    }
}

/// Raw SID bytes of a token's user (helper for the client check).
unsafe fn token_sid(token: HANDLE) -> io::Result<Vec<u8>> {
    // SAFETY: token is open for TOKEN_QUERY; the buffer is sized by the first
    // GetTokenInformation call; the SID is copied out before returning.
    unsafe {
        let mut len = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        if GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            len,
            &mut len,
        ) == 0
        {
            return Err(last_error());
        }
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let sid_len = GetLengthSid(tu.User.Sid) as usize;
        Ok(std::slice::from_raw_parts(tu.User.Sid as *const u8, sid_len).to_vec())
    }
}

// ---------------------------------------------------------------------------
// Overlapped I/O with deadlines
// ---------------------------------------------------------------------------

fn new_event() -> io::Result<HANDLE> {
    // SAFETY: unnamed auto-reset event, no security attributes needed.
    let h = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if h.is_null() {
        return Err(last_error());
    }
    Ok(h)
}

/// Wait for a pending overlapped operation; on deadline cancel it and wait
/// for the cancellation to complete so the OVERLAPPED is not reused in flight.
fn wait_overlapped(
    handle: HANDLE,
    ov: &mut OVERLAPPED,
    event: HANDLE,
    deadline: Option<Instant>,
) -> io::Result<()> {
    let ms = match deadline {
        None => INFINITE,
        Some(d) => d
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(u32::MAX as u128) as u32,
    };
    // SAFETY: ov belongs to the pending operation on this handle; the event
    // is the one stored in ov.
    unsafe {
        let w = WaitForSingleObject(event, ms);
        if w == WAIT_OBJECT_0 {
            return Ok(());
        }
        // WAIT_TIMEOUT or WAIT_FAILED: cancel the operation and wait for the
        // cancellation to complete, so the stack OVERLAPPED is never left in
        // flight on ANY failure path (audit 2026-12-18, P3-1). Capture the
        // error before the cancel/wait calls overwrite it.
        let err = last_error();
        CancelIoEx(handle, ov);
        WaitForSingleObject(event, INFINITE);
        if w == WAIT_TIMEOUT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "IPC: дедлайн операции с pipe истёк",
            ));
        }
        Err(err)
    }
}

// ---------------------------------------------------------------------------
// Stream
// ---------------------------------------------------------------------------

pub struct PipeStream {
    handle: HANDLE,
    event: HANDLE,
    server_side: bool,
    read_timeout: Option<Duration>,
    write_timeout: Option<Duration>,
}

// SAFETY: the handle is an owned pipe endpoint used by one thread at a time
// (the IPC server gives each connection its own thread).
unsafe impl Send for PipeStream {}

impl std::fmt::Debug for PipeStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PipeStream")
            .field("server_side", &self.server_side)
            .finish_non_exhaustive()
    }
}

impl PipeStream {
    fn new(handle: HANDLE, server_side: bool) -> io::Result<Self> {
        let event = new_event()?;
        Ok(Self {
            handle,
            event,
            server_side,
            read_timeout: None,
            write_timeout: None,
        })
    }

    pub fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        self.read_timeout = t;
        Ok(())
    }

    pub fn set_write_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        self.write_timeout = t;
        Ok(())
    }

    /// Server side: wait until the client closes (it does after reading the
    /// response), bounded by the read timeout. Guarantees the response was
    /// consumed before DisconnectNamedPipe discards the buffer.
    pub fn drain_until_eof(&mut self) {
        let mut buf = [0u8; 64];
        loop {
            match self.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => continue,
            }
        }
    }
}

impl Read for PipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let deadline = self.read_timeout.map(|t| Instant::now() + t);
        // SAFETY: `OVERLAPPED` is plain-old-data; zeroed is the documented
        // initial state for a fresh overlapped operation.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = self.event;
        let mut n = 0u32;
        // SAFETY: buf is valid for the requested length; ov stays alive until
        // the operation completes (wait_overlapped cancels and waits on timeout).
        unsafe {
            // Explicit reset before a new operation: no dependence on the
            // event semantics of a synchronous completion (audit P3-3).
            ResetEvent(self.event);
            let ok = ReadFile(
                self.handle,
                buf.as_mut_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                &mut n,
                &mut ov,
            );
            if ok != 0 {
                return Ok(n as usize);
            }
            let err = GetLastError();
            if err == ERROR_BROKEN_PIPE {
                return Ok(0);
            }
            if err != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(err as i32));
            }
            wait_overlapped(self.handle, &mut ov, self.event, deadline)?;
            if GetOverlappedResult(self.handle, &ov, &mut n, 0) == 0 {
                let err = GetLastError();
                if err == ERROR_BROKEN_PIPE {
                    return Ok(0);
                }
                return Err(io::Error::from_raw_os_error(err as i32));
            }
            Ok(n as usize)
        }
    }
}

impl Write for PipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let deadline = self.write_timeout.map(|t| Instant::now() + t);
        // SAFETY: `OVERLAPPED` is plain-old-data; zeroed is the documented
        // initial state for a fresh overlapped operation.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = self.event;
        let mut n = 0u32;
        // SAFETY: buf is valid for the requested length; ov lifetime as above.
        unsafe {
            // Explicit reset before a new operation (audit P3-3, as read).
            ResetEvent(self.event);
            let ok = WriteFile(
                self.handle,
                buf.as_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                &mut n,
                &mut ov,
            );
            if ok != 0 {
                return Ok(n as usize);
            }
            let err = GetLastError();
            if err == ERROR_BROKEN_PIPE {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "IPC: клиент закрыл pipe",
                ));
            }
            if err != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(err as i32));
            }
            wait_overlapped(self.handle, &mut ov, self.event, deadline)?;
            if GetOverlappedResult(self.handle, &ov, &mut n, 0) == 0 {
                return Err(last_error());
            }
            Ok(n as usize)
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        // Writes go straight into the pipe buffer; delivery is ensured by
        // drain_until_eof on the server side before disconnect.
        Ok(())
    }
}

impl Drop for PipeStream {
    fn drop(&mut self) {
        // SAFETY: owned handle; the server disconnects its end (the response
        // was already consumed — drain_until_eof waited for the client to
        // close), the client just closes. Errors are ignored in drop.
        // No FlushFileBuffers here: on a hung client it could block forever;
        // drain_until_eof is the bounded delivery guarantee.
        unsafe {
            if self.server_side {
                DisconnectNamedPipe(self.handle);
            }
            CloseHandle(self.handle);
            CloseHandle(self.event);
        }
    }
}

// ---------------------------------------------------------------------------
// Listener
// ---------------------------------------------------------------------------

pub struct PipeListener {
    /// Current instance waiting for a client (swapped on each accept).
    handle: AtomicIsize,
    name: Vec<u16>,
    sddl: String,
}

// SAFETY: the atomic handle is only used from the accept thread; the name
// and SDDL are immutable.
unsafe impl Send for PipeListener {}
unsafe impl Sync for PipeListener {}

impl PipeListener {
    pub fn bind() -> io::Result<Self> {
        Self::bind_named(&pipe_name())
    }

    pub fn bind_named(name: &str) -> io::Result<Self> {
        let sddl = user_only_sddl()?;
        let wname = wide(name);
        let handle = create_instance(&wname, &sddl)?;
        Ok(Self {
            handle: AtomicIsize::new(handle as isize),
            name: wname,
            sddl,
        })
    }

    /// Blocking accept: the Windows IPC server runs a dedicated accept
    /// thread (the Unix nonblocking poll loop is not needed here).
    pub fn accept(&self) -> io::Result<(PipeStream, ())> {
        let mut handle = self.handle.load(Ordering::SeqCst) as HANDLE;
        if handle == INVALID_HANDLE_VALUE {
            // A previous accept could not create the next instance (e.g.
            // transient resource exhaustion): recover instead of failing
            // forever (audit 2026-12-18, P2-4). The caller retries with
            // backoff on error.
            handle = create_instance(&self.name, &self.sddl)?;
            self.handle.store(handle as isize, Ordering::SeqCst);
        }
        let event = new_event()?;
        // SAFETY: `OVERLAPPED` is plain-old-data; zeroed is the documented
        // initial state for a fresh overlapped operation.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = event;
        // SAFETY: handle is the current listening instance; ov/event live
        // until the connect completes (INFINITE wait, no cancellation).
        let connected = unsafe {
            let ok = ConnectNamedPipe(handle, &mut ov);
            let err = GetLastError();
            if ok != 0 || err == ERROR_PIPE_CONNECTED {
                true
            } else if err == ERROR_IO_PENDING {
                let w = WaitForSingleObject(event, INFINITE);
                if w != WAIT_OBJECT_0 {
                    CloseHandle(event);
                    return Err(last_error());
                }
                let mut n = 0u32;
                if GetOverlappedResult(handle, &ov, &mut n, 0) == 0 {
                    CloseHandle(event);
                    return Err(last_error());
                }
                true
            } else {
                CloseHandle(event);
                return Err(io::Error::from_raw_os_error(err as i32));
            }
        };
        debug_assert!(connected);
        // Hand the connected instance to the caller and prepare the next one.
        let next = match create_instance(&self.name, &self.sddl) {
            Ok(h) => h,
            Err(e) => {
                // Cannot serve further clients: release this connection too.
                // SAFETY: handle is a connected instance owned by the listener.
                unsafe {
                    DisconnectNamedPipe(handle);
                    CloseHandle(handle);
                    CloseHandle(event);
                }
                self.handle
                    .store(INVALID_HANDLE_VALUE as isize, Ordering::SeqCst);
                return Err(e);
            }
        };
        self.handle.store(next as isize, Ordering::SeqCst);
        // SAFETY: handle is a connected pipe instance; the stream owns it now.
        let stream = unsafe {
            CloseHandle(event);
            PipeStream::new(handle, true)?
        };
        Ok((stream, ()))
    }
}

/// Whether a pipe with this name exists. WaitNamedPipeW with a zero
/// timeout never blocks: ERROR_FILE_NOT_FOUND means nobody serves the
/// name; any other outcome (an instance is free, or all are busy) means
/// the endpoint exists. Used by daemon_endpoint_present (audit P2-1).
pub fn pipe_exists(name: &str) -> bool {
    // SAFETY: name is NUL-terminated; the zero timeout cannot block.
    unsafe {
        if WaitNamedPipeW(wide(name).as_ptr(), 0) != 0 {
            return true;
        }
        GetLastError() != ERROR_FILE_NOT_FOUND
    }
}

fn create_instance(wname: &[u16], sddl: &str) -> io::Result<HANDLE> {
    let (sa, sd) = security_attributes(sddl)?;
    // SAFETY: sa/sd are valid for the call; the pipe copies the descriptor.
    let h = unsafe {
        CreateNamedPipeW(
            wname.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            PIPE_BUFFER,
            PIPE_BUFFER,
            0,
            &sa,
        )
    };
    // SAFETY: sd was allocated by ConvertStringSecurityDescriptor... above.
    unsafe { LocalFree(sd) };
    if h == INVALID_HANDLE_VALUE {
        return Err(last_error());
    }
    Ok(h)
}

impl Drop for PipeListener {
    fn drop(&mut self) {
        let h = self.handle.load(Ordering::SeqCst) as HANDLE;
        // SAFETY: owned listening instance (may be INVALID after a failed accept).
        unsafe {
            if h != INVALID_HANDLE_VALUE {
                CloseHandle(h);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Client connect
// ---------------------------------------------------------------------------

/// Connect to the daemon pipe. NotFound — the daemon is not running;
/// PIPE_BUSY waits for a free instance within the timeout.
pub fn connect(name: &str, timeout: Duration) -> io::Result<PipeStream> {
    let wname = wide(name);
    let deadline = Instant::now() + timeout;
    loop {
        // SAFETY: wname is NUL-terminated; no security attributes needed on
        // the client end; the result is checked against INVALID_HANDLE_VALUE.
        let h = unsafe {
            CreateFileW(
                wname.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if h != INVALID_HANDLE_VALUE {
            // SAFETY: h is a freshly opened client endpoint owned here; on
            // every error path it is closed before returning (no leak).
            let stream = match PipeStream::new(h, false) {
                Ok(s) => s,
                Err(e) => {
                    unsafe { CloseHandle(h) };
                    return Err(e);
                }
            };
            // Fail-closed identity check: the listening process must run as
            // the same user (mirror of the server-side client check). On
            // failure the stream drops and closes the handle.
            if !server_is_same_user(&stream) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "IPC: сервер pipe запущен от другого пользователя (отклонено)",
                ));
            }
            return Ok(stream);
        }
        // SAFETY: GetLastError immediately after the failed call.
        let err = unsafe { GetLastError() };
        match err {
            ERROR_PIPE_BUSY => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "IPC: все экземпляры pipe заняты (демон перегружен)",
                    ));
                }
                // SAFETY: wname lives for the call.
                let ok = unsafe {
                    WaitNamedPipeW(
                        wname.as_ptr(),
                        remaining.as_millis().min(u32::MAX as u128) as u32,
                    )
                };
                if ok == 0 {
                    // SAFETY: GetLastError immediately after the failed call.
                    let e = unsafe { GetLastError() };
                    if e == ERROR_SEM_TIMEOUT || e == ERROR_FILE_NOT_FOUND {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "IPC: ожидание свободного pipe истекло",
                        ));
                    }
                    return Err(io::Error::from_raw_os_error(e as i32));
                }
                // A instance became free — retry CreateFileW.
            }
            ERROR_FILE_NOT_FOUND => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "демон не запущен (pipe не найден)",
                ));
            }
            _ => return Err(io::Error::from_raw_os_error(err as i32)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::AtomicU32;

    fn test_pipe_name(tag: &str) -> String {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        format!(
            r"\\.\pipe\flystation-test-{}-{}-{}",
            std::process::id(),
            tag,
            SEQ.fetch_add(1, Ordering::SeqCst)
        )
    }

    #[test]
    fn pipe_name_is_sid_based_and_stable() {
        // Audit 2026-12-18, P2-5: the name must come from the account SID
        // (deterministic, unique, not the spoofable USERNAME env var) and
        // be stable across calls.
        let name = pipe_name();
        let sid = current_user_sid_string().unwrap();
        assert_eq!(name, format!(r"\\.\pipe\flystation-{sid}"));
        assert!(name.starts_with(r"\\.\pipe\flystation-S-1-"));
        assert_eq!(name, pipe_name());
    }

    #[test]
    fn roundtrip_request_response() {
        let name = test_pipe_name("roundtrip");
        let listener = PipeListener::bind_named(&name).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, ()) = listener.accept().unwrap();
            assert!(
                client_is_same_user(&stream),
                "свой процесс — свой пользователь"
            );
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut line = String::new();
            BufReader::new(&mut stream).read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "ping");
            stream.write_all(b"pong\n").unwrap();
            stream.drain_until_eof();
        });
        let mut client = connect(&name, Duration::from_secs(5)).unwrap();
        // The client-side mirror check: the server is our own process.
        assert!(server_is_same_user(&client), "сервер — свой пользователь");
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client.write_all(b"ping\n").unwrap();
        let mut line = String::new();
        BufReader::new(client).read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "pong");
        server.join().unwrap();
    }

    #[test]
    fn connect_without_listener_is_not_found() {
        let name = test_pipe_name("missing");
        let err = connect(&name, Duration::from_millis(200)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn pipe_exists_detects_listener() {
        // Audit 2026-12-18, P2-1: the CLI guard needs a real endpoint
        // presence check on Windows (the Unix socket file never exists).
        let name = test_pipe_name("exists");
        assert!(!pipe_exists(&name), "до bind pipe не существует");
        let listener = PipeListener::bind_named(&name).unwrap();
        assert!(pipe_exists(&name), "после bind pipe существует");
        drop(listener);
        assert!(
            !pipe_exists(&name),
            "после закрытия последнего экземпляра pipe исчезает"
        );
    }

    #[test]
    fn read_timeout_fires_on_silent_peer() {
        let name = test_pipe_name("timeout");
        let listener = PipeListener::bind_named(&name).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, ()) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_millis(150)))
                .unwrap();
            let mut buf = [0u8; 16];
            let err = stream.read(&mut buf).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        });
        let _client = connect(&name, Duration::from_secs(5)).unwrap();
        // The client stays silent; the server read must time out.
        server.join().unwrap();
    }

    #[test]
    fn second_accept_serves_a_new_client() {
        let name = test_pipe_name("multi");
        let listener = PipeListener::bind_named(&name).unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, ()) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream).read_line(&mut line).unwrap();
                stream.write_all(line.as_bytes()).unwrap();
                stream.drain_until_eof();
            }
        });
        for i in 0..2 {
            let mut client = connect(&name, Duration::from_secs(5)).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let msg = format!("hello{i}\n");
            client.write_all(msg.as_bytes()).unwrap();
            let mut line = String::new();
            BufReader::new(client).read_line(&mut line).unwrap();
            assert_eq!(line, msg);
        }
        server.join().unwrap();
    }
}
