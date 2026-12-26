//! Installed apps, their icons, and what is pinned to the Windows taskbar.
use crate::image::{self, Pixels};
use crate::util::{reg_bytes, reg_keys, reg_text, reg_u32, take};
use smooth_core::removal::{self, Entries, Entry, Remove};
use smooth_core::startmenu;
use smooth_core::startpins::{self, Pin};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::Packaging::Appx::{GetStagedPackageOrigin, PackageOrigin, PackageOrigin_Inbox};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    /// The name Windows knows it by, valid under `shell:AppsFolder`; a `steam:` link for games.
    pub id: String,
    pub name: String,
    /// The program behind the shortcut, if there is one.
    pub target: String,
    /// The folder of a package or a game.
    pub place: String,
    /// The folder of the Start menu its shortcut is in.
    pub folder: String,
    pub remove: Remove,
}

fn prop(i: &IShellItem2, k: &PROPERTYKEY) -> String {
    unsafe { i.GetString(k).map(take).unwrap_or_default() }
}

/// Known to Windows by these names, but not to the bindings.
const fn package(pid: u32) -> PROPERTYKEY {
    PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid }
}
const PACKAGE_PLACE: PROPERTYKEY = package(15);
const PACKAGE_NAME: PROPERTYKEY = package(21);

/// Shortcuts that hand something to a common program, such as a prepared command prompt, must
/// not claim every window of that program. The flag says whether the shortcut has arguments.
fn own_targets(v: Vec<(App, bool)>) -> Vec<App> {
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_lowercase();
    let plain: std::collections::HashSet<String> = v.iter().filter(|a| !a.1).map(|a| a.0.target.to_lowercase()).collect();
    v.into_iter()
        .map(|(mut a, args)| {
            let t = a.target.to_lowercase();
            if args && (t.starts_with(&windows) || plain.contains(&t)) {
                a.target.clear();
            }
            a
        })
        .collect()
}

