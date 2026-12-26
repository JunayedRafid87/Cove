//! Settings: one small TOML file per tool in `%LOCALAPPDATA%\Lighthouse`.
use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};

pub fn dir() -> PathBuf {
    lh_os::util::data_dir()
}
/// What was saved under `name`, or the default when there is nothing or it cannot be read.
pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    let p = dir().join(format!("{name}.toml"));
    let Ok(s) = std::fs::read_to_string(&p) else { return T::default() };
    toml::from_str(&s).unwrap_or_else(|_| {
        // Keep what could not be read, so that nothing is lost by the next save.
        let _ = std::fs::copy(&p, p.with_extension("toml.bad"));
        T::default()
    })
}
pub fn save<T: Serialize>(name: &str, v: &T) {
    if let Ok(s) = toml::to_string_pretty(v) {
        write(&dir().join(format!("{name}.toml")), s.as_bytes());
    }
}
/// Write a file so that a crash leaves either the old one or the new one.
pub fn write(p: &Path, b: &[u8]) -> bool {
    let _ = p.parent().map(std::fs::create_dir_all);
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, p)).is_ok()
}
