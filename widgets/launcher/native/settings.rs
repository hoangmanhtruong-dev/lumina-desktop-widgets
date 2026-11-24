//! App Dock settings, built on the shared settings shell (`settings_ui`).
//! The window posts [`NOTIFY`]; `settings_notified` applies the queued changes
//! (with Lumina Pro checks) and writes the config shortly after, coalescing
//! slider drags.
use super::*;
use crate::locale::tr;
use crate::model::{MagnificationProfile, ScreenEdge};
use crate::settings_ui::{Change, Choice, Host as SettingsHost, Row, Value};

const DOCK_TEMPLATES: [(&str, &str, usize, i32, bool); 3] = [
    ("standard", "App grid", 6, 46, true),
    ("compact", "Compact", 9, 34, false),
    ("large", "Large icons", 4, 62, true),
];
pub(super) const THEMES: [(&str, &str, u32); 12] = crate::surface::PRESETS;
/// Posted by the settings window when changes are queued.
pub(super) const NOTIFY: u32 = WM_APP + 223;
/// Coalesces config writes while sliders are dragged.
pub(super) const SAVE_TIMER: usize = 9;
const SAVE_DELAY_MS: u32 = 180;

/// Row ids of the App Dock settings window.
mod id {
    pub const UPGRADE: u32 = 1;
    pub const TINT: u32 = 10;
    pub const BLUR: u32 = 11;
    pub const STRENGTH: u32 = 12;
    pub const OPACITY: u32 = 13;
    pub const PALETTE: u32 = 14;
    pub const TEMPLATE: u32 = 15;
    pub const COLUMNS: u32 = 16;
    pub const ICON: u32 = 17;
    pub const MAGNIFICATION: u32 = 18;
    pub const PROFILE: u32 = 19;
    pub const AUTO_HIDE: u32 = 20;
    pub const INTELLI_HIDE: u32 = 21;
    pub const LABELS: u32 = 22;
    pub const SEARCH: u32 = 23;
    pub const DESKTOP: u32 = 24;
    pub const EDGE: u32 = 25;
    pub const QUIT: u32 = 26;
}

const PROFILES: [(&str, MagnificationProfile); 2] = [
    ("parabolic", MagnificationProfile::Parabolic),
    ("gaussian", MagnificationProfile::Gaussian),
];
const EDGES: [(&str, ScreenEdge); 4] = [
    ("bottom", ScreenEdge::Bottom),
    ("top", ScreenEdge::Top),
    ("left", ScreenEdge::Left),
    ("right", ScreenEdge::Right),
];

/// What applying one change did.
enum Outcome {
    Changed { layout: bool, blur: bool },
    /// Refused (Lumina Pro); the window must show the old value again.
    Refused,
    Ignored,
}

impl App {
    pub(super) fn selection_color(&self) -> u32 {
        if self.dock.theme == crate::accent::THEME {
            self.accent_color
        } else {
            crate::accent::vivid(self.theme_color())
        }
    }
    pub(super) fn theme_color(&self) -> u32 {
        crate::surface::color(&self.dock.theme, self.accent_color)
    }
    pub(super) unsafe fn set_accent(&mut self, color: u32) {
        if self.accent_color == color {
            return;
        }
        self.accent_color = color;
        if self.dock.theme == crate::accent::THEME {
            self.dock.light = crate::accent::light(color);
            self.background_key.clear();
            self.overlay = None;
            self.rebuild_style(self.hwnd);
        }
        self.sync_settings();
    }

    /// Settings window handle, or null when it was never opened.
    pub(super) fn settings_hwnd(&self) -> HWND {
        self.settings.as_ref().map_or(null_mut(), |host| host.hwnd())
    }
    pub(super) fn settings_visible(&self) -> bool {
        self.settings.as_ref().is_some_and(|host| host.is_visible())
    }
    pub(super) unsafe fn hide_settings(&mut self) {
        if let Some(host) = &mut self.settings {
            host.hide();
        }
    }
    /// Re-sends the rows so the window reflects the dock's current state.
    pub(super) fn sync_settings(&mut self) {
        if self.settings.is_some() {
            let rows = self.settings_rows();
            if let Some(host) = &mut self.settings {
                host.set_rows(rows);
            }
        }
    }

