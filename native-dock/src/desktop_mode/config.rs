//! Configuration and persistence for Lumina Desktop Mode (Pro).
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Dark,
    Light,
    Auto,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Dark
    }
}

impl ThemeMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Auto => "auto",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "light" => Self::Light,
            "auto" => Self::Auto,
            _ => Self::Dark,
        }
    }

    /// Resolves whether the current Desktop Mode surface should render in light mode.
    pub fn is_light(self) -> bool {
        match self {
            Self::Dark => false,
            Self::Light => true,
            Self::Auto => system_uses_light_theme(),
        }
    }
}

fn system_uses_light_theme() -> bool {
    unsafe {
        use std::ptr::null_mut;
        use windows_sys::Win32::System::Registry::*;
        let subkey = crate::model::wide(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        );
        let value = crate::model::wide("AppsUseLightTheme");
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind: u32 = 0;
        let ok = RegQueryValueExW(
            hkey,
            value.as_ptr(),
            null_mut(),
            &mut kind,
            &mut data as *mut u32 as *mut u8,
            &mut size,
        ) == 0;
        RegCloseKey(hkey);
        ok && data != 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockPin {
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub icon_path: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationStyle {
    Banner,
    Island,
    Off,
}

impl Default for NotificationStyle {
    fn default() -> Self {
        Self::Banner
    }
}

impl NotificationStyle {
    pub fn key(self) -> &'static str {
        match self {
            Self::Banner => "banner",
            Self::Island => "island",
            Self::Off => "off",
        }
    }
    pub fn from_key(k: &str) -> Self {
        match k {
            "island" => Self::Island,
            "off" => Self::Off,
            _ => Self::Banner,
        }
    }
}

fn default_false() -> bool {
    false
}

fn default_dock_icon_size() -> f32 {
    46.0
}

fn default_dock_mag_scale() -> f32 {
    0.36
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub version: u32,
    pub enabled: bool,
    pub menu_bar: bool,
    pub dynamic_island: bool,
    pub glass_dock: bool,
    /// Off by default — user explicitly opts in to hide the Windows taskbar.
    pub hide_taskbar: bool,
    /// Hide Windows Desktop shortcut layer (`SysListView32`) safely while Desktop Mode is active.
    pub hide_desktop_icons: bool,
    pub widgets_enabled: bool,
    pub widget_calendar: bool,
    pub widget_clock: bool,
    pub widget_battery: bool,
    pub widget_system: bool,
    pub theme: ThemeMode,
    pub dock_magnification: bool,
    /// Base Dock icon size in DIPs: Small (38), Medium (44), Large (52).
    #[serde(default = "default_dock_icon_size")]
    pub dock_icon_size: f32,
    /// Dock hover magnification boost: Off (0.0), Subtle (0.20), macOS (0.36).
    #[serde(default = "default_dock_mag_scale")]
    pub dock_mag_scale: f32,
    pub dock_auto_hide: bool,
    pub dock_intelli_hide: bool,
    /// Reserve bottom screen space via AppBar so maximized windows never overlap the Dock.
    pub dock_reserve_space: bool,
    /// One-time migration flag so v1 configs with `dockIntelliHide: false` upgrade cleanly.
    #[serde(default = "default_false")]
    pub intelli_hide_migrated: bool,
    /// Notification presentation style: Top-Right macOS Glass Banner, Dynamic Island, or Off.
    pub notification_style: NotificationStyle,
    /// Hide duplicate native Windows bottom-right toast popup when Desktop Mode notifications are active.
    pub suppress_windows_toast: bool,
    pub custom_logo_path: Option<String>,
    pub pinned_apps: Vec<DockPin>,
    /// Files held temporarily in Dynamic Island's File Shelf (max 12).
    pub shelf_files: Vec<String>,
    /// 1-line focus pin displayed in Dynamic Island Focus Hub.
    pub focus_note: String,
    /// Optional custom top-left positions for the 4 square desktop cards:
    /// [calendar, clock, battery, system].
    pub widget_positions: [Option<[i32; 2]>; 4],
    /// Snapshot of Lumina's prior desktop layout before Desktop Mode was enabled,
    /// restored automatically when Desktop Mode is turned off.
    pub prior_snapshot: Option<crate::layouts::Snapshot>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            enabled: false,
            menu_bar: true,
            dynamic_island: true,
            glass_dock: true,
            hide_taskbar: true,
            hide_desktop_icons: true,
            widgets_enabled: true,
            widget_calendar: true,
            widget_clock: true,
            widget_battery: true,
            widget_system: true,
            theme: ThemeMode::Dark,
            dock_magnification: true,
            dock_icon_size: 46.0,
            dock_mag_scale: 0.36,
            dock_auto_hide: true,
            dock_intelli_hide: true,
            dock_reserve_space: false,
            intelli_hide_migrated: true,
            notification_style: NotificationStyle::Banner,
            suppress_windows_toast: true,
            custom_logo_path: None,
            pinned_apps: Vec::new(),
            shelf_files: Vec::new(),
            focus_note: String::new(),
            widget_positions: [None, None, None, None],
            prior_snapshot: None,
        }
    }
}

