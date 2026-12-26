//! Whether the Windows Firewall lets devices nearby reach Lighthouse. Looking needs no rights. Changing it happens
//! only in a copy with rights, after a click and Windows' own question, and only for this one program.
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{S_OK, VARIANT_TRUE};
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Variant::*;

const NAME: &str = "Lighthouse sharing";
const PROFILES: [NET_FW_PROFILE_TYPE2; 3] = [NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC];
const TCP: i32 = 6;
const ANY: i32 = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gate {
    /// Not looked yet, or Windows did not say.
    #[default]
    Unknown,
    Open,
    /// No rule lets others in, or one keeps them out.
    Shut,
    /// Windows is told to let nobody in, whatever the rules say.
    Sealed,
}

/// What a rule says about others reaching this program.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Says {
    allow: bool,
    /// The kinds of network it is for, as bits.
    profiles: i32,
    protocol: i32,
}
/// From the rules for this program: is a web page of it reached in all the networks this PC is in?
fn verdict(rules: &[Says], now: i32) -> Gate {
    let web = |r: &&Says| r.protocol == TCP || r.protocol == ANY;
    let shut = rules.iter().filter(web).any(|r| !r.allow && r.profiles & now != 0);
    let open = rules.iter().filter(web).filter(|r| r.allow).fold(0, |a, r| a | r.profiles);
    if !shut && open & now == now { Gate::Open } else { Gate::Shut }
}

fn me() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}
fn policy() -> Result<INetFwPolicy2> {
    unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }
}
/// The rules about others coming in to this program.
fn mine(p: &INetFwPolicy2) -> Result<Vec<INetFwRule>> {
    let me = me().to_lowercase();
    let mut out = vec![];
    unsafe {
        let e: IEnumVARIANT = p.Rules()?._NewEnum()?.cast()?;
        loop {
            let (mut v, mut n) = ([VARIANT::default()], 0u32);
            if e.Next(&mut v, &mut n) != S_OK || n == 0 {
                return Ok(out);
            }
            let r = IDispatch::try_from(&v[0]).and_then(|d| d.cast::<INetFwRule>());
            let _ = VariantClear(&mut v[0]);
            let Ok(r) = r else { continue };
            if r.ApplicationName().is_ok_and(|a| a.to_string().to_lowercase() == me) && r.Direction().is_ok_and(|d| d == NET_FW_RULE_DIR_IN) {
                out.push(r);
            }
        }
    }
}

/// Look. Takes a moment, so not on the thread of the windows.
pub fn look() -> Gate {
    (|| unsafe {
        let p = policy()?;
        let now = p.CurrentProfileTypes()?;
        let guarded = |k: &NET_FW_PROFILE_TYPE2| now & k.0 != 0 && p.get_FirewallEnabled(*k).is_ok_and(|e| e.as_bool());
        let on: Vec<_> = PROFILES.into_iter().filter(guarded).collect();
        if on.iter().any(|k| p.get_BlockAllInboundTraffic(*k).is_ok_and(|b| b.as_bool())) {
            return Ok(Gate::Sealed);
        }
        let mut rules = vec![];
        for r in mine(&p)? {
            // A rule for some ports or some devices only says nothing certain about ours.
            let any = |s: Result<BSTR>| s.is_ok_and(|s| s.is_empty() || s == "*");
            let near = r.RemoteAddresses().is_ok_and(|s| s.is_empty() || s == "*" || s.to_string().eq_ignore_ascii_case("LocalSubnet"));
            let allow = r.Action()? == NET_FW_ACTION_ALLOW;
            if r.Enabled()?.as_bool() && (!allow || any(r.LocalPorts()) && near) {
                rules.push(Says { allow, profiles: r.Profiles()?, protocol: r.Protocol()? });
            }
        }
        // Where everybody is let in by default, only a rule against it matters.
        for k in on.iter().filter(|k| p.get_DefaultInboundAction(**k).is_ok_and(|a| a == NET_FW_ACTION_ALLOW)) {
            rules.push(Says { allow: true, profiles: k.0, protocol: ANY });
        }
        Ok::<_, Error>(verdict(&rules, on.iter().fold(0, |a, k| a | k.0)))
    })()
    .unwrap_or_default()
}

/// Let Windows ask the user, and a copy with rights change it. None when the user said no.
pub fn ask() -> Option<Gate> {
    if !lh_os::util::run(&me(), "--share-helper allow", true) {
        return None;
    }
    let mut g = Gate::Unknown;
    for _ in 0..15 {
        std::thread::sleep(Duration::from_millis(400));
        g = look();
        if g == Gate::Open {
            break;
        }
    }
    Some(g)
}

/// `--share-helper allow` or `forget`, with rights. True when it was done.
pub fn helper(args: &[String]) -> bool {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    match args {
        [w] if w == "allow" => allow().is_ok(),
        [w] if w == "forget" => policy().and_then(|p| clear(&p)).is_ok(),
        _ => false,
    }
}
/// Take away what is there about others coming in to this program: ours from before, and the rules against it
/// that Windows makes when its question is closed. They would win over a rule that allows.
fn clear(p: &INetFwPolicy2) -> Result<()> {
    unsafe {
        let rules = p.Rules()?;
        for (i, r) in mine(p)?.into_iter().enumerate() {
            if r.Name().is_ok_and(|n| n == NAME) || r.Action().is_ok_and(|a| a == NET_FW_ACTION_BLOCK) {
                // Rules are removed by name, and others can have the same one.
                let once = BSTR::from(format!("{NAME} to be removed {}-{i}", std::process::id()));
                r.SetName(&once)?;
                rules.Remove(&once)?;
            }
        }
    }
    Ok(())
}
fn allow() -> Result<()> {
    unsafe {
        let p = policy()?;
        clear(&p)?;
        let r: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
        r.SetName(&NAME.into())?;
        r.SetDescription(&"Made by Lighthouse when you chose to let devices in your own network reach it.".into())?;
        r.SetApplicationName(&me().as_str().into())?;
        r.SetDirection(NET_FW_RULE_DIR_IN)?;
        r.SetAction(NET_FW_ACTION_ALLOW)?;
        // Any kind of network, as home Wi-Fi is often marked public; but only devices in the same one.
        r.SetProfiles(NET_FW_PROFILE2_ALL.0)?;
        r.SetRemoteAddresses(&"LocalSubnet".into())?;
        r.SetEnabled(VARIANT_TRUE)?;
        p.Rules()?.Add(&r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_the_rules_come_to() {
        let (private, public) = (NET_FW_PROFILE2_PRIVATE.0, NET_FW_PROFILE2_PUBLIC.0);
        let r = |allow, profiles, protocol| Says { allow, profiles, protocol };
        assert_eq!(verdict(&[], public), Gate::Shut);
        // The firewall is off here.
        assert_eq!(verdict(&[], 0), Gate::Open);
        assert_eq!(verdict(&[r(true, private, TCP)], public), Gate::Shut);
        assert_eq!(verdict(&[r(true, private, TCP)], private | public), Gate::Shut);
        assert_eq!(verdict(&[r(true, private | public, ANY)], public), Gate::Open);
        assert_eq!(verdict(&[r(true, public, 17)], public), Gate::Shut);
        // Against wins.
        assert_eq!(verdict(&[r(true, i32::MAX, ANY), r(false, public, TCP)], public), Gate::Shut);
        assert_eq!(verdict(&[r(true, i32::MAX, ANY), r(false, private, TCP)], public), Gate::Open);
    }
}