/// Everything in the Start menu's app list.
pub fn installed() -> Vec<App> {
    let read = || -> Result<Vec<(App, bool)>> {
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let mut out = vec![];
            loop {
                let mut one = [None];
                let mut n = 0;
                if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(i) = one[0].take() else { break };
                let Ok(id) = i.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) else { continue };
                let Ok(name) = i.GetDisplayName(SIGDN_NORMALDISPLAY) else { continue };
                let i = i.cast::<IShellItem2>().ok();
                let get = |k| i.as_ref().map(|i| prop(i, k)).unwrap_or_default();
                let mut a = App { id: take(id), name: take(name), target: get(&PKEY_Link_TargetParsingPath), ..Default::default() };
                if a.id.contains('!') {
                    a.place = get(&PACKAGE_PLACE);
                    a.remove = removable(get(&PACKAGE_NAME));
                }
                out.push((a, !get(&PKEY_Link_Arguments).is_empty()));
            }
            Ok(out)
        }
    };
    let mut v = own_targets(read().unwrap_or_default());
    tidy(&mut v);
    let entries = Entries::new(entries());
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_lowercase() + "\\";
    for a in v.iter_mut().filter(|a| !a.id.contains('!')) {
        // What only starts a part of Windows can still have been installed.
        let own = a.target.get(1..3) == Some(":\\") && !a.target.to_lowercase().starts_with(&windows);
        a.remove = match (a.id.strip_prefix(STEAM), entries.find(&a.name, if own { &a.target } else { "" })) {
            (Some(n), _) => Remove::Steam(n.into()),
            (_, Some(e)) => Remove::Entry(e.clone()),
            _ if own => Remove::List,
            _ => Remove::No,
        };
    }
    v
}
/// A shortcut in the Start menu.
struct Link {
    name: String,
    id: String,
    folder: String,
    dead: bool,
    clutter: bool,
}
/// Whether a file is there. Yes as well when its drive is not: it may come back.
fn there(p: &str) -> bool {
    Path::new(p).exists() || p.get(..3).is_some_and(|root| !Path::new(root).exists())
}
fn expand(p: &str) -> String {
    let mut parts = p.split('%');
    let mut out = parts.next().unwrap_or_default().to_string();
    while let Some(name) = parts.next() {
        match (std::env::var(name), parts.next()) {
            (Ok(v), Some(rest)) => out = out + &v + rest,
            (_, rest) => out = out + "%" + name + &rest.map(|r| format!("%{r}")).unwrap_or_default(),
        }
    }
    out
}
fn display(p: &Path) -> Option<String> {
    unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(p.as_os_str()), None).ok()?.GetDisplayName(SIGDN_NORMALDISPLAY).ok().map(take) }
}
fn read_link(path: &Path, folder: &str) -> Option<Link> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path.as_os_str()), STGM_READ).ok()?;
        let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
        let (mut target, mut args, mut icon, mut index) = ([0u16; 1024], [0u16; 2048], [0u16; 1024], 0);
        let _ = l.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32);
        let _ = l.GetArguments(&mut args);
        let _ = l.GetIconLocation(&mut icon, &mut index);
        let (target, args, icon) = (expand(&text(&target)), expand(&text(&args)), expand(&text(&icon)));
        let id = SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(path.as_os_str()), None).map(|i| prop(&i, &PKEY_AppUserModel_ID)).unwrap_or_default();
        Some(Link { name: display(path)?, id, folder: folder.into(), dead: startmenu::dead(&target, &args, &icon, there), clutter: startmenu::clutter_target(&target, &args) })
    }
}
/// All shortcuts below `dir`. What is deeper than one folder counts to the outer one, as in Windows.
fn walk(dir: &Path, folder: &str, depth: u32, out: &mut Vec<Link>) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = f.path();
        if p.is_dir() {
            let name = if folder.is_empty() { display(&p).unwrap_or_default() } else { folder.to_string() };
            if depth < 4 {
                walk(&p, &name, depth + 1, out);
            }
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
            out.extend(read_link(&p, folder));
        }
    }
}
fn links() -> Vec<Link> {
    let mut out = vec![];
    for root in ["ProgramData", "APPDATA"].iter().filter_map(std::env::var_os) {
        walk(&PathBuf::from(root).join(r"Microsoft\Windows\Start Menu\Programs"), "", 0, &mut out);
    }
    out
}
/// Leave out what only gets in the way, and note which folder the rest is in. Nothing is deleted.
fn tidy(v: &mut Vec<App>) {
    let links = links();
    v.retain_mut(|a| {
        if startmenu::clutter_target(&a.target, "") || a.id.starts_with("http") {
            return false;
        }
        if a.id.contains('!') {
            return true;
        }
        let mut mine: Vec<&Link> = links.iter().filter(|l| !l.id.is_empty() && l.id == a.id).collect();
        if mine.is_empty() {
            mine = links.iter().filter(|l| l.name.eq_ignore_ascii_case(&a.name)).collect();
        }
        // One good shortcut is enough to keep an app.
        let good: Vec<&&Link> = mine.iter().filter(|l| !l.dead && !l.clutter).collect();
        let gone = if mine.is_empty() { startmenu::dead(&a.target, "", "", there) } else { good.is_empty() };
        if gone || startmenu::clutter_name(&a.name) {
            return false;
        }
        // A shortcut outside of all folders keeps it outside.
        if good.iter().all(|l| !l.folder.is_empty()) {
            a.folder = good.first().map(|l| l.folder.clone()).unwrap_or_default();
        }
        true
    });
}
fn removable(full: String) -> Remove {
    // Windows says no to these, although they come from the Store.
    let needed = ["Microsoft.SecHealthUI_", "Microsoft.DesktopAppInstaller_"].iter().any(|n| full.starts_with(n));
    let mut from = PackageOrigin::default();
    let known = !full.is_empty() && unsafe { GetStagedPackageOrigin(&HSTRING::from(&full), &mut from) }.is_ok();
    if known && !needed && from != PackageOrigin_Inbox {
        Remove::Package(full)
    } else {
        Remove::No
    }
}

