# Making a tool of Lighthouse

One process, one UI thread. A tool is a crate (`crates/net`, `find`, `widgets`, `share`, `walls`) with a type that implements
`lh_kit::Module`; its `page` is drawn into the main window, and it may open windows of its own with `cx.open(Spec, Box<dyn View>)`.
Read `crates/kit/src/ui.rs` (controls), `app.rs` (`Module`, `View`, `Cx`), `win.rs` (`Spec`), and `crates/app/src/settings.rs` as the example.

- The interface is immediate. `ui()` runs after events, not every frame. Controls are named (`ui.button("go", r, "Go")`), unique per `scoped`.
- Later `interact` calls lie on top of earlier ones: draw a row first, the buttons in it after.
- Ask for time with `ui.again(duration)`, `ui.anim`, `ui.spring`, `ui.enter`. Nothing may run while nothing happens or nobody looks (`Module::shown`).
- Never block the UI thread: files, network, COM searches go on a thread (`lh_os::util::thread`), results through a channel or `Arc<Mutex>`, then `Waker::wake` → `Module::wake` → `cx.repaint_all()` or `cx.repaint(win)`.
- Everything `cx` is told to do happens after the current call returns.
- Views that share state with the tool hold an `Rc<RefCell<…>>`; do not keep it borrowed across `cx.menu` or `cx.with`.
- Settings: `store::load::<T>("net")`, `store::save("net", &t)`, `T: Default + Serialize + Deserialize` with `#[serde(default)]`.
- `demo()` fills in believable made-up data and `shots()` offers other windows, for `--shot`. After `demo()` nothing real may be read or changed (`cx.still()`).
- Logic without Windows calls goes in its own module with tests. A missing icon shows as a box under Wine; use only `lh_kit::icons`, or add code points from Microsoft's Segoe Fluent Icons list that you are sure of.

## Look
Calm, few things at once, no walls of options. 14/12.5 px text, cards with `CARD` corners, 8 px grid, one `primary` button at most.
Colours only from `ui.pal`. Plain, short sentences in the interface; no exclamation marks, no technical words where a plain one exists.
12-hour or 24-hour clock from `ui.look.h24`, first weekday from `ui.look.week`.

## Building and looking
```
cargo build --profile fast 2>&1 | grep -E '^(error|warning)' -A6
scripts/wine.sh target/x86_64-pc-windows-gnu/fast/lighthouse.exe --shot net 'Z:\tmp\net.png' 1.5     # id, id:window, or all
scripts/wine.sh target/x86_64-pc-windows-gnu/fast/lighthouse.exe                                       # live, on DISPLAY :77; drive with xdotool, import -window root
cargo test --profile fast -p lh-net
```
Wine has no DirectComposition, blur or icon font, and its shell is thin: code must cope with every call failing.