    pub(super) unsafe fn open_settings(&mut self, owner: HWND) {
        let accent = self.effective_accent_color();
        self.set_accent(accent);
        let rows = self.settings_rows();
        if self.settings.is_none() {
            match SettingsHost::create(
                owner,
                tr("App Dock settings", "Cài đặt Dock ứng dụng"),
                tr(
                    "Changes here apply only to App Dock.",
                    "Thay đổi ở đây chỉ áp dụng cho Dock ứng dụng.",
                ),
                self.glass.clone(),
                rows,
                NOTIFY,
            ) {
                Ok(host) => self.settings = Some(host),
                Err(error) => {
                    self.status = format!("Could not open App Dock settings: {error}");
                    return;
                }
            }
        } else if let Some(host) = &mut self.settings {
            host.set_rows(rows);
        }
        if let Some(host) = &mut self.settings {
            host.show();
        }
    }

    fn settings_rows(&self) -> Vec<Row> {
        dock_settings_rows(&self.dock, self.accent_color)
    }

    /// Applies the window's queued changes.
    pub(super) unsafe fn settings_notified(&mut self) {
        let changes = self
            .settings
            .as_mut()
            .map(|host| host.take_changes())
            .unwrap_or_default();
        let (mut layout, mut blur, mut changed, mut refused) = (false, false, false, false);
        for change in changes {
            match self.apply_setting(change) {
                Outcome::Changed { layout: l, blur: b } => {
                    layout |= l;
                    blur |= b;
                    changed = true;
                }
                Outcome::Refused => refused = true,
                Outcome::Ignored => {}
            }
        }
        if changed {
            self.settings_changed(layout, blur);
            SetTimer(self.hwnd, SAVE_TIMER, SAVE_DELAY_MS, None);
        } else if refused {
            self.sync_settings();
        }
    }
    /// Writes the config once a burst of changes has settled.
    pub(super) unsafe fn flush_settings(&mut self) {
        KillTimer(self.hwnd, SAVE_TIMER);
        self.save();
    }

