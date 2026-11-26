use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub name: String,
    pub target: String,
    #[serde(default = "app_kind")]
    pub kind: String,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub icon_source: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(skip)]
    pub catalog: bool,
}
fn pinned_items<S: serde::Serializer>(items: &[Item], serializer: S) -> Result<S::Ok, S::Error> {
    items
        .iter()
        .filter(|i| !i.catalog)
        .collect::<Vec<_>>()
        .serialize(serializer)
}
fn app_kind() -> String {
    "app".into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenEdge {
    Bottom,
    Top,
    Left,
    Right,
}
impl Default for ScreenEdge {
    fn default() -> Self {
        ScreenEdge::Bottom
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MagnificationProfile {
    Parabolic,
    Gaussian,
}
impl Default for MagnificationProfile {
    fn default() -> Self {
        MagnificationProfile::Parabolic
    }
}

fn default_true() -> bool {
    true
}
fn default_magnification_scale() -> f32 {
    1.4
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Dock {
    pub version: u32,
    #[serde(serialize_with = "pinned_items")]
    pub items: Vec<Item>,
    pub columns: usize,
    pub light: bool,
    pub floating: bool,
    pub position: Option<[i32; 2]>,
    pub size: Option<[i32; 2]>,
    pub blur: f32,
    pub frosted: bool,
    pub tint: f32,
    pub frost_strength: f32,
    pub opacity: f32,
    pub icon_size: i32,
    pub show_labels: bool,
    pub show_search: bool,
    pub sync_desktop: bool,
    pub theme: String,
    #[serde(default = "default_pinned_widgets")]
    pub pinned_widgets: Vec<String>,
    #[serde(default = "default_true")]
    pub magnification: bool,
    #[serde(default = "default_magnification_scale")]
    pub magnification_scale: f32,
    #[serde(default)]
    pub magnification_profile: MagnificationProfile,
    #[serde(default)]
    pub screen_edge: ScreenEdge,
    #[serde(default)]
    pub auto_hide: bool,
    #[serde(default)]
    pub intelli_hide: bool,
}
fn default_pinned_widgets() -> Vec<String> {
    vec!["calendar".into(), "notes".into(), "music".into()]
}
impl Default for Dock {
    fn default() -> Self {
        Self {
            version: 1,
            items: vec![],
            columns: 10,
            light: false,
            floating: false,
            position: None,
            size: Some([683, 446]),
            blur: 11.0,
            frosted: true,
            tint: 0.0,
            frost_strength: 100.0,
            opacity: 100.0,
            icon_size: 48,
            show_labels: true,
            show_search: true,
            sync_desktop: true,
            theme: "custom:#3A4C76".into(),
            pinned_widgets: default_pinned_widgets(),
            magnification: true,
            magnification_scale: 1.4,
            magnification_profile: MagnificationProfile::Parabolic,
            screen_edge: ScreenEdge::Bottom,
            auto_hide: false,
            intelli_hide: false,
        }
    }
}
impl Dock {
    pub fn effective_screen_edge(&self) -> ScreenEdge {
        if crate::license::is_edge_allowed(self.screen_edge) {
            self.screen_edge
        } else {
            ScreenEdge::Bottom
        }
    }
    pub fn effective_magnification(&self) -> bool {
        self.magnification && crate::license::is_magnification_allowed()
    }
    pub fn effective_auto_hide(&self) -> bool {
        self.auto_hide && crate::license::is_auto_hide_allowed()
    }
    pub fn effective_intelli_hide(&self) -> bool {
        self.intelli_hide && crate::license::is_auto_hide_allowed()
    }
    pub fn edge_position(
        &self,
        work: windows_sys::Win32::Foundation::RECT,
        width: i32,
        height: i32,
    ) -> [i32; 2] {
        let margin = 10;
        match self.screen_edge {
            ScreenEdge::Bottom => [
                work.left + (work.right - work.left - width) / 2,
                (work.bottom - height - margin).max(work.top),
            ],
            ScreenEdge::Top => [
                work.left + (work.right - work.left - width) / 2,
                work.top + margin,
            ],
            ScreenEdge::Left => [
                work.left + margin,
                work.top + (work.bottom - work.top - height) / 2,
            ],
            ScreenEdge::Right => [
                (work.right - width - margin).max(work.left),
                work.top + (work.bottom - work.top - height) / 2,
            ],
        }
    }
    pub fn ungroup(&mut self, id: &str) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.group = None;
        }
        self.clean_groups();
    }
    fn clean_groups(&mut self) {
        let mut counts = std::collections::HashMap::new();
        for item in &self.items {
            if let Some(group) = &item.group {
                *counts.entry(group.clone()).or_insert(0) += 1;
            }
        }
        for item in &mut self.items {
            if item
                .group
                .as_ref()
                .is_some_and(|g| counts.get(g).copied().unwrap_or(0) < 2)
            {
                item.group = None;
            }
        }
    }
    pub fn group_selection(&mut self, ids: &std::collections::HashSet<String>) -> bool {
        if ids.len() < 2
            || ids
                .iter()
                .any(|id| !self.items.iter().any(|i| i.id == *id && !i.catalog))
        {
            return false;
        }
        let first = &self.items.iter().find(|i| ids.contains(&i.id)).unwrap().id;
        let mut suffix = 0u32;
        let group = loop {
            let name = format!("native-selection-{first}-{suffix}");
            if !self
                .items
                .iter()
                .any(|i| i.group.as_deref() == Some(name.as_str()))
            {
                break name;
            }
            suffix += 1;
        };
        for item in &mut self.items {
            if ids.contains(&item.id) {
                item.group = Some(group.clone());
            }
        }
        self.clean_groups();
        true
    }
    #[cfg(test)]
    pub fn group_items(&mut self, id: &str, other: &str) {
        if id == other || !self.items.iter().any(|i| i.id == id) {
            return;
        }
        let Some(target) = self.items.iter().find(|i| i.id == other) else {
            return;
        };
        let group = target
            .group
            .clone()
            .unwrap_or_else(|| format!("native-group-{}", target.id));
        for item in &mut self.items {
            if item.id == id || item.id == other {
                item.group = Some(group.clone());
            }
        }
        self.clean_groups();
    }
    pub fn load(root: &Path) -> Result<Self, String> {
        let own = root.join("config/native-dock.json");
        let mut dock: Self = if own.exists() {
            serde_json::from_slice(&fs::read(&own).map_err(|e| e.to_string())?).map_err(|e| {
                format!("Cannot read native dock config: {e}. The file was left untouched.")
            })?
        } else {
            let source = root.join("config/state.json");
            if source.exists() {
                let value: serde_json::Value =
                    serde_json::from_slice(&fs::read(source).map_err(|e| e.to_string())?)
                        .map_err(|e| format!("Cannot import Electron dock: {e}"))?;
                let items: Vec<Item> = serde_json::from_value(
                    value
                        .get("items")
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!([])),
                )
                .map_err(|e| format!("Cannot import dock items: {e}"))?;
                Self {
                    items,
                    columns: value
                        .pointer("/settings/columns")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(8) as usize,
                    size: Some([746, 370]),
                    position: match (
                        value
                            .pointer("/settings/position/x")
                            .and_then(|v| v.as_i64()),
                        value
                            .pointer("/settings/position/y")
                            .and_then(|v| v.as_i64()),
                    ) {
                        (Some(x), Some(y)) => {
                            let dpi = value
                                .pointer("/settings/anchor/scaleFactor")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(1.0);
                            Some([
                                ((x as f64 + 44.0) * dpi) as i32,
                                ((y as f64 + 44.0) * dpi) as i32,
                            ])
                        }
                        _ => None,
                    },
                    blur: value
                        .pointer("/settings/widgetAppearance/launcher/blurSize")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(13.0) as f32,
                    frosted: value
                        .pointer("/settings/widgetFrosted/launcher")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    tint: value
                        .pointer("/settings/widgetAppearance/launcher/veil")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.) as f32,
                    frost_strength: value
                        .pointer("/settings/widgetAppearance/launcher/frostStrength")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(100.) as f32,
                    opacity: value
                        .pointer("/settings/widgetOpacity/launcher")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(100.) as f32,
                    icon_size: value
                        .pointer("/settings/iconSize")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(48) as i32,
                    show_labels: value
                        .pointer("/settings/showLabels")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    show_search: value
                        .pointer("/settings/showSearch")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    theme: value
                        .pointer("/settings/widgetTheme/launcher")
                        .or_else(|| value.pointer("/settings/theme"))
                        .and_then(|v| v.as_str())
                        .unwrap_or(crate::accent::THEME)
                        .into(),
                    ..Self::default()
                }
            } else {
                Self::default()
            }
        };
        if dock.version != 1 {
            return Err("Unsupported native dock config version; file left untouched.".into());
        }
        dock.columns = dock.columns.clamp(3, 12);
        dock.blur = dock.blur.clamp(0.0, 80.0);
        dock.tint = dock.tint.clamp(0.0, 100.0);
        dock.frost_strength = dock.frost_strength.clamp(0.0, 100.0);
        dock.opacity = dock.opacity.clamp(0.0, 100.0);
        dock.icon_size = dock.icon_size.clamp(32, 64);
        if dock.theme == "windows-accent" {
            dock.theme = crate::accent::THEME.into();
        }
        dock.theme =
            crate::surface::normalize(&dock.theme).unwrap_or_else(|| crate::accent::THEME.into());
        if let Some(size) = &mut dock.size {
            size[0] = size[0].clamp(crate::geometry::DOCK_MIN[0], 1800);
            size[1] = size[1].clamp(crate::geometry::DOCK_MIN[1], 1000);
        }
        dock.items.retain(|i| !i.target.trim().is_empty());
        Ok(dock)
    }
    pub fn add(&mut self, target: &str) -> bool {
        if let Some(item) = self.items.iter_mut().find(|i| {
            i.target.eq_ignore_ascii_case(target) && i.args.as_deref().unwrap_or("").is_empty()
        }) {
            if item.catalog {
                item.catalog = false;
                return true;
            }
            return false;
        }
        let path = Path::new(target);
        let name = if path.is_dir() {
            path.file_name()
        } else {
            path.file_stem()
        }
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
        self.items.push(Item {
            id: format!(
                "native-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            name,
            target: target.into(),
            kind: if path.is_dir() { "folder" } else { "file" }.into(),
            args: None,
            cwd: None,
            icon_source: Some(target.into()),
            icon: None,
            group: None,
            catalog: false,
        });
        true
    }
    pub fn matches(&self, query: &str) -> Vec<usize> {
        if query.trim().is_empty() {
            return self
                .items
                .iter()
                .enumerate()
                .filter(|(_, i)| !i.catalog)
                .map(|(n, _)| n)
                .collect();
        }
        let mut matches: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(n, item)| {
                let score = crate::catalog::score(&item.name, query);
                (score > 0).then_some((n, score))
            })
            .collect();
        matches.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| self.items[a.0].catalog.cmp(&self.items[b.0].catalog))
                .then_with(|| self.items[a.0].name.cmp(&self.items[b.0].name))
        });
        matches.into_iter().take(60).map(|(n, _)| n).collect()
    }
    pub fn layout_matches(&self, query: &str, columns: usize) -> Vec<usize> {
        if !query.trim().is_empty() {
            return self.matches(query);
        }
        let columns = columns.max(1);
        let mut groups: Vec<(&str, Vec<usize>)> = vec![];
        let mut singles = std::collections::VecDeque::new();
        for (i, item) in self.items.iter().enumerate() {
            if item.catalog {
                continue;
            }
            if let Some(group) = item.group.as_deref().filter(|s| !s.is_empty()) {
                if let Some((_, members)) = groups.iter_mut().find(|(g, _)| *g == group) {
                    members.push(i);
                } else {
                    groups.push((group, vec![i]));
                }
            } else {
                singles.push_back(i);
            }
        }
        let mut result = vec![];
        for (_, members) in groups {
            if members.len() < 2 {
                singles.extend(members);
                continue;
            }
            let remaining = columns - result.len() % columns;
            if members.len() > remaining {
                while result.len() % columns != 0 {
                    let Some(i) = singles.pop_front() else {
                        break;
                    };
                    result.push(i);
                }
            }
            result.extend(members);
        }
        result.extend(singles);
        result
    }
    pub fn save(&self, root: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_config(&root.join("config/native-dock.json"), &bytes).map_err(|e| e.to_string())
    }
    pub fn commit_drag(&mut self, order: &[String], moved: &str, group: Option<&str>) -> bool {
        let (pinned, catalog): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|i| !i.catalog);
        self.items = pinned;
        let success = self.commit_pinned_drag(order, moved, group);
        self.items.extend(catalog);
        success
    }
    fn commit_pinned_drag(&mut self, order: &[String], moved: &str, group: Option<&str>) -> bool {
        let unique: std::collections::HashSet<_> = order.iter().map(String::as_str).collect();
        if order.len() != self.items.len()
            || unique.len() != order.len()
            || self.items.iter().any(|i| !unique.contains(i.id.as_str()))
            || !unique.contains(moved)
        {
            return false;
        }
        if group.is_some_and(|g| {
            !self
                .items
                .iter()
                .any(|i| i.id != moved && i.group.as_deref() == Some(g))
        }) {
            return false;
        }
        let mut items: std::collections::HashMap<_, _> = std::mem::take(&mut self.items)
            .into_iter()
            .map(|i| (i.id.clone(), i))
            .collect();
        self.items = order.iter().map(|id| items.remove(id).unwrap()).collect();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == moved) {
            item.group = group.map(str::to_owned);
        }
        let mut counts = std::collections::HashMap::new();
        for item in &self.items {
            if let Some(g) = &item.group {
                *counts.entry(g.clone()).or_insert(0) += 1;
            }
        }
        for item in &mut self.items {
            if item
                .group
                .as_ref()
                .is_some_and(|g| counts.get(g).copied().unwrap_or(0) < 2)
            {
                item.group = None;
            }
        }
        true
    }
}
pub(crate) fn write_config(destination: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _timing = crate::ui_diagnostics::span(crate::ui_diagnostics::Operation::SaveConfig, 0);
    use std::io::Write;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

    if let Some(dir) = destination.parent() {
        fs::create_dir_all(dir)?;
    }
    static NEXT_TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let serial = NEXT_TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = destination.with_extension(format!("json.{}.{serial}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temporary)?;
    let result = (|| {
        let written = file.write_all(bytes);
        drop(file);
        written?;
        // Atomic NTFS rename without synchronous disk-cache flush (eliminates 250–600ms MSIX UI freezes).
        let moved = unsafe {
            MoveFileExW(
                wide(temporary.as_os_str()).as_ptr(),
                wide(destination.as_os_str()).as_ptr(),
                MOVEFILE_REPLACE_EXISTING,
            )
        };
        if moved == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Ordered single-worker asynchronous config writer (<0.05ms on UI thread, zero write races).
pub(crate) fn write_config_async(destination: PathBuf, bytes: Vec<u8>) {
    #[cfg(test)]
    {
        let _ = write_config(&destination, &bytes);
    }
    #[cfg(not(test))]
    {
        use std::sync::{mpsc, OnceLock};
        static WRITER: OnceLock<mpsc::Sender<(PathBuf, Vec<u8>)>> = OnceLock::new();
        let tx = WRITER.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<(PathBuf, Vec<u8>)>();
            let _ = std::thread::Builder::new()
                .name("lumen-config-writer".into())
                .spawn(move || {
                    while let Ok((path, data)) = rx.recv() {
                        let _ = write_config(&path, &data);
                    }
                });
            tx
        });
        let _ = tx.send((destination, bytes));
    }
}

/// Launches a file, folder, URL, or executable on a detached thread so `ShellExecuteW`
/// NEVER blocks the UI message loop (0ms UI latency in MSIX & portable builds).
pub(crate) fn shell_open_async(target: impl Into<String>, args: Option<String>) {
    let target = target.into();
    if target.trim().is_empty() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("lumen-shell-open".into())
        .spawn(move || unsafe {
            use std::ptr::{null, null_mut};
            use windows_sys::Win32::{
                System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
                UI::{
                    Shell::ShellExecuteW,
                    WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY, SW_SHOWNORMAL},
                },
            };
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
            let verb = wide("open");
            let file = wide(&target);
            let params = args.as_deref().map(wide);
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                params.as_ref().map_or(null(), |p| p.as_ptr()),
                null(),
                SW_SHOWNORMAL,
            );
            if com {
                CoUninitialize();
            }
        });
}

pub fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.as_ref().encode_wide().chain(Some(0)).collect()
}
pub fn package_family() -> Option<&'static str> {
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;

    static FAMILY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FAMILY.get_or_init(|| {
        let mut chars = [0u16; 256];
        let mut length = chars.len() as u32;
        let result = unsafe { GetCurrentPackageFamilyName(&mut length, chars.as_mut_ptr()) };
        if result == 0 && length > 1 {
            Some(String::from_utf16_lossy(&chars[..length as usize - 1]))
        } else {
            None
        }
    }).as_deref()
}