const LISTS: [(HKEY, &str); 3] = [
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
];
/// What "Installed apps" in the settings of Windows lists, except packages.
fn entries() -> Vec<Entry> {
    let mut out = vec![];
    for (n, (root, list)) in LISTS.into_iter().enumerate() {
        for k in reg_keys(root, list) {
            let at = format!("{list}\\{k}");
            let text = |v| reg_text(root, &at, v).unwrap_or_default();
            let on = |v| reg_u32(root, &at, v) == Some(1);
            let name = text("DisplayName");
            if name.is_empty() || on("SystemComponent") || on("NoRemove") || !text("ParentKeyName").is_empty() {
                continue;
            }
            let mut command = removal::msi(&text("UninstallString"));
            if command.is_empty() && on("WindowsInstaller") {
                command = format!("MsiExec.exe /X{k}");
            }
            if !command.is_empty() {
                out.push(Entry { key: format!("{n}{k}"), name, place: text("InstallLocation"), icon: text("DisplayIcon"), command });
            }
        }
    }
    out
}
/// Whether an entry is still in the list.
pub fn listed(e: &Entry) -> bool {
    let list = e.key.get(..1).and_then(|n| LISTS.get(n.parse::<usize>().ok()?));
    list.is_some_and(|(root, list)| reg_text(*root, &format!("{list}\\{}", &e.key[1..]), "DisplayName").is_some())
}

/// Start whatever removes an app. `Ok(false)`: somebody has thought better of it.
/// A package is gone when this returns; everything else asks its own questions and takes its time.
pub fn uninstall(r: &Remove) -> std::result::Result<bool, String> {
    let (program, args) = match r {
        Remove::No | Remove::List => return Ok(false),
        Remove::Package(full) => {
            use windows::Management::Deployment::PackageManager;
            let gone = PackageManager::new().and_then(|m| m.RemovePackageAsync(&HSTRING::from(full))).and_then(|o| o.join());
            let error = gone.and_then(|d| Ok((d.ExtendedErrorCode()?, d.ErrorText()?))).map_err(|e| e.message())?;
            return if error.0.is_ok() { Ok(true) } else { Err(Error::from(error.0).message()) };
        }
        Remove::Steam(n) => (format!("steam://uninstall/{n}"), String::new()),
        Remove::Entry(e) => removal::split(&e.command, |p| Path::new(p).is_file()),
    };
    if crate::util::run(&program, &args, false) {
        return Ok(true);
    }
    let e = Error::from_thread();
    if e.code() == ERROR_CANCELLED.to_hresult() {
        Ok(false)
    } else {
        Err(e.message())
    }
}

const STEAM: &str = "steam://rungameid/";
/// Installed Steam games.
pub fn steam() -> Vec<App> {
    use smooth_core::feeds::vdf;
    let Some(root) = reg_text(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath") else { return vec![] };
    let mut libs = vec![PathBuf::from(&root)];
    if let Ok(t) = std::fs::read_to_string(PathBuf::from(&root).join("steamapps/libraryfolders.vdf")) {
        libs.extend(vdf(&t, "path").into_iter().map(|p| PathBuf::from(p.replace("\\\\", "\\"))));
    }
    let mut out: Vec<App> = vec![];
    for l in libs {
        for f in std::fs::read_dir(l.join("steamapps")).into_iter().flatten().flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(f.path()) else { continue };
            if let (Some(id), Some(name)) = (vdf(&t, "appid").first(), vdf(&t, "name").first()) {
                let place = vdf(&t, "installdir").first().map(|d| l.join("steamapps/common").join(d).to_string_lossy().replace('/', "\\")).unwrap_or_default();
                let remove = Remove::Steam(id.to_string());
                let id = format!("{STEAM}{id}");
                if !name.starts_with("Steamworks") && !out.iter().any(|a| a.id == id) {
                    out.push(App { id, name: name.to_string(), place, remove, ..Default::default() });
                }
            }
        }
    }
    out
}

fn item(id: &str) -> Result<IShellItem> {
    unsafe {
        let direct = id.contains(":\\") || id.starts_with("\\\\") || id.starts_with("::");
        let p = if direct { id.to_string() } else { format!("shell:AppsFolder\\{id}") };
        SHCreateItemFromParsingName(&HSTRING::from(p), None)
    }
}