impl Config {
    pub fn path(root: &Path) -> PathBuf {
        root.join("config/desktop-mode.json")
    }

    pub fn load(root: &Path) -> Result<Self, String> {
        let path = Self::path(root);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(err.to_string()),
        };
        let mut cfg: Self = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Cannot read Desktop Mode settings: {e}"))?;
        if cfg.version != 1 {
            return Err("Unsupported Desktop Mode settings version.".into());
        }
        if !cfg.intelli_hide_migrated {
            cfg.intelli_hide_migrated = true;
            if !cfg.dock_reserve_space && !cfg.dock_auto_hide {
                cfg.dock_intelli_hide = true;
            }
        }
        if cfg.pinned_apps.len() > 64 {
            cfg.pinned_apps.truncate(64);
        }
        cfg.dock_icon_size = cfg.dock_icon_size.clamp(36.0, 56.0);
        cfg.dock_mag_scale = cfg.dock_mag_scale.clamp(0.0, 0.55);
        Ok(cfg)
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::model::write_config(&Self::path(root), &bytes).map_err(|e| e.to_string())
    }

    /// Serializes on the caller thread (~0.05ms) and queues onto the ordered background writer.
    pub fn save_async(&self, root: &Path) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            crate::model::write_config_async(Self::path(root), bytes);
        }
    }
}

/// Unified Pro entitlement check for Desktop Mode:
/// - Microsoft Store (MSIX): requires the `lumina_pro` add-on (`store_pro::owned()`).
/// - Portable / Source: requires `license::is_pro()` (supports `LUMINA_DEV_PRO=0/1`).
pub fn has_pro_access() -> bool {
    if crate::license::is_msix_package() {
        crate::store_pro::owned()
    } else {
        crate::license::is_pro()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_enable_full_mac_experience() {
        let cfg = Config::default();
        assert!(!cfg.enabled);
        assert!(cfg.hide_taskbar);
        assert!(cfg.dock_auto_hide);
        assert_eq!(cfg.dock_icon_size, 46.0);
        assert!(cfg.menu_bar);
        assert!(cfg.dynamic_island);
        assert!(cfg.glass_dock);
        assert!(cfg.widgets_enabled);
        assert_eq!(cfg.theme, ThemeMode::Dark);
    }

    #[test]
    fn config_round_trips_on_disk() {
        let root = std::env::temp_dir().join(format!(
            "lumen-desktop-mode-cfg-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut cfg = Config::default();
        cfg.enabled = true;
        cfg.theme = ThemeMode::Light;
        cfg.widget_positions[0] = Some([1600, 52]);
        cfg.pinned_apps.push(DockPin {
            name: "Notepad".into(),
            target: "notepad.exe".into(),
            args: None,
            icon_path: None,
        });
        cfg.save(&root).unwrap();
        let loaded = Config::load(&root).unwrap();
        assert!(loaded.enabled);
        assert_eq!(loaded.theme, ThemeMode::Light);
        assert_eq!(loaded.widget_positions[0], Some([1600, 52]));
        assert_eq!(loaded.pinned_apps.len(), 1);
        assert_eq!(loaded.pinned_apps[0].name, "Notepad");
        let _ = std::fs::remove_dir_all(&root);
    }
}