    unsafe fn apply_setting(&mut self, change: Change) -> Outcome {
        use crate::license;
        let changed = |layout| Outcome::Changed { layout, blur: false };
        let refuse = || {
            license::open_store_purchase();
            Outcome::Refused
        };
        match (change.id, change.value) {
            (id::UPGRADE, Value::Action) => {
                license::open_store_purchase();
                Outcome::Ignored
            }
            (id::QUIT, Value::Action) => {
                PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
                Outcome::Ignored
            }
            (id::TINT, Value::Number(v)) => {
                let tint = v.round().clamp(0., 100.);
                if tint > 0. && !license::is_tint_allowed(tint) {
                    return refuse();
                }
                self.dock.tint = tint;
                changed(false)
            }
            (id::BLUR, Value::Number(v)) => {
                self.dock.blur = v.round().clamp(0., 80.);
                Outcome::Changed { layout: false, blur: true }
            }
            (id::STRENGTH, Value::Number(v)) => {
                self.dock.frost_strength = v.round().clamp(0., 100.);
                changed(false)
            }
            (id::OPACITY, Value::Number(v)) => {
                self.dock.opacity = v.round().clamp(0., 100.);
                changed(false)
            }
            (id::PALETTE, Value::Choice(key)) => {
                if let Some(color) = crate::surface::custom_color(&key) {
                    if !license::is_theme_allowed("custom") {
                        return refuse();
                    }
                    self.dock.theme = key;
                    self.dock.light = crate::accent::light(color);
                    return changed(false);
                }
                let Some(index) = THEMES.iter().position(|t| t.0 == key) else {
                    return Outcome::Ignored;
                };
                if index > 0 && !license::is_theme_allowed(THEMES[index].0) {
                    return refuse();
                }
                self.dock.theme = key;
                self.dock.light = crate::accent::light(self.theme_color());
                changed(false)
            }
            (id::TEMPLATE, Value::Choice(key)) => {
                let Some(&(_, _, columns, size, labels)) = DOCK_TEMPLATES.iter().find(|t| t.0 == key)
                else {
                    return Outcome::Ignored;
                };
                self.dock.columns = columns;
                self.dock.icon_size = size;
                self.dock.show_labels = labels;
                changed(true)
            }
            (id::COLUMNS, Value::Number(v)) => {
                self.dock.columns = (v.round() as usize).clamp(3, 12);
                changed(true)
            }
            (id::ICON, Value::Number(v)) => {
                self.dock.icon_size = (v.round() as i32).clamp(32, 64);
                changed(true)
            }
            (id::MAGNIFICATION, Value::Bool(on)) => {
                if !license::is_magnification_allowed() {
                    return refuse();
                }
                self.dock.magnification = on;
                if !on {
                    self.motion.magnification_cursor = None;
                    self.motion.retarget(self.now());
                }
                changed(true)
            }
            (id::PROFILE, Value::Choice(key)) => {
                if !license::is_magnification_allowed() {
                    return refuse();
                }
                let Some(&(_, profile)) = PROFILES.iter().find(|p| p.0 == key) else {
                    return Outcome::Ignored;
                };
                self.dock.magnification_profile = profile;
                self.motion.magnification_profile = profile;
                changed(true)
            }
            (target @ (id::AUTO_HIDE | id::INTELLI_HIDE), Value::Bool(on)) => {
                if !license::is_auto_hide_allowed() {
                    return refuse();
                }
                if target == id::AUTO_HIDE {
                    self.dock.auto_hide = on;
                } else {
                    self.dock.intelli_hide = on;
                }
                if self.dock.auto_hide || self.dock.intelli_hide {
                    self.align_to_edge(self.hwnd);
                    SetTimer(self.hwnd, AUTO_HIDE_TIMER, 100, None);
                } else {
                    KillTimer(self.hwnd, AUTO_HIDE_TIMER);
                    self.motion.hide_offset.snap(0.);
                    self.align_to_edge(self.hwnd);
                }
                changed(false)
            }
            (id::EDGE, Value::Choice(key)) => {
                let Some(&(_, edge)) = EDGES.iter().find(|e| e.0 == key) else {
                    return Outcome::Ignored;
                };
                if !license::is_edge_allowed(edge) {
                    return refuse();
                }
                self.dock.screen_edge = edge;
                self.align_to_edge(self.hwnd);
                changed(true)
            }
            (id::LABELS, Value::Bool(on)) => {
                self.dock.show_labels = on;
                changed(false)
            }
            (id::SEARCH, Value::Bool(on)) => {
                self.dock.show_search = on;
                changed(false)
            }
            (id::DESKTOP, Value::Bool(on)) => {
                self.dock.sync_desktop = on;
                self.sync_desktop_items(self.hwnd);
                changed(false)
            }
            _ => Outcome::Ignored,
        }
    }

    pub(super) unsafe fn settings_changed(&mut self, layout: bool, blur: bool) {
        if blur {
            let b = self.dock.blur;
            self.glass.borrow_mut().set_blur(b, self.dpi);
        }
        if layout {
            // Columns/icon size reflow content inside the user's existing
            // bounds. Only an explicit edge drag changes the window size.
            self.layout_edit(self.hwnd);
            let (w, h) = self.dimensions(self.hwnd);
            self.dock.size = Some([w, h]);
        }
        ShowWindow(
            self.edit,
            if self.search_visible() && self.group_selection.is_none() {
                SW_SHOW
            } else {
                SW_HIDE
            },
        );
        self.background_key.clear();
        self.overlay = None;
        self.rebuild_style(self.hwnd);
        InvalidateRect(self.hwnd, null(), 0);
        self.sync_settings();
    }
}