/// The icon of an app id or of any file. `px` is the wanted size in pixels.
pub fn icon(id: &str, px: i32) -> Option<Pixels> {
    if let Some(app) = id.strip_prefix(STEAM) {
        return steam_icon(app, px);
    }
    unsafe {
        let it = item(id).ok()?;
        if let Some(p) = drawn(&it, px) {
            return Some(image::trim(p));
        }
        let f: IShellItemImageFactory = it.cast().ok()?;
        let b = f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY).ok()?;
        let p = image::from_hbitmap(b);
        let _ = DeleteObject(b.into());
        p.map(image::trim)
    }
}
/// The icon straight from the file it is in. The usual way leaves every icon it has touched in a
/// list of the shell's, at 256×256 and for as long as the process lives: 48 MB for all apps here.
fn drawn(it: &IShellItem, px: i32) -> Option<Pixels> {
    unsafe {
        let x: IExtractIconW = it.BindToHandler(None, &BHID_SFUIObject).ok()?;
        let (mut path, mut index, mut flags) = ([0u16; 1024], 0, 0);
        x.GetIconLocation(GIL_FORSHELL, &mut path, &mut index, &mut flags).ok()?;
        let mut h = HICON::default();
        if flags & GIL_NOTFILENAME == 0 {
            SHDefExtractIconW(PCWSTR(path.as_ptr()), index, 0, Some(&mut h), None, px as u32).ok().ok()?;
        } else {
            x.Extract(PCWSTR(path.as_ptr()), index as u32, Some(&mut h), None, px as u32).ok()?;
        }
        let p = image::from_hicon(h);
        let _ = DestroyIcon(h);
        p
    }
}
/// A small preview of a file: the picture itself, a page, a video frame, or else its icon.
pub fn preview(path: &str, px: i32) -> Option<Pixels> {
    unsafe {
        let f: IShellItemImageFactory = item(path).ok()?.cast().ok()?;
        let b = f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_RESIZETOFIT).ok()?;
        let p = image::from_hbitmap(b);
        let _ = DeleteObject(b.into());
        p
    }
}
/// Open a picture where it can be drawn on: in the Snipping Tool, or in whatever edits pictures here.
pub fn draw_on(path: &str) -> bool {
    unsafe {
        let snip = || -> Result<u32> {
            let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
            let one: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item(path)?)?;
            m.ActivateForFile(w!("Microsoft.ScreenSketch_8wekyb3d8bbwe!App"), &one, w!("open"))
        };
        snip().is_ok() || crate::util::edit(path)
    }
}
/// The picture a program registered for its notifications, when it is no app Windows knows.
pub fn sender_icon(id: &str) -> Option<Pixels> {
    let key = format!(r"Software\Classes\AppUserModelId\{id}");
    let path = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| reg_text(root, &key, "IconUri"))?;
    image::load(&path, 128).ok()
}
fn steam_icon(app: &str, px: i32) -> Option<Pixels> {
    let root = PathBuf::from(reg_text(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath")?);
    let dir = root.join("appcache/librarycache").join(app);
    // Newer Steam keeps the square icon under a hashed name.
    let hashed = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).find(|p| p.extension().is_some_and(|e| e == "jpg") && p.file_stem().is_some_and(|s| s.len() == 40));
    let old = root.join(format!("appcache/librarycache/{app}_icon.jpg"));
    let file = hashed.or(old.exists().then_some(old));
    match file {
        Some(f) => image::load(&f.to_string_lossy(), px as u32).ok(),
        None => icon(&root.join("steam.exe").to_string_lossy().replace('/', "\\"), px),
    }
}

pub fn launch(id: &str, admin: bool) -> bool {
    if id.starts_with("steam:") {
        return crate::util::open(id);
    }
    let direct = id.contains(":\\");
    if admin && !direct {
        // Only a real program can be started as administrator.
        let target = item(id).ok().and_then(|i| i.cast::<IShellItem2>().ok()).map(|i| prop(&i, &PKEY_Link_TargetParsingPath)).unwrap_or_default();
        if !target.is_empty() {
            return crate::util::run(&target, "", true);
        }
        return crate::util::run(&format!("shell:AppsFolder\\{id}"), "", true);
    }
    crate::util::run(&if direct { id.to_string() } else { format!("shell:AppsFolder\\{id}") }, "", admin)
}

/// Ids of what is pinned to the Windows taskbar, in its order.
pub fn taskbar_pins() -> Vec<String> {
    let blob = reg_bytes(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband", "Favorites").unwrap_or_default();
    let mut out: Vec<String> = vec![];
    let mut at = 0;
    // Records of: one byte, a length, an item id list. 0xFF ends them.
    while at + 5 <= blob.len() && blob[at] != 0xFF {
        let n = u32::from_le_bytes(blob[at + 1..at + 5].try_into().unwrap()) as usize;
        let Some(list) = blob.get(at + 5..at + 5 + n) else { break };
        if let Some(id) = pin_id(list) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        at += 5 + n;
    }
    out
}
fn pin_id(list: &[u8]) -> Option<String> {
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    // Check the chain of lengths before letting the shell walk it.
    let mut at = 0;
    loop {
        let n = u16::from_le_bytes(list.get(at..at + 2)?.try_into().ok()?) as usize;
        if n == 0 {
            break;
        }
        if n < 2 {
            return None;
        }
        at += n;
    }
    unsafe {
        let i: IShellItem2 = SHCreateItemFromIDList(list.as_ptr() as *const ITEMIDLIST).ok()?;
        // Not every pin is in the app list. What is not cannot be started by its id, and has no icon there.
        let id = prop(&i, &PKEY_AppUserModel_ID);
        if !id.is_empty() && item(&id).is_ok() {
            return Some(id);
        }
        let t = prop(&i, &PKEY_Link_TargetParsingPath);
        if !t.is_empty() {
            return Some(t);
        }
        i.GetDisplayName(SIGDN_FILESYSPATH).ok().map(take)
    }
}

/// What is pinned in the Start menu of Windows. Its own file cannot be read by others, but Windows
/// writes the list down when asked. That takes a second, so the answer is kept in `copy` and asked for
/// again only after the pins have changed. `None`: nothing new since `seen`, or no answer.
pub fn start_pins(copy: &Path, seen: Option<SystemTime>) -> Option<(SystemTime, Vec<Pin>)> {
    let time = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    let own = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Packages\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\LocalState\start2.bin");
    if time(copy).is_none_or(|c| time(&own).is_some_and(|o| o > c)) {
        // Whatever goes wrong here, the last list is still good.
        let _ = export(copy);
    }
    let at = time(copy).filter(|t| seen != Some(*t))?;
    let mut pins = startpins::read(&std::fs::read_to_string(copy).ok()?, |v| std::env::var(v).ok());
    for p in &mut pins {
        if let Pin::Link(l) = p {
            if let Ok(i) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(l.path.as_str()), None) } {
                (l.id, l.target) = (prop(&i, &PKEY_AppUserModel_ID), prop(&i, &PKEY_Link_TargetParsingPath));
            }
        }
    }
    // A shortcut that is gone is no pin any more.
    pins.retain(|p| !matches!(p, Pin::Link(l) if !Path::new(&l.path).exists()));
    Some((at, pins))
}
fn export(copy: &Path) -> std::io::Result<()> {
    let new = copy.with_extension("new.json");
    let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut c = Command::new(shell);
    c.args(["-NoProfile", "-NonInteractive", "-Command", "Export-StartLayout -Path $env:LIGHTHOUSE_OUT"]).env("LIGHTHOUSE_OUT", &new);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0).status()?;
    std::fs::rename(&new, copy)
}

