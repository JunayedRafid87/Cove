//! Counting exactly. Windows tells only administrators which process sends what, so a second copy of
//! the program does that and nothing else: it listens to the events of the network and sends sums once
//! a second through a pipe that this side made. It takes no orders and ends with the pipe.
use crate::logic::{self, ByPid, FAILED, MOST};
use crate::{fire, sys};
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::Etw::*;
use windows::Win32::System::Pipes::*;

fn pipe_name(token: &str) -> HSTRING {
    format!(r"\\.\pipe\lighthouse-net-{token}").into()
}
fn me() -> Option<String> {
    sys::path_of(std::process::id())
}
fn same_program(pid: u32) -> bool {
    me().is_some_and(|m| sys::path_of(pid).is_some_and(|p| p.eq_ignore_ascii_case(&m)))
}

// ---- the side without rights --------------------------------------------------------------------

/// Our end of the pipe. It fails when somebody else has made one of this name.
unsafe fn make_pipe(token: &str) -> Result<std::fs::File> {
    unsafe {
        // Both ways only because the state of a one-way pipe cannot be changed; the helper never reads.
        let open = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE;
        let kind = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let h = CreateNamedPipeW(&pipe_name(token), open, kind, 1, 0, 1 << 16, 0, None);
        if h.is_invalid() {
            return Err(Error::from_thread());
        }
        Ok(std::fs::File::from(OwnedHandle::from_raw_handle(h.0)))
    }
}
/// Wait until this same program is at the other end.
fn wait_for(f: &std::fs::File, long: Duration) -> Result<()> {
    let h = HANDLE(f.as_raw_handle());
    let start = Instant::now();
    unsafe {
        while !ConnectNamedPipe(h, None).is_err_and(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult()) {
            if start.elapsed() > long {
                return Err(ERROR_TIMEOUT.to_hresult().into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut pid = 0;
        GetNamedPipeClientProcessId(h, &mut pid)?;
        if !same_program(pid) {
            return Err(E_ACCESSDENIED.into());
        }
        SetNamedPipeHandleState(h, Some(&PIPE_WAIT), None, None)
    }
}
/// Start the helper; an empty error when the user said no. Waits for the user, then for the helper.
fn connect() -> std::result::Result<std::fs::File, &'static str> {
    const FAIL: &str = "Windows did not let Lighthouse prepare for exact counting.";
    use windows::Win32::Security::Cryptography::*;
    let mut r = [0u8; 16];
    unsafe {
        if BCryptGenRandom(None, &mut r, BCRYPT_USE_SYSTEM_PREFERRED_RNG).is_err() {
            return Err(FAIL);
        }
        let token: String = r.iter().map(|b| format!("{b:02x}")).collect();
        let exe = std::env::current_exe().map_err(|_| FAIL)?;
        let file = make_pipe(&token).map_err(|_| FAIL)?;
        if !lh_os::util::run(&exe.to_string_lossy(), &format!("--net-helper count {token}"), true) {
            return Err("");
        }
        wait_for(&file, Duration::from_secs(20)).map_err(|e| if e.code() == ERROR_TIMEOUT.to_hresult() { "The part that counts exactly did not start." } else { FAIL })?;
        Ok(file)
    }
}
/// Receive until `stop` is set or the helper is gone. `news` gets None once it is connected, then the sums.
pub fn receive(stop: &AtomicBool, mut news: impl FnMut(Option<ByPid>)) -> std::result::Result<(), &'static str> {
    const GONE: &str = "Exact counting has ended; amounts are estimates again.";
    let mut f = connect()?;
    news(None);
    let mut b = vec![];
    while !stop.load(Ordering::Relaxed) {
        let mut n = [0u8; 4];
        f.read_exact(&mut n).map_err(|_| GONE)?;
        let n = u32::from_le_bytes(n);
        if n == FAILED {
            return Err("Windows did not let Lighthouse count exactly.");
        }
        if n > MOST {
            return Err(GONE);
        }
        b.resize(n as usize * 20, 0);
        f.read_exact(&mut b).map_err(|_| GONE)?;
        let mut m = ByPid::new();
        logic::unpack(&b, &mut m);
        news(Some(m));
    }
    Ok(())
}

// ---- the side with rights -----------------------------------------------------------------------

/// `--net-helper count <token>`, `block <path>`, `unblock <path>`. True when it was done.
pub fn main(args: &[String]) -> bool {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    match args {
        [w, token] if w == "count" => token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()) && count(token).is_ok(),
        [w, path] if w == "block" => fire::block(path).is_ok(),
        [w, path] if w == "unblock" => fire::unblock(path).is_ok(),
        _ => false,
    }
}

const SESSION: PCWSTR = w!("Lighthouse network");
const NETWORK: GUID = GUID::from_u128(0x7DD42A49_5329_4832_8DFD_43D979153A88);
static SUMS: Mutex<Option<ByPid>> = Mutex::new(None);