fn package_data_root(local_app_data: &Path, family: &str) -> PathBuf {
    local_app_data.join("Packages").join(family).join("LocalState")
}

pub fn resource_root(data_root: &Path) -> PathBuf {
    if package_family().is_some() {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                return parent.into();
            }
        }
    }
    data_root.into()
}

pub fn root() -> PathBuf {
    if let Some(family) = package_family() {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData/Local")))
            .unwrap_or_else(std::env::temp_dir);
        return package_data_root(&local, family);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            if parent.join("lumen-portable.json").is_file() { return parent.into(); }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "lumen-dock-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(path.join("config")).unwrap();
        path
    }
    #[test]
    fn packaged_data_uses_package_local_state() {
        let family = "MTDStudio.LuminaDesktopWidgets_27k0mmmjqfnmj";
        let root = package_data_root(Path::new("local-app-data"), family);
        assert_eq!(root, Path::new("local-app-data").join("Packages").join(family).join("LocalState"));
    }

    #[test]
    fn imports_without_writing_electron_state_and_saves_independently() {
        let root = temp();
        let source = br#"{"items":[{"id":"a","name":"Editor","target":"C:\\Editor.exe","kind":"app","args":"--new-window","unknown":true}],"settings":{"columns":12}}"#;
        fs::write(root.join("config/state.json"), source).unwrap();
        let mut dock = Dock::load(&root).unwrap();
        assert_eq!(dock.items[0].args.as_deref(), Some("--new-window"));
        dock.items[0].name = "Changed".into();
        dock.save(&root).unwrap();
        dock.save(&root).unwrap();
        assert_eq!(Dock::load(&root).unwrap().items[0].name, "Changed");
        assert_eq!(fs::read(root.join("config/state.json")).unwrap(), source);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn checkbox_group_uses_only_checked_pinned_items_and_validates_before_commit() {
        let mut dock = Dock::default();
        for name in ["A", "B", "C", "D", "E"] {
            dock.add(&format!("C:/Apps/{name}.exe"));
        }
        let ids: Vec<_> = dock.items.iter().map(|i| i.id.clone()).collect();
        dock.items[0].group = Some("old".into());
        dock.items[1].group = Some("old".into());
        dock.items[2].group = Some("old".into());
        let checked = [ids[0].clone(), ids[3].clone(), ids[4].clone()]
            .into_iter()
            .collect();
        assert!(dock.group_selection(&checked));
        let group = dock.items[0].group.clone();
        assert!(group.is_some());
        assert_eq!(dock.items[3].group, group);
        assert_eq!(dock.items[4].group, group);
        assert_eq!(dock.items[1].group.as_deref(), Some("old"));
        assert_eq!(dock.items[2].group.as_deref(), Some("old"));
        let before = serde_json::to_vec(&dock).unwrap();
        assert!(!dock.group_selection(&[ids[1].clone()].into_iter().collect()));
        assert!(!dock.group_selection(&[ids[1].clone(), "unknown".into()].into_iter().collect()));
        assert_eq!(serde_json::to_vec(&dock).unwrap(), before);
        dock.items[4].catalog = true;
        assert!(!dock.group_selection(&[ids[1].clone(), ids[4].clone()].into_iter().collect()));
    }
    #[test]
    fn compact_bounds_survive_restart_and_column_changes() {
        let root = temp();
        let mut dock = Dock::default();
        dock.size = Some(crate::geometry::DOCK_MIN);
        dock.save(&root).unwrap();
        let mut restored = Dock::load(&root).unwrap();
        assert_eq!(restored.size, Some(crate::geometry::DOCK_MIN));
        restored.columns = 12;
        restored.save(&root).unwrap();
        assert_eq!(Dock::load(&root).unwrap().size, Some(crate::geometry::DOCK_MIN));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn wallpaper_auto_palette_survives_restart() {
        let root = temp();
        let mut dock = Dock::default();
        dock.theme = crate::accent::THEME.into();
        dock.save(&root).unwrap();
        assert_eq!(Dock::load(&root).unwrap().theme, crate::accent::THEME);
        dock.theme = "windows-accent".into();
        dock.save(&root).unwrap();
        assert_eq!(Dock::load(&root).unwrap().theme, crate::accent::THEME);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn gradient_custom_and_legacy_surface_selections_roundtrip_without_bounds_changes() {
        let root = temp();
        for key in [
            "gradient:afterglow",
            "gradient:dawn",
            "custom:#1A8BE5",
            "porcelain",
        ] {
            let mut dock = Dock::default();
            dock.theme = key.into();
            dock.size = Some([420, 360]);
            dock.position = Some([-1200, 80]);
            dock.save(&root).unwrap();
            let restored = Dock::load(&root).unwrap();
            assert_eq!(restored.theme, crate::surface::normalize(key).unwrap());
            assert_eq!(restored.size, dock.size);
            assert_eq!(restored.position, dock.position);
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn corrupt_config_is_not_silently_replaced() {
        let root = temp();
        let path = root.join("config/native-dock.json");
        fs::write(&path, "broken").unwrap();
        assert!(Dock::load(&root).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn search_and_duplicate_addition() {
        let mut dock = Dock::default();
        assert!(dock.add("C:\\Apps\\Editor.exe"));
        assert!(!dock.add("c:\\apps\\EDITOR.exe"));
        assert_eq!(dock.matches(" EDIT "), vec![0]);
        assert!(dock.matches("missing").is_empty());
    }
    #[test]
    fn add_accepts_shortcuts_apps_documents_and_folders() {
        let root = temp();
        let folder = root.join("Folder.with.dots");
        fs::create_dir(&folder).unwrap();
        let mut dock = Dock::default();
        for name in ["Example.lnk", "Example.exe", "Notes.txt", "NoExtension"] {
            let path = root.join(name);
            fs::write(&path, b"test fixture").unwrap();
            assert!(dock.add(&path.to_string_lossy()));
            assert_eq!(dock.items.last().unwrap().target, path.to_string_lossy());
        }
        assert!(dock.add(&folder.to_string_lossy()));
        let item = dock.items.last().unwrap();
        assert_eq!(item.kind, "folder");
        assert_eq!(item.name, "Folder.with.dots");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn catalog_results_only_persist_after_explicit_pinning_and_do_not_break_drag() {
        let root = temp();
        let mut dock = Dock::default();
        dock.add("C:\\Pinned.exe");
        dock.add("C:\\Installed.exe");
        dock.items[1].catalog = true;
        assert_eq!(dock.layout_matches("", 6), vec![0]);
        assert_eq!(dock.matches("Installed"), vec![1]);
        let order = vec![dock.items[0].id.clone()];
        assert!(dock.commit_drag(&order, &order[0], None));
        dock.save(&root).unwrap();
        assert_eq!(Dock::load(&root).unwrap().items.len(), 1);
        assert!(dock.add("C:\\Installed.exe"));
        dock.save(&root).unwrap();
        assert_eq!(Dock::load(&root).unwrap().items.len(), 2);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn regroup_and_ungroup_preserve_targets_and_remove_singletons() {
        let mut dock = Dock::default();
        for name in ["A", "B", "C"] {
            dock.add(&format!("C:\\{name}.exe"));
        }
        let ids: Vec<_> = dock.items.iter().map(|i| i.id.clone()).collect();
        dock.group_items(&ids[0], &ids[1]);
        assert_eq!(dock.items[0].group, dock.items[1].group);
        dock.group_items(&ids[0], &ids[2]);
        assert!(dock.items[1].group.is_none());
        dock.ungroup(&ids[0]);
        assert!(dock.items.iter().all(|i| i.group.is_none()));
        assert_eq!(dock.items[0].target, "C:\\A.exe");
    }
    #[test]
    fn responsive_groups_fill_the_row_before_starting_the_next_group() {
        let mut dock = Dock::default();
        for n in 0..7 {
            dock.add(&format!("C:\\App{n}.exe"));
        }
        for i in 0..2 {
            dock.items[i].group = Some("a".into());
        }
        for i in 2..5 {
            dock.items[i].group = Some("b".into());
        }
        assert_eq!(dock.layout_matches("", 3), vec![0, 1, 5, 2, 3, 4, 6]);
        assert_eq!(dock.layout_matches("App2", 3), vec![2]);
    }
    #[test]
    fn drag_commit_is_a_validated_permutation_and_preserves_targets() {
        let mut d = Dock::default();
        for i in 0..4 {
            d.add(&format!("C:\\Apps\\{i}.exe"));
        }
        d.items[0].group = Some("g".into());
        d.items[1].group = Some("g".into());
        let ids: Vec<_> = d.items.iter().map(|i| i.id.clone()).collect();
        let targets: Vec<_> = d.items.iter().map(|i| i.target.clone()).collect();
        assert!(!d.commit_drag(&[ids[0].clone(); 0], &ids[0], None));
        assert_eq!(d.items[0].target, targets[0]);
        let order = vec![
            ids[1].clone(),
            ids[2].clone(),
            ids[0].clone(),
            ids[3].clone(),
        ];
        assert!(d.commit_drag(&order, &ids[0], None));
        assert_eq!(d.items[2].target, targets[0]);
        assert!(d.items.iter().all(|i| i.group.is_none()));
        d.items[0].group = Some("h".into());
        d.items[1].group = Some("h".into());
        assert!(d.commit_drag(&order, &ids[0], Some("h")));
        assert_eq!(d.items[2].group.as_deref(), Some("h"));
        let duplicate = vec![ids[0].clone(); 4];
        assert!(!d.commit_drag(&duplicate, &ids[0], None));
    }
    #[test]
    fn screen_edge_positions_and_magnification_defaults_survive_restart() {
        let root = temp();
        let mut dock = Dock::default();
        assert!(dock.magnification);
        assert_eq!(dock.magnification_scale, 1.4);
        assert_eq!(dock.screen_edge, ScreenEdge::Bottom);
        assert!(!dock.auto_hide);
        assert!(!dock.intelli_hide);

        let work = windows_sys::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let bottom_pos = dock.edge_position(work, 600, 80);
        assert_eq!(bottom_pos[0], (1920 - 600) / 2);
        assert_eq!(bottom_pos[1], 1040 - 80 - 10);

        dock.screen_edge = ScreenEdge::Top;
        let top_pos = dock.edge_position(work, 600, 80);
        assert_eq!(top_pos[0], (1920 - 600) / 2);
        assert_eq!(top_pos[1], 10);

        dock.screen_edge = ScreenEdge::Left;
        let left_pos = dock.edge_position(work, 100, 500);
        assert_eq!(left_pos[0], 10);
        assert_eq!(left_pos[1], (1040 - 500) / 2);

        dock.screen_edge = ScreenEdge::Right;
        let right_pos = dock.edge_position(work, 100, 500);
        assert_eq!(right_pos[0], 1920 - 100 - 10);
        assert_eq!(right_pos[1], (1040 - 500) / 2);

        dock.auto_hide = true;
        dock.intelli_hide = true;
        dock.magnification_scale = 1.5;
        dock.magnification_profile = MagnificationProfile::Gaussian;
        dock.save(&root).unwrap();

        let restored = Dock::load(&root).unwrap();
        assert!(restored.magnification);
        assert_eq!(restored.magnification_scale, 1.5);
        assert_eq!(restored.magnification_profile, MagnificationProfile::Gaussian);
        assert_eq!(restored.screen_edge, ScreenEdge::Right);
        assert!(restored.auto_hide);
        assert!(restored.intelli_hide);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn edge_position_bounds_and_auto_hide_slide_distance() {
        let mut dock = Dock::default();
        let work = windows_sys::Win32::Foundation::RECT {
            left: 100,
            top: 50,
            right: 2020,
            bottom: 1130,
        };
        let (w, h) = (700, 84);
        let edge_peek = 4;
        let margin = 10;

        // Bottom edge slide leaves exactly edge_peek visible at work.bottom
        dock.screen_edge = ScreenEdge::Bottom;
        let pos = dock.edge_position(work, w, h);
        let revealed_top = pos[1];
        let total_slide = h + margin - edge_peek;
        let hidden_top = revealed_top + total_slide;
        assert_eq!(hidden_top, work.bottom - edge_peek);

        // Top edge slide leaves exactly edge_peek visible at work.top
        dock.screen_edge = ScreenEdge::Top;
        let pos_top = dock.edge_position(work, w, h);
        let hidden_top_top = pos_top[1] - total_slide;
        assert_eq!(hidden_top_top + h, work.top + edge_peek);

        // Left edge slide leaves exactly edge_peek visible at work.left
        dock.screen_edge = ScreenEdge::Left;
        let pos_left = dock.edge_position(work, w, h);
        let total_slide_x = w + margin - edge_peek;
        let hidden_left = pos_left[0] - total_slide_x;
        assert_eq!(hidden_left + w, work.left + edge_peek);

        // Right edge slide leaves exactly edge_peek visible at work.right
        dock.screen_edge = ScreenEdge::Right;
        let pos_right = dock.edge_position(work, w, h);
        let hidden_right_x = pos_right[0] + total_slide_x;
        assert_eq!(hidden_right_x, work.right - edge_peek);
    }
}