/// Open files with an app. `false` when there is no way to hand them over.
pub fn open_with(id: &str, target: &str, files: &[String]) -> bool {
    if id.eq_ignore_ascii_case(smooth_core::tasks::EXPLORER) {
        for f in files {
            if Path::new(f).is_dir() {
                crate::util::open(f);
            } else {
                crate::util::reveal(f);
            }
        }
        return true;
    }
    if id.contains('!') {
        return package_opens(id, files).is_ok();
    }
    let exe = if id.contains(":\\") { id } else { target };
    // A path cannot have a quotation mark in it, but a backslash at its end would hide the one we add.
    let args: Vec<String> = files.iter().map(|f| format!("\"{f}{}\"", if f.ends_with('\\') { "\\" } else { "" })).collect();
    exe.to_lowercase().ends_with(".exe") && crate::util::run(exe, &args.join(" "), false)
}
fn package_opens(id: &str, files: &[String]) -> Result<u32> {
    unsafe {
        let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
        let mut last = Err(Error::from(E_INVALIDARG));
        for f in files {
            let one: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item(f)?)?;
            last = m.ActivateForFile(&HSTRING::from(id), &one, w!("open"));
            if last.is_err() {
                break;
            }
        }
        last
    }
}
/// What was opened with an app last, newest first: name and full path. Windows keeps this list.
pub fn recent_with(id: &str, max: usize) -> Vec<(String, String)> {
    let read = || -> Result<Vec<(String, String)>> {
        unsafe {
            let l: IApplicationDocumentLists = CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)?;
            l.SetAppID(&HSTRING::from(id))?;
            let list: Common::IObjectArray = l.GetList(ADLT_RECENT, max as u32 * 3)?;
            let mut out: Vec<(String, String)> = vec![];
            for n in 0..list.GetCount()? {
                let Ok(i) = list.GetAt::<IShellItem>(n) else { continue };
                let Ok(path) = i.GetDisplayName(SIGDN_FILESYSPATH).map(take) else { continue };
                let p = Path::new(&path);
                // Do not wake a sleeping network share just to list it.
                if out.len() < max && !path.starts_with("\\\\") && p.exists() {
                    out.push((p.file_name().unwrap_or_default().to_string_lossy().into_owned(), path.clone()));
                }
            }
            Ok(out)
        }
    };
    read().unwrap_or_default()
}