unsafe extern "system" fn heard(e: *mut EVENT_RECORD) {
    unsafe {
        let Some(e) = e.as_ref() else { return };
        if e.EventHeader.ProviderId != NETWORK || e.UserData.is_null() {
            return;
        }
        let data = std::slice::from_raw_parts(e.UserData as *const u8, e.UserDataLength as usize);
        if let Some((pid, n, received)) = logic::event(e.EventHeader.EventDescriptor.Id, data) {
            if let Ok(mut s) = SUMS.lock() {
                let s = s.get_or_insert_default().entry(pid).or_default();
                *(if received { &mut s.0 } else { &mut s.1 }) += n as u64;
            }
        }
    }
}
/// The description of the session, with room for its name behind it.
struct Properties(Vec<u64>);
impl Properties {
    fn new() -> Self {
        const SIZE: usize = size_of::<EVENT_TRACE_PROPERTIES>() + 2 * 128;
        let mut b = Properties(vec![0; SIZE.div_ceil(8)]);
        let bytes = b.0.len() as u32 * 8;
        let p = unsafe { &mut *b.at() };
        p.Wnode.BufferSize = bytes;
        p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // Time stamps of the performance counter.
        p.Wnode.ClientContext = 1;
        p.BufferSize = 64;
        p.MinimumBuffers = 4;
        p.MaximumBuffers = 32;
        p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        p.FlushTimer = 1;
        p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        b
    }
    fn at(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.0.as_mut_ptr() as _
    }
}
struct Session(CONTROLTRACE_HANDLE);
impl Session {
    fn stop_old() {
        unsafe {
            let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), SESSION, Properties::new().at(), EVENT_TRACE_CONTROL_STOP);
        }
    }
    fn start() -> Result<Session> {
        unsafe {
            // Left behind by a copy that was killed.
            Session::stop_old();
            let mut h = CONTROLTRACE_HANDLE::default();
            StartTraceW(&mut h, SESSION, Properties::new().at()).ok()?;
            let s = Session(h);
            const V4_AND_V6: u64 = 0x30;
            EnableTraceEx2(h, &NETWORK, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, V4_AND_V6, 0, 0, None).ok()?;
            Ok(s)
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            let _ = ControlTraceW(self.0, None, Properties::new().at(), EVENT_TRACE_CONTROL_STOP);
        }
    }
}

/// The end of the helper.
fn open_pipe(token: &str) -> Result<std::fs::File> {
    unsafe {
        // Whoever holds the other end may only learn who we are, not act as us; and it has to be us.
        let quiet = FILE_FLAGS_AND_ATTRIBUTES(SECURITY_SQOS_PRESENT.0 | SECURITY_IDENTIFICATION.0);
        let h = CreateFileW(&pipe_name(token), FILE_GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0, FILE_SHARE_NONE, None, OPEN_EXISTING, quiet, None)?;
        let pipe = std::fs::File::from(OwnedHandle::from_raw_handle(h.0));
        let mut pid = 0;
        GetNamedPipeServerProcessId(h, &mut pid)?;
        if !same_program(pid) {
            return Err(E_ACCESSDENIED.into());
        }
        Ok(pipe)
    }
}
fn count(token: &str) -> Result<()> {
    unsafe {
        let mut pipe = open_pipe(token)?;
        let failed = |mut p: &std::fs::File, e: Error| {
            let _ = p.write_all(&FAILED.to_le_bytes());
            // Closing at once could take the message away before it is read.
            std::thread::sleep(Duration::from_millis(500));
            e
        };
        let session = Session::start().map_err(|e| failed(&pipe, e))?;
        let mut name: Vec<u16> = SESSION.as_wide().iter().copied().chain([0]).collect();
        let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_mut_ptr()), ..Default::default() };
        log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        log.Anonymous2.EventRecordCallback = Some(heard);
        let trace = OpenTraceW(&mut log);
        if trace.Value == u64::MAX {
            return Err(failed(&pipe, Error::from_thread()));
        }
        static OVER: AtomicBool = AtomicBool::new(false);
        std::thread::spawn(move || {
            let _ = ProcessTrace(&[trace], None, None);
            OVER.store(true, Ordering::Relaxed);
        });
        // Also when nothing happened: this is how we notice that nobody listens any more.
        while !OVER.load(Ordering::Relaxed) {
            let sums = SUMS.lock().ok().and_then(|mut s| s.take()).unwrap_or_default();
            if pipe.write_all(&logic::pack(&sums)).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        drop(session);
        let _ = CloseTrace(trace);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole way of a message: our pipe, a client of this same program, and its end.
    #[test]
    fn pipe() {
        let token = format!("{:032x}", std::process::id());
        let f = unsafe { make_pipe(&token) }.unwrap();
        let t = token.clone();
        let client = std::thread::spawn(move || {
            let mut p = open_pipe(&t).unwrap();
            p.write_all(&logic::pack(&ByPid::from([(7, (1, 2))]))).unwrap();
            // Until it is read; closing takes away what is not.
            std::thread::sleep(Duration::from_millis(500));
        });
        wait_for(&f, Duration::from_secs(5)).unwrap();
        // Nobody else can stand in for it.
        assert!(unsafe { make_pipe(&token) }.is_err());
        let mut b = [0; 24];
        (&f).read_exact(&mut b).unwrap();
        let mut m = ByPid::new();
        logic::unpack(&b[4..], &mut m);
        assert_eq!(m, ByPid::from([(7, (1, 2))]));
        client.join().unwrap();
        assert!((&f).read_exact(&mut b).is_err());
    }
    #[test]
    fn refuses() {
        let run = |a: &[&str]| main(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for a in [&[][..], &["count"], &["count", "../x"], &["block", "C:\\none.exe"], &["block", "C:\\windows\\win.ini"], &["unblock", "*"], &["other", "x"]] {
            assert!(!run(a), "{a:?}");
        }
    }
}
