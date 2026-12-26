//! What Windows knows about traffic, connections and programs. Nothing here needs rights.
use crate::logic::{self, Conn, SERVICES, SYSTEM};
use lh_os::image::Pixels;
use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;
use windows::core::*;
use windows::Win32::Foundation::UNICODE_STRING;
use windows::Win32::NetworkManagement::Dns::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::LibraryLoader::*;

/// What the network adapters counted since the last time.
#[derive(Default)]
pub struct Adapters {
    last: HashMap<u64, (u64, u64)>,
    primed: bool,
}
impl Adapters {
    pub fn delta(&mut self) -> (u64, u64) {
        const LOOPBACK: u32 = 24;
        const TUNNEL: u32 = 131;
        let mut now: Vec<(u64, bool, (u64, u64))> = vec![];
        unsafe {
            let mut t = std::ptr::null_mut();
            if GetIfTable2(&mut t).is_err() || t.is_null() {
                return (0, 0);
            }
            let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
            for r in rows {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                let (hardware, filter) = (flags & 1 != 0, flags & 2 != 0);
                if r.OperStatus == IfOperStatusUp && !filter && r.Type != LOOPBACK && r.Type != TUNNEL {
                    now.push((r.InterfaceLuid.Value, hardware, (r.InOctets, r.OutOctets)));
                }
            }
            FreeMibTable(t as _);
        }
        // What a VPN or a virtual switch carries passes a real adapter too.
        if now.iter().any(|n| n.1) {
            now.retain(|n| n.1);
        }
        let mut sum = (0u64, 0u64);
        for (id, _, n) in &now {
            if let Some(o) = self.last.get(id) {
                sum.0 += n.0.saturating_sub(o.0);
                sum.1 += n.1.saturating_sub(o.1);
            }
        }
        for (id, _, n) in now {
            self.last.insert(id, n);
        }
        if std::mem::replace(&mut self.primed, true) {
            sum
        } else {
            (0, 0)
        }
    }
}

#[derive(Default)]
pub struct Tables {
    buf: Vec<u8>,
}
impl Tables {
    fn fill(&mut self, ask: impl Fn(*mut std::ffi::c_void, *mut u32) -> u32) -> bool {
        const TOO_SMALL: u32 = 122;
        for _ in 0..5 {
            let mut n = self.buf.len() as u32;
            match ask(self.buf.as_mut_ptr() as _, &mut n) {
                0 => return n > 0 && !self.buf.is_empty(),
                // It may have grown until we ask again.
                TOO_SMALL => self.buf.resize(n as usize + 2048, 0),
                _ => return false,
            }
        }
        false
    }
    /// All connections to other computers, and who else may be talking without one.
    pub fn read(&mut self, tcp: &mut Vec<Conn>, udp: &mut BTreeSet<u32>) {
        tcp.clear();
        udp.clear();
        for v6 in [false, true] {
            let family = if v6 { AF_INET6.0 } else { AF_INET.0 } as u32;
            if self.fill(|p, n| unsafe { GetExtendedTcpTable(Some(p), n, false, family, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) }) {
                logic::tcp(&self.buf, v6, tcp);
            }
            if self.fill(|p, n| unsafe { GetExtendedUdpTable(Some(p), n, false, family, UDP_TABLE_OWNER_PID, 0) }) {
                logic::udp(&self.buf, v6, udp);
            }
        }
    }
}

windows_core::link!("ntdll.dll" "system" fn NtQuerySystemInformation(class: u32, info: *mut std::ffi::c_void, size: u32, needed: *mut u32) -> i32);