/// Recently used documents, newest first: name and full path.
pub fn recent(max: usize) -> Vec<(String, String)> {
    let Some(dir) = std::env::var_os("APPDATA") else { return vec![] };
    let dir = PathBuf::from(dir).join(r"Microsoft\Windows\Recent");
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "lnk"))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut out: Vec<(String, String)> = vec![];
    for (_, p) in v.into_iter().take(max * 4) {
        if let Some(t) = link_target(&p.to_string_lossy()) {
            let path = Path::new(&t);
            // Do not wake a sleeping network share just to list it.
            if !t.starts_with("\\\\") && path.is_file() && !out.iter().any(|o| o.1 == t) {
                out.push((path.file_name().unwrap_or_default().to_string_lossy().into_owned(), t));
            }
        }
        if out.len() == max {
            break;
        }
    }
    out
}
fn link_target(lnk: &str) -> Option<String> {
    unsafe {
        let i: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(lnk), None).ok()?;
        Some(prop(&i, &PKEY_Link_TargetParsingPath)).filter(|t| !t.is_empty())
    }
}

/// Put a shortcut to a program in a folder.
pub fn write_link(at: &Path, exe: &str, args: &str, about: &str) -> Result<()> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe))?;
        l.SetArguments(&HSTRING::from(args))?;
        l.SetDescription(&HSTRING::from(about))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_shortcut_with_arguments_does_not_own_the_program() {
        let a = |n: &str, t: &str| App { id: n.into(), name: n.into(), target: t.into(), ..Default::default() };
        let cmd = format!("{}\\system32\\cmd.exe", std::env::var("SystemRoot").unwrap());
        let v = own_targets(vec![(a("Build prompt", &cmd), true), (a("Mail", r"C:\B\brave.exe"), true), (a("Brave", r"C:\B\brave.exe"), false), (a("Discord", r"C:\D\Update.exe"), true)]);
        assert_eq!(v.iter().map(|a| a.target.is_empty()).collect::<Vec<_>>(), [true, true, false, false]);
    }
}