/// Rows of the App Dock settings window for `dock` (`accent` is the dock's
/// current accent, shown on the wallpaper-accent swatch).
fn dock_settings_rows(dock: &Dock, accent: u32) -> Vec<Row> {
    let pro_hint = |allowed: bool| {
        if allowed {
            ""
        } else {
            tr("Requires Lumina Pro", "Cần Lumina Pro")
        }
    };
    let mut rows = vec![];
    if crate::license::is_pro() {
        rows.push(Row::highlight_note(
            if crate::license::is_msix_package() {
                tr("Microsoft Store edition · Free", "Bản Microsoft Store · Miễn phí")
            } else {
                tr(
                    "★ Lumina Pro · Active — all features unlocked",
                    "★ Lumina Pro đã kích hoạt — đã mở khoá mọi tính năng",
                )
            },
            0x22c55e,
        ));
    } else {
        rows.push(Row::highlight_note(
            tr(
                "Lumina Free Edition — unlock Magnification, Auto-Hide, Music Coverflow & Widgets",
                "Lumina bản miễn phí — mở khoá Phóng to, Tự ẩn, Nhạc Coverflow và các widget",
            ),
            0xe5881e,
        ));
        rows.push(Row::accent_button(id::UPGRADE, format!("{} · {}", tr("Upgrade", "Nâng cấp"), crate::license::PRO_PRICE), 0x7c9cff));
    }

    let palette = THEMES
        .iter()
        .map(|(key, label, color)| {
            let color = if *key == crate::accent::THEME {
                accent
            } else if *key == "custom" {
                crate::surface::color(&dock.theme, accent)
            } else {
                *color
            };
            Choice::new(*key, crate::settings_ui::palette_label(key, label), Some(color))
        })
        .collect();
    rows.extend([
        Row::section(tr("Background", "Nền")),
        Row::slider(id::TINT, tr("Glass tint", "Sắc kính"), dock.tint, 0., 100., "%"),
        Row::slider(id::BLUR, tr("Blur radius", "Bán kính làm mờ"), dock.blur, 0., 80., "px"),
        Row::slider(id::STRENGTH, tr("Frost strength", "Độ mờ kính"), dock.frost_strength, 0., 100., "%"),
        Row::slider(id::OPACITY, tr("Dock opacity", "Độ đậm Dock"), dock.opacity, 0., 100., "%"),
        Row::note(tr(
            "Dock opacity lets desktop windows show through. Search, groups, icons and labels keep their own opacity.",
            "Độ đậm Dock cho phép thấy cửa sổ phía sau. Ô tìm kiếm, nhóm, icon và nhãn giữ độ đậm riêng.",
        )),
        Row::choices(id::PALETTE, tr("Surface palette", "Bảng màu bề mặt"), &dock.theme, palette),
    ]);

    let template = DOCK_TEMPLATES
        .iter()
        .find(|t| dock.columns == t.2 && dock.icon_size == t.3 && dock.show_labels == t.4)
        .map_or("", |t| t.0);
    rows.push(Row::templates(
        id::TEMPLATE,
        tr("Widget template", "Mẫu widget"),
        template,
        DOCK_TEMPLATES
            .iter()
            .map(|(key, label, ..)| Choice::new(*key, *label, None))
            .collect(),
        crate::widget_templates::Preview::Dock,
    ));

    let profile = PROFILES
        .iter()
        .find(|p| p.1 == dock.magnification_profile)
        .map_or("parabolic", |p| p.0);
    let edge = EDGES
        .iter()
        .find(|e| e.1 == dock.effective_screen_edge())
        .map_or("bottom", |e| e.0);
    rows.extend([
        Row::section(tr("App layout", "Bố cục ứng dụng")),
        Row::slider(id::COLUMNS, tr("Columns", "Số cột"), dock.columns as f32, 3., 12., ""),
        Row::slider(id::ICON, tr("Icon size", "Cỡ icon"), dock.icon_size as f32, 32., 64., "px"),
        Row::section(tr("Dock behaviour", "Hành vi Dock")),
        Row::toggle(
            id::MAGNIFICATION,
            tr("Dock magnification", "Phóng to khi rê chuột"),
            pro_hint(crate::license::is_magnification_allowed()),
            dock.effective_magnification(),
        ),
        Row::choices(
            id::PROFILE,
            tr("Magnification curve", "Đường cong phóng to"),
            profile,
            vec![
                Choice::new("parabolic", tr("Parabolic", "Parabol"), None),
                Choice::new("gaussian", "Gaussian", None),
            ],
        ),
        Row::toggle(
            id::AUTO_HIDE,
            tr("Auto-hide dock", "Tự ẩn Dock"),
            pro_hint(crate::license::is_auto_hide_allowed()),
            dock.effective_auto_hide(),
        ),
        Row::toggle(
            id::INTELLI_HIDE,
            tr("Intelli-hide dock", "Tự ẩn thông minh"),
            pro_hint(crate::license::is_auto_hide_allowed()),
            dock.effective_intelli_hide(),
        ),
        Row::choices(
            id::EDGE,
            tr("Screen edge", "Cạnh màn hình"),
            edge,
            vec![
                Choice::new("bottom", tr("Bottom", "Dưới"), None),
                Choice::new("top", tr("Top", "Trên"), None),
                Choice::new("left", tr("Left", "Trái"), None),
                Choice::new("right", tr("Right", "Phải"), None),
            ],
        ),
        Row::section(tr("Content", "Nội dung")),
        Row::toggle(id::LABELS, tr("Show labels", "Hiện tên ứng dụng"), "", dock.show_labels),
        Row::toggle(id::SEARCH, tr("Show search", "Hiện ô tìm kiếm"), "", dock.show_search),
        Row::toggle(
            id::DESKTOP,
            tr("Sync Desktop items", "Đồng bộ mục trên Desktop"),
            tr("Show files and shortcuts from your Desktop", "Hiện tệp và lối tắt trên Desktop"),
            dock.sync_desktop,
        ),
        Row::section(tr("App", "Ứng dụng")),
        Row::note("Lumina Desktop Widgets · Native dock"),
        Row::button(id::QUIT, tr("Quit Lumina Desktop Widgets", "Thoát Lumina Desktop Widgets")),
    ]);
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dock_setting_ids_and_keys_are_unique() {
        let ids = [
            id::UPGRADE,
            id::TINT,
            id::BLUR,
            id::STRENGTH,
            id::OPACITY,
            id::PALETTE,
            id::TEMPLATE,
            id::COLUMNS,
            id::ICON,
            id::MAGNIFICATION,
            id::PROFILE,
            id::AUTO_HIDE,
            id::INTELLI_HIDE,
            id::LABELS,
            id::SEARCH,
            id::DESKTOP,
            id::EDGE,
            id::QUIT,
        ];
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
        assert_eq!(PROFILES.len(), 2);
        assert!(EDGES.iter().all(|e| EDGES.iter().filter(|o| o.0 == e.0).count() == 1));
        assert!(DOCK_TEMPLATES.iter().all(|t| (3..=12).contains(&t.2) && (32..=64).contains(&t.3)));
    }
    #[test]
    fn dock_settings_render_on_the_shared_shell() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        let dock = Dock::default();
        let rows = dock_settings_rows(&dock, crate::accent::FALLBACK);
        let has = |wanted: u32| {
            rows.iter().any(|row| match row {
                Row::Slider { id, .. } | Row::Toggle { id, .. } | Row::Choices { id, .. } => *id == wanted,
                Row::Button { id, .. } => *id == wanted,
                _ => false,
            })
        };
        for wanted in [
            id::TINT,
            id::BLUR,
            id::STRENGTH,
            id::OPACITY,
            id::PALETTE,
            id::TEMPLATE,
            id::COLUMNS,
            id::ICON,
            id::MAGNIFICATION,
            id::PROFILE,
            id::AUTO_HIDE,
            id::INTELLI_HIDE,
            id::LABELS,
            id::SEARCH,
            id::DESKTOP,
            id::EDGE,
            id::QUIT,
        ] {
            assert!(has(wanted), "App Dock settings lost row {wanted}");
        }
        unsafe {
            let glass = std::rc::Rc::new(RefCell::new(Glass::new(13., 1.)));
            let mut host = SettingsHost::create(
                null_mut(),
                "App Dock settings",
                "Changes here apply only to App Dock.",
                glass,
                rows,
                NOTIFY,
            )
            .unwrap();
            let (w, h, pixels) = host.render_for_test();
            crate::settings_ui::snapshot_check("dock", w, h, &pixels);
            // Every row at once, to review the lower sections.
            SetWindowPos(host.hwnd(), null_mut(), 0, 0, 568, 1760, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            let (w, h, pixels) = host.render_for_test();
            crate::settings_ui::snapshot_check("dock-full", w, h, &pixels);
        }
    }
}