/// A running program, as the list of processes has it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Proc {
    pub created: i64,
    /// Bytes moved: by device calls, which is what sockets use, and by reading and writing files.
    pub other: u64,
    pub files: u64,
}
#[derive(Default)]
pub struct Processes {
    buf: Vec<u64>,
}
impl Processes {
    /// One call for all of them, also those that may not be opened.
    pub fn read(&mut self, out: &mut HashMap<u32, Proc>) {
        const ALL: u32 = 5;
        /// The size of a process in the list without its threads, on 64-bit Windows.
        const ONE: usize = 256;
        out.clear();
        for _ in 0..5 {
            let mut n = 0u32;
            let size = self.buf.len() * 8;
            let r = unsafe { NtQuerySystemInformation(ALL, self.buf.as_mut_ptr() as _, size as u32, &mut n) };
            if r >= 0 && size >= ONE {
                break;
            }
            if n as usize <= size && size > 0 {
                return;
            }
            self.buf.resize((n as usize + 65536) / 8, 0);
        }
        let bytes = self.buf.len() * 8;
        // Entries need not begin at a multiple of eight.
        let get = |at: usize| if at + 8 <= bytes { unsafe { (self.buf.as_ptr() as *const u8).add(at).cast::<u64>().read_unaligned() } } else { 0 };
        let mut at = 0;
        while at + ONE <= bytes {
            let pid = get(at + 80) as u32;
            out.insert(pid, Proc { created: get(at + 32) as i64, other: get(at + 248), files: get(at + 232).saturating_add(get(at + 240)) });
            match get(at) as u32 as usize {
                0 => break,
                next => at += next,
            }
        }
    }
}

