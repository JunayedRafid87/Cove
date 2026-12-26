//! What Windows is asked for: addresses, folders, the "Send to" menu.
use lh_os::util::take;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::UI::Shell::*;

/// Addresses of this PC in its networks, the likeliest to be reached by a phone first, with the name of the connection.
pub fn addresses() -> Vec<(Ipv4Addr, String)> {
    let mut out: Vec<(i32, Ipv4Addr, String)> = vec![];
    unsafe {
        let mut n = 32 * 1024u32;
        for _ in 0..3 {
            // Aligned for the structures in it.
            let mut b = vec![0u64; n as usize / 8 + 1];
            let first = b.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
            let r = GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER, None, Some(first), &mut n);
            if r == 111 {
                continue; // More room is needed; `n` says how much.
            }
            if r != 0 {
                break;
            }
            let mut a = first;
            while let Some(x) = a.as_ref() {
                let name = x.FriendlyName.to_string().unwrap_or_default();
                let about = format!("{name} {}", x.Description.to_string().unwrap_or_default()).to_lowercase();
                let made_up = ["virtual", "hyper-v", "vpn", "tap-", "wintun", "wireguard", "vmware", "wsl", "bluetooth", "tailscale"].iter().any(|s| about.contains(s));
                let mut u = x.FirstUnicastAddress;
                while let Some(y) = u.as_ref() {
                    if let Some(s) = (y.Address.lpSockaddr as *const SOCKADDR_IN).as_ref().filter(|s| s.sin_family == AF_INET) {
                        let ip = Ipv4Addr::from(s.sin_addr.S_un.S_addr.to_ne_bytes());
                        // 24 is a loopback, 1 is "up".
                        if x.IfType != 24 && x.OperStatus.0 == 1 && !ip.is_link_local() && !ip.is_loopback() && !ip.is_unspecified() {
                            let score = 4 * !x.FirstGatewayAddress.is_null() as i32 + 2 * matches!(x.IfType, 6 | 71) as i32 + (x.IfType == 71) as i32 + ip.is_private() as i32 - 8 * made_up as i32;
                            out.push((-score, ip, name.clone()));
                        }
                    }
                    u = y.Next;
                }
                a = x.Next;
            }
            break;
        }
    }
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| (x.1, x.2)).collect()
}

fn known(id: &GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().map(|p| PathBuf::from(take(p))) }
}
pub fn downloads() -> PathBuf {
    known(&FOLDERID_Downloads).or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Downloads"))).unwrap_or_else(std::env::temp_dir)
}
fn send_to() -> Option<PathBuf> {
    Some(known(&FOLDERID_SendTo)?.join("Lighthouse.lnk"))
}
pub fn in_send_to() -> bool {
    send_to().is_some_and(|p| p.exists())
}
/// Put "Lighthouse" into Explorer's "Send to" menu, or take it out. True when it is as wanted.
pub fn set_send_to(on: bool) -> bool {
    let Some(p) = send_to() else { return false };
    if on {
        let exe = std::env::current_exe().unwrap_or_default();
        lh_os::apps::write_link(&p, &exe.to_string_lossy(), "share send", "Send to a device nearby").is_ok()
    } else {
        std::fs::remove_file(&p).is_ok() || !p.exists()
    }
}

/// Mark files as coming from elsewhere, as browsers do, so that Windows checks programs among them before they run.
pub fn mark(paths: &[PathBuf]) {
    fn one(p: &Path, deep: usize) {
        let Ok(m) = std::fs::symlink_metadata(p) else { return };
        if m.is_dir() && deep < 32 {
            std::fs::read_dir(p).into_iter().flatten().flatten().for_each(|e| one(&e.path(), deep + 1));
        } else if m.is_file() {
            let mut s = p.as_os_str().to_os_string();
            s.push(":Zone.Identifier");
            let _ = std::fs::write(s, "[ZoneTransfer]\r\nZoneId=3\r\n");
        }
    }
    paths.iter().for_each(|p| one(p, 0));
}
