//! Rules of the Windows Firewall. Reading needs no rights; changing happens only in the helper, and
//! only ever to rules whose name begins with ours.
use crate::logic::is_program;
use windows::core::*;
use windows::Win32::Foundation::VARIANT_TRUE;
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Variant::*;

const OURS: &str = "Lighthouse: ";
const EVERYWHERE: i32 = NET_FW_PROFILE2_ALL.0;

fn policy() -> Result<INetFwPolicy2> {
    unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }
}
fn ours(p: &INetFwPolicy2) -> Result<Vec<INetFwRule>> {
    unsafe {
        let e: IEnumVARIANT = p.Rules()?._NewEnum()?.cast()?;
        let mut out = vec![];
        loop {
            let (mut v, mut n) = ([VARIANT::default()], 0u32);
            if e.Next(&mut v, &mut n) != windows::Win32::Foundation::S_OK || n == 0 {
                return Ok(out);
            }
            let r = IDispatch::try_from(&v[0]).and_then(|d| d.cast::<INetFwRule>());
            let _ = VariantClear(&mut v[0]);
            if let Ok(r) = r {
                if r.Name().is_ok_and(|n| n.to_string().starts_with(OURS)) {
                    out.push(r);
                }
            }
        }
    }
}
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Programs that are blocked by us, and whether the firewall is on where the computer is now.
pub fn blocked() -> Result<(Vec<String>, bool)> {
    let p = policy()?;
    let mut out: Vec<String> = vec![];
    unsafe {
        for r in ours(&p)? {
            let on = r.Enabled().is_ok_and(|e| e.as_bool()) && r.Action().is_ok_and(|a| a == NET_FW_ACTION_BLOCK) && r.Direction().is_ok_and(|d| d == NET_FW_RULE_DIR_OUT);
            if let Ok(a) = r.ApplicationName() {
                let a = a.to_string();
                if on && !a.is_empty() && !out.iter().any(|o| same(o, &a)) {
                    out.push(a);
                }
            }
        }
        out.sort_by_key(|p| lh_os::util::file_stem(p).to_lowercase());
        let at = p.CurrentProfileTypes()?;
        let on = [NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC].iter().all(|k| at & k.0 == 0 || p.get_FirewallEnabled(*k).is_ok_and(|e| e.as_bool()));
        Ok((out, on))
    }
}

/// Runs in the helper, with rights.
pub fn block(path: &str) -> Result<()> {
    if !is_program(path) || !std::path::Path::new(path).is_file() {
        return Err(windows::Win32::Foundation::E_INVALIDARG.into());
    }
    // Never twice.
    unblock(path)?;
    let name: String = crate::sys::name(path).0.chars().filter(|c| *c != '|' && !c.is_control()).collect();
    unsafe {
        let rules = policy()?.Rules()?;
        for dir in [NET_FW_RULE_DIR_OUT, NET_FW_RULE_DIR_IN] {
            let r: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
            r.SetName(&BSTR::from(format!("{OURS}{name}")))?;
            r.SetDescription(&"Made by Lighthouse when you chose to block this program.".into())?;
            r.SetApplicationName(&path.into())?;
            r.SetDirection(dir)?;
            r.SetAction(NET_FW_ACTION_BLOCK)?;
            r.SetProfiles(EVERYWHERE)?;
            r.SetEnabled(VARIANT_TRUE)?;
            rules.Add(&r)?;
        }
    }
    Ok(())
}
/// Runs in the helper, with rights. The program itself may be gone by now.
pub fn unblock(path: &str) -> Result<()> {
    if !is_program(path) {
        return Err(windows::Win32::Foundation::E_INVALIDARG.into());
    }
    unsafe {
        let p = policy()?;
        let rules = p.Rules()?;
        for (i, r) in ours(&p)?.into_iter().enumerate() {
            if r.ApplicationName().is_ok_and(|a| same(&a.to_string(), path)) {
                // Rules are removed by name, and two programs can have the same one.
                let once = BSTR::from(format!("{OURS}to be removed {}-{i}", std::process::id()));
                r.SetName(&once)?;
                rules.Remove(&once)?;
            }
        }
    }
    Ok(())
}