/// The program of a process, also when the process belongs to Windows and may not be opened.
pub fn path_of(pid: u32) -> Option<String> {
    lh_os::util::process_path(pid).or_else(|| unsafe {
        const NAME: u32 = 88;
        #[repr(C)]
        struct Ask {
            pid: usize,
            name: UNICODE_STRING,
        }
        let mut b = [0u16; 1024];
        let mut a = Ask { pid: pid as usize, name: UNICODE_STRING { Length: 0, MaximumLength: 2048, Buffer: PWSTR(b.as_mut_ptr()) } };
        if NtQuerySystemInformation(NAME, &mut a as *mut _ as _, size_of::<Ask>() as u32, std::ptr::null_mut()) < 0 {
            return None;
        }
        let p = String::from_utf16_lossy(&b[..(a.name.Length as usize / 2).min(b.len())]);
        // `\Device\HarddiskVolume3\…` is what the kernel calls `C:\…`.
        ('A'..='Z').find_map(|l| {
            let mut d = [0u16; 260];
            let n = QueryDosDeviceW(&HSTRING::from(format!("{l}:")), Some(&mut d));
            let d = lh_os::util::text(&d);
            (n > 0 && !d.is_empty()).then(|| p.strip_prefix(&d).filter(|r| r.starts_with('\\')).map(|r| format!("{l}:{r}"))).flatten()
        })
    })
}
/// Under which name a process appears: its program, or a group for the parts of Windows.
pub fn key_of(pid: u32) -> String {
    if pid <= 4 {
        return SYSTEM.into();
    }
    match path_of(pid) {
        Some(p) if lh_os::util::file_stem(&p).eq_ignore_ascii_case("svchost") => SERVICES.into(),
        Some(p) if p.contains(":\\") => p,
        _ => SYSTEM.into(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub name: String,
    pub maker: String,
    pub icon: Option<Pixels>,
}
fn version(path: &str) -> Option<(String, String)> {
    unsafe {
        let p = HSTRING::from(path);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).ok()?;
        let ask = |what: &str| -> Option<Vec<u16>> {
            let (mut at, mut n) = (std::ptr::null_mut(), 0u32);
            (VerQueryValueW(b.as_ptr() as _, &HSTRING::from(what), &mut at, &mut n).as_bool() && !at.is_null() && n > 0).then(|| (0..n as usize).map(|i| (at as *const u16).add(i).read_unaligned()).collect())
        };
        // The answer counts bytes here and letters below; there are at least two words.
        let lang = ask("\\VarFileInfo\\Translation").filter(|l| l.len() >= 2).map_or("040904b0".into(), |l| format!("{:04x}{:04x}", l[0], l[1]));
        let word = |w: &str| ask(&format!("\\StringFileInfo\\{lang}\\{w}")).map(|t| lh_os::util::text(&t).trim().to_string()).filter(|t| !t.is_empty());
        Some((word("FileDescription").or_else(|| word("ProductName"))?, word("CompanyName").unwrap_or_default()))
    }
}
pub fn name(key: &str) -> (String, String) {
    match key {
        SERVICES => ("Windows services".into(), "Updates, time, looking up names and other parts of Windows".into()),
        SYSTEM => ("Windows".into(), "The system itself".into()),
        _ => match version(key) {
            Some((n, m)) if n.chars().count() <= 48 => (n, m),
            other => (lh_os::util::file_stem(key), other.map(|o| o.1).unwrap_or_default()),
        },
    }
}
pub fn info(key: &str) -> Info {
    let (name, maker) = name(key);
    let icon = (!key.starts_with('*')).then(|| lh_os::apps::icon(key, 48)).flatten();
    Info { name, maker, icon }
}

/// Names of addresses, from what Windows looked up lately: nothing is sent.
pub fn remembered(wanted: &[IpAddr], out: &mut HashMap<IpAddr, String>) {
    #[repr(C)]
    struct Entry {
        next: *mut Entry,
        name: PCWSTR,
        kind: u16,
        size: u16,
        flags: u32,
    }
    type Get = unsafe extern "system" fn(*mut *mut Entry) -> i32;
    unsafe {
        // Not in the documentation, though it has been there since Windows XP.
        let Ok(lib) = LoadLibraryExW(w!("dnsapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        let Some(get) = GetProcAddress(lib, s!("DnsGetCacheDataTable")) else { return };
        let get: Get = std::mem::transmute(get);
        let mut e: *mut Entry = std::ptr::null_mut();
        if get(&mut e) == 0 {
            return;
        }
        while !e.is_null() {
            let Entry { next, name, kind, .. } = e.read();
            if (kind == DNS_TYPE_A.0 || kind == DNS_TYPE_AAAA.0) && !name.is_null() && out.len() < wanted.len() {
                let mut r: *mut DNS_RECORDA = std::ptr::null_mut();
                if DnsQuery_W(name, DNS_TYPE(kind), DNS_QUERY_NO_WIRE_QUERY, None, &mut r, None).is_ok() {
                    let mut p = r;
                    while !p.is_null() {
                        let a = match DNS_TYPE((*p).wType) {
                            DNS_TYPE_A => Some(IpAddr::from((*p).Data.A.IpAddress.to_ne_bytes())),
                            DNS_TYPE_AAAA => Some(IpAddr::from((*p).Data.AAAA.Ip6Address.IP6Byte)),
                            _ => None,
                        };
                        if let Some(a) = a.filter(|a| wanted.contains(a)) {
                            out.entry(a).or_insert_with(|| name.to_string().unwrap_or_default());
                        }
                        p = (*p).pNext;
                    }
                }
                if !r.is_null() {
                    DnsFree(Some(r as _), DnsFreeRecordList);
                }
            }
            if !name.is_null() {
                DnsFree(Some(name.0 as _), DnsFreeFlat);
            }
            DnsFree(Some(e as _), DnsFreeFlat);
            e = next;
        }
    }
}
/// Ask the network for the name of an address. Can take seconds.
pub fn look_up(a: IpAddr) -> Option<String> {
    if logic::is_near(a) {
        return None;
    }
    unsafe {
        let mut d = WSADATA::default();
        if WSAStartup(0x0202, &mut d) != 0 {
            return None;
        }
        let mut b = [0u16; 256];
        let r = match a {
            IpAddr::V4(v) => {
                let s = SOCKADDR_IN { sin_family: AF_INET, sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(v.octets()) } }, ..Default::default() };
                GetNameInfoW(&s as *const _ as _, socklen_t(size_of_val(&s) as i32), Some(&mut b), None, NI_NAMEREQD as i32)
            }
            IpAddr::V6(v) => {
                let s = SOCKADDR_IN6 { sin6_family: AF_INET6, sin6_addr: IN6_ADDR { u: IN6_ADDR_0 { Byte: v.octets() } }, ..Default::default() };
                GetNameInfoW(&s as *const _ as _, socklen_t(size_of_val(&s) as i32), Some(&mut b), None, NI_NAMEREQD as i32)
            }
        };
        WSACleanup();
        (r == 0).then(|| lh_os::util::text(&b)).filter(|n| !n.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        let me = std::process::id();
        let mut p = HashMap::new();
        Processes::default().read(&mut p);
        assert!(p.contains_key(&me), "{p:?}");
        assert!(p[&me].created > 0);
        assert!(key_of(me).ends_with(".exe"));
        let (mut t, mut u) = (vec![], BTreeSet::new());
        Tables::default().read(&mut t, &mut u);
        println!("{t:?} {:?} {:?}", p[&me], t.iter().map(|c| (c.pid, key_of(c.pid))).collect::<Vec<_>>());
    }
}
