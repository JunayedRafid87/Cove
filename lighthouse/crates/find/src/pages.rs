//! Pages of the Windows settings and the older tools, with the words people use for them.
//! The addresses are those of Microsoft's list of `ms-settings:` links.

/// Title, address, other words.
pub const PAGES: &[(&str, &str, &[&str])] = &[
    ("Bluetooth and devices", "ms-settings:bluetooth", &["bluetooth", "headphones", "pair", "connect device"]),
    ("Printers and scanners", "ms-settings:printers", &["printer", "scan", "print"]),
    ("Mouse", "ms-settings:mousetouchpad", &["pointer speed", "scroll", "cursor"]),
    ("Touchpad", "ms-settings:devices-touchpad", &["gestures", "trackpad"]),
    ("Typing", "ms-settings:typing", &["autocorrect", "keyboard", "suggestions"]),
    ("AutoPlay", "ms-settings:autoplay", &["usb", "memory card"]),
    ("Display", "ms-settings:display", &["screen", "resolution", "scale", "brightness", "monitor", "hdr"]),
    ("Advanced display", "ms-settings:display-advanced", &["refresh rate", "hertz", "hz"]),
    ("Graphics", "ms-settings:display-advancedgraphics", &["gpu", "graphics card"]),
    ("Night light", "ms-settings:nightlight", &["blue light", "warm colours", "eyes"]),
    ("Sound", "ms-settings:sound", &["audio", "volume", "speakers", "microphone", "output"]),
    ("Volume mixer", "ms-settings:apps-volume", &["app volume", "sound per app"]),
    ("Notifications", "ms-settings:notifications", &["do not disturb", "alerts", "messages"]),
    ("Focus", "ms-settings:quiethours", &["quiet", "concentration"]),
    ("Power and battery", "ms-settings:powersleep", &["sleep", "screen off", "energy", "battery"]),
    ("Battery saver", "ms-settings:batterysaver", &["energy saver", "battery"]),
    ("Storage", "ms-settings:storagesense", &["disk space", "free space", "clean up", "drive"]),
    ("Multitasking", "ms-settings:multitasking", &["snap windows", "alt tab", "virtual desktops"]),
    ("For developers", "ms-settings:developers", &["developer mode", "sudo"]),
    ("Activation", "ms-settings:activation", &["licence", "product key"]),
    ("Clipboard", "ms-settings:clipboard", &["copy", "clipboard history"]),
    ("Remote Desktop", "ms-settings:remotedesktop", &["rdp"]),
    ("About this PC", "ms-settings:about", &["computer name", "rename pc", "system information", "windows version", "ram", "specs"]),
    ("Wi-Fi", "ms-settings:network-wifi", &["wifi", "wireless", "internet", "wlan"]),
    ("Network and internet", "ms-settings:network-status", &["connection", "ip address", "data usage"]),
    ("Ethernet", "ms-settings:network-ethernet", &["cable", "lan"]),
    ("VPN", "ms-settings:network-vpn", &["private network"]),
    ("Proxy", "ms-settings:network-proxy", &[]),
    ("Mobile hotspot", "ms-settings:network-mobilehotspot", &["share internet", "tethering"]),
    ("Airplane mode", "ms-settings:network-airplanemode", &["flight mode"]),
    ("Personalisation", "ms-settings:personalization", &["personalization", "look", "appearance"]),
    ("Background", "ms-settings:personalization-background", &["wallpaper", "desktop picture"]),
    ("Colours", "ms-settings:personalization-colors", &["colors", "dark mode", "light mode", "accent", "transparency"]),
    ("Lock screen", "ms-settings:lockscreen", &["login picture"]),
    ("Themes", "ms-settings:themes", &["desktop icons"]),
    ("Fonts", "ms-settings:fonts", &["typefaces", "install font"]),
    ("Start", "ms-settings:personalization-start", &["start menu"]),
    ("Taskbar", "ms-settings:taskbar", &["tray icons", "hide taskbar", "task bar"]),
    ("Installed apps", "ms-settings:appsfeatures", &["uninstall", "remove program", "apps and features", "programs"]),
    ("Default apps", "ms-settings:defaultapps", &["default browser", "file types", "open with"]),
    ("Startup apps", "ms-settings:startupapps", &["autostart", "start with windows", "boot"]),
    ("Optional features", "ms-settings:optionalfeatures", &["add feature", "openssh"]),
    ("Your info", "ms-settings:yourinfo", &["account picture", "profile"]),
    ("Email and accounts", "ms-settings:emailandaccounts", &["mail"]),
    ("Sign-in options", "ms-settings:signinoptions", &["password", "pin", "windows hello", "fingerprint", "face"]),
    ("Other users", "ms-settings:otherusers", &["add user", "family", "accounts"]),
    ("Date and time", "ms-settings:dateandtime", &["clock", "time zone"]),
    ("Language and region", "ms-settings:regionlanguage", &["keyboard layout", "language", "country", "format"]),
    ("Speech", "ms-settings:speech", &["voice"]),
    ("Game Mode", "ms-settings:gaming-gamemode", &["gaming"]),
    ("Game Bar", "ms-settings:gaming-gamebar", &["xbox", "record game"]),
    ("Text size", "ms-settings:easeofaccess-display", &["bigger text", "font size", "accessibility"]),
    ("Mouse pointer and touch", "ms-settings:easeofaccess-mousepointer", &["cursor size", "pointer colour"]),
    ("Magnifier", "ms-settings:easeofaccess-magnifier", &["zoom"]),
    ("Contrast themes", "ms-settings:easeofaccess-highcontrast", &["high contrast"]),
    ("Visual effects", "ms-settings:easeofaccess-visualeffects", &["animations", "transparency effects", "scrollbars"]),
    ("Narrator", "ms-settings:easeofaccess-narrator", &["screen reader"]),
    ("Captions", "ms-settings:easeofaccess-closedcaptioning", &["subtitles", "live captions"]),
    ("Privacy and security", "ms-settings:privacy", &["permissions"]),
    ("Camera privacy", "ms-settings:privacy-webcam", &["webcam", "camera access"]),
    ("Microphone privacy", "ms-settings:privacy-microphone", &["microphone access"]),
    ("Location", "ms-settings:privacy-location", &["gps"]),
    ("Windows Security", "windowsdefender:", &["antivirus", "defender", "virus"]),
    ("Windows Update", "ms-settings:windowsupdate", &["updates", "check for updates", "upgrade"]),
    ("Update history", "ms-settings:windowsupdate-history", &["uninstall update"]),
    ("Recovery", "ms-settings:recovery", &["reset pc", "reinstall windows", "uefi", "advanced startup"]),
    ("Troubleshoot", "ms-settings:troubleshoot", &["fix problems", "help"]),
    ("Find my device", "ms-settings:findmydevice", &["lost"]),
    ("Backup", "ms-settings:backup", &["onedrive backup", "sync"]),
    ("Control Panel", "control.exe", &["old settings"]),
    ("Device Manager", "devmgmt.msc", &["drivers", "hardware"]),
    ("Disk Management", "diskmgmt.msc", &["partition", "format drive"]),
    ("Task Manager", "taskmgr.exe", &["processes", "end task", "kill", "cpu usage"]),
    ("Services", "services.msc", &[]),
    ("Event Viewer", "eventvwr.msc", &["logs", "errors"]),
    ("Registry Editor", "regedit.exe", &["registry"]),
    ("Programs and Features", "appwiz.cpl", &["uninstall", "add remove programs"]),
    ("Network connections", "ncpa.cpl", &["network adapter", "adapters", "dns"]),
    ("Sound devices", "mmsys.cpl", &["old sound settings", "playback devices", "recording devices"]),
    ("Power plans", "powercfg.cpl", &["power options", "lid", "high performance"]),
    ("System Properties", "sysdm.cpl", &["virtual memory", "page file", "performance options"]),
    ("Environment variables", "rundll32.exe sysdm.cpl,EditEnvironmentVariables", &["path variable", "env"]),
    ("Mouse Properties", "main.cpl", &["double click speed", "pointer scheme"]),
    ("Firewall", "firewall.cpl", &["windows defender firewall", "block program"]),
];

#[cfg(test)]
mod tests {
    #[test]
    fn no_page_twice() {
        let mut t: Vec<_> = super::PAGES.iter().map(|p| p.0).collect();
        let mut u: Vec<_> = super::PAGES.iter().map(|p| p.1).collect();
        for v in [&mut t, &mut u] {
            let n = v.len();
            v.sort();
            v.dedup();
            assert_eq!(v.len(), n);
        }
    }
}
