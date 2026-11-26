//! General Settings UI. The dock owns widget lifecycles and consumes actions.
//! Wire ACTION_MESSAGE to Host::take_actions; this module never mutates a widget's
//! private config or launches another process.
use crate::{
    glass::Glass,
    model::wide,
    settings_ui::{self, Change, Page, PageIcon, Row, Value},
};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::WM_APP};

pub const ACTION_MESSAGE: u32 = WM_APP + 81;

/// Stable row ids of the General Settings window. Values are part of the
/// row/Change protocol with `settings_ui`, so never renumber an existing id.
mod id {
    pub const SNAP_FUSE: u32 = 3;
    pub const START_WITH_WINDOWS: u32 = 6;
    pub const CHECK_UPDATES: u32 = 7;
    pub const UPDATE_NOW: u32 = 8;
    pub const RESTART_UPDATE: u32 = 9;
    pub const OPEN_RELEASES: u32 = 10;
    pub const CREDITS: u32 = 11;
    pub const LOW_POWER: u32 = 12;
    pub const LIQUID_GLASS: u32 = 13;
    pub const DOWNLOAD_PACKAGE: u32 = 14;
    pub const FAST_STARTUP: u32 = 15;
    pub const FROSTED_GLASS: u32 = 16;
    pub const BLUR: u32 = 17;
    pub const PRIVACY: u32 = 18;
    pub const LANGUAGE: u32 = 19;
    pub const BUY_PRO: u32 = 20;
    pub const RESTORE_PURCHASE: u32 = 21;
    pub const LAYOUT_PREVIEW: u32 = 22;
    pub const APPLY_LAYOUT: u32 = 23;
    pub const UNDO_LAYOUT: u32 = 24;
    pub const SAVE_PERSONAL_LAYOUT: u32 = 25;
    pub const MONITOR_CONNECTED: u32 = 26;
    pub const MONITOR_DISCONNECTED: u32 = 27;
    pub const DM_ENABLED: u32 = 28;
    pub const DM_MENUBAR: u32 = 29;
    pub const DM_ISLAND: u32 = 30;
    pub const DM_DOCK: u32 = 31;
    pub const DM_HIDE_TASKBAR: u32 = 32;
    pub const DM_WIDGETS: u32 = 33;
    pub const DM_WIDGET_CAL: u32 = 34;
    pub const DM_WIDGET_CLOCK: u32 = 35;
    pub const DM_WIDGET_BATTERY: u32 = 36;
    pub const DM_WIDGET_SYSTEM: u32 = 37;
    pub const DM_THEME: u32 = 38;
    pub const DM_DOCK_MAG: u32 = 39;
    pub const DM_DOCK_AUTOHIDE: u32 = 40;
    pub const DM_DOCK_INTELLIHIDE: u32 = 41;
    pub const DM_PICK_LOGO: u32 = 42;
    pub const DM_RESET_LOGO: u32 = 43;
    pub const DM_RESTORE_TASKBAR: u32 = 44;
    pub const DM_HIDE_DESKTOP_ICONS: u32 = 45;
    pub const DM_DOCK_RESERVE_SPACE: u32 = 46;
    pub const DM_NOTIF_STYLE: u32 = 47;
    pub const DM_SUPPRESS_WIN_TOAST: u32 = 48;
    pub const DM_GRANT_NOTIF_ACCESS: u32 = 49;
    pub const DM_DOCK_SIZE: u32 = 50;
    pub const DM_DOCK_MAG_STRENGTH: u32 = 51;
    pub const DM_TEST_NOTIF: u32 = 52;
    pub const DM_RESET_LAYOUT: u32 = 53;
    pub const BUY_PRO_MONTHLY: u32 = 54;
    pub const BUY_PRO_YEARLY: u32 = 55;
    /// `PERSONAL_LAYOUT_BASE + n` switches to the n-th saved personal layout.
    pub const PERSONAL_LAYOUT_BASE: u32 = 100;
    pub const UPGRADE_PRO: u32 = 999;
    /// Each widget package owns three consecutive ids from here, see [`WidgetControl`].
    pub const WIDGET_BASE: u32 = 1000;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum WidgetControl {
        Visible = 0,
        Settings = 1,
        Pin = 2,
    }
    pub fn widget(index: usize, control: WidgetControl) -> u32 {
        WIDGET_BASE + index as u32 * 3 + control as u32
    }
    pub fn widget_target(id: u32) -> Option<(usize, WidgetControl)> {
        let n = id.checked_sub(WIDGET_BASE)?;
        let control = match n % 3 {
            0 => WidgetControl::Visible,
            1 => WidgetControl::Settings,
            _ => WidgetControl::Pin,
        };
        Some(((n / 3) as usize, control))
    }
}
use id::WidgetControl;
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Show(String),
    Hide(String),
    Settings(String),
    Pin(String, bool),
    RefreshGlass,
    RestartUpdate,
    ApplyLayout(crate::layouts::Layout),
    UndoLayout,
    SavePersonalLayout,
    ApplyPersonalLayout(String),
    UpdateDesktopMode(crate::desktop_mode::config::Config),
    RestoreTaskbar,
    RequestNotificationAccess,
    TestDesktopNotification,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    version: u32,
    language: String,
    opacity: f32,
    floating: bool,
    snap_fuse: bool,
    start_with_windows: bool,
    fast_startup: bool,
    low_power: bool,
    liquid_glass: bool,
    frosted_glass: bool,
    blur: f32,
    position: Option<[i32; 2]>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            language: "auto".into(),
            opacity: 100.,
            floating: false,
            snap_fuse: true,
            start_with_windows: true,
            fast_startup: false,
            low_power: false,
            liquid_glass: true,
            frosted_glass: true,
            blur: 13.,
            position: None,
        }
    }
}
impl Config {
    fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("config/native-general.json");
        let mut c: Self = if path.exists() {
            serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("Cannot read General Settings: {e}. File left untouched."))?
        } else {
            Self::default()
        };
        if c.version != 1 || !c.opacity.is_finite() {
            return Err("Unsupported General Settings. File left untouched.".into());
        }
        c.opacity = c.opacity.clamp(0., 100.);
        c.blur = if c.blur.is_finite() {
            c.blur.clamp(0., 80.)
        } else {
            13.
        };
        crate::fusion::set_enabled(c.snap_fuse);
        crate::motion::set_low_power(c.low_power);
        crate::glass::set_liquid_glass(c.liquid_glass);
        crate::glass::set_frosted_glass(c.frosted_glass);
        crate::glass::set_global_blur(c.blur);
        Ok(c)
    }
    fn save(&self, root: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::model::write_config_async(root.join("config/native-general.json"), bytes);
        Ok(())
    }
}

pub fn load_preferences(root: &Path) -> Result<(), String> {
    let config = Config::load(root)?;
    crate::locale::set_preference(&config.language);
    if crate::update::portable(root) && !std::env::args().any(|arg| arg == "--smoke-test") {
        crate::startup::set_enabled(root, config.start_with_windows)?;
    }
    Ok(())
}
pub struct Host {
    ui: settings_ui::Host,
    root: PathBuf,
    config: Config,
    packages: Vec<crate::widget_packages::Manifest>,
    visibility: Vec<(String, bool)>,
    pinned: Vec<String>,
    error: String,
    layout: crate::layouts::Layout,
    layout_undo: bool,
    personal_layouts: Result<Vec<crate::layouts::PersonalLayout>, String>,
    monitor_layouts: Result<crate::monitor_layouts::Rules, String>,
    smoke: bool,
    update_rx: Option<std::sync::mpsc::Receiver<Result<Option<crate::update::Release>, String>>>,
    update_candidate: Option<crate::update::Release>,
    update_status: String,
    auto_apply_update: bool,
    store_pro: crate::store_pro::StorePro,
    desktop_mode: crate::desktop_mode::config::Config,
}
impl Host {
    pub unsafe fn create(
        owner: HWND,
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        smoke: bool,
    ) -> Result<Self, String> {
        let config = Config::load(root)?;
        let ui = settings_ui::Host::create(
            owner,
            crate::locale::tr("Lumina Desktop Widgets Settings", "Cài đặt Lumina Desktop Widgets"),
            crate::locale::tr("Manage your desktop widgets", "Quản lý widget trên màn hình"),
            glass,
            vec![],
            ACTION_MESSAGE,
        )?;
        let mut host = Self {
            ui,
            root: root.into(),
            config,
            packages: vec![],
            visibility: vec![],
            pinned: vec![],
            error: String::new(),
            layout: crate::layouts::Layout::Focus,
            layout_undo: false,
            personal_layouts: crate::layouts::load_personal(root),
            monitor_layouts: crate::monitor_layouts::Rules::load(root),
            smoke,
            update_rx: None,
            update_candidate: None,
            update_status: String::new(),
            auto_apply_update: false,
            store_pro: Default::default(),
            desktop_mode: crate::desktop_mode::config::Config::load(root).unwrap_or_default(),
        };
        if !smoke {
            host.store_pro.refresh(false);
        }
        host.update_rows();
        Ok(host)
    }
    fn pages(&self) -> Vec<Page> {
        use crate::locale::tr;
        let page = |key: &str, label: &str, description: &str, icon: PageIcon, rows: Vec<Row>| Page {
            key: key.into(),
            label: label.into(),
            description: description.into(),
            icon,
            badge: None,
            rows,
        };
        let mut pages = vec![
            page(
                "widgets",
                tr("Widgets", "Widget"),
                tr(
                    "Turn widgets on or off, pin them and open their settings.",
                    "Bật, tắt, ghim và mở cài đặt của từng widget.",
                ),
                PageIcon::Widgets,
                self.widget_rows(),
            ),
            page(
                "appearance",
                tr("Appearance", "Giao diện"),
                tr("Glass effects and performance for every widget.", "Hiệu ứng kính và hiệu năng cho mọi widget."),
                PageIcon::Appearance,
                self.appearance_rows(),
            ),
            page(
                "layouts",
                tr("Layouts", "Bố cục"),
                tr("Arrange your desktop widgets in one click.", "Sắp xếp widget trên desktop chỉ với một cú nhấp."),
                PageIcon::Layouts,
                self.layout_rows(),
            ),
            Page {
                badge: Some("PRO".into()),
                ..page(
                    "desktop-mode",
                    tr("Mac-Style Mode", "Giao diện kiểu Mac"),
                    tr(
                        "Seamless Dynamic Island notch, Menu Bar, 120Hz glass Dock & widgets.",
                        "Tai thỏ Dynamic Island, Menu Bar, Dock kính 120Hz & cụm 4 widget.",
                    ),
                    PageIcon::DesktopMode,
                    self.desktop_mode_rows(),
                )
            },
            page(
                "system",
                tr("System", "Hệ thống"),
                tr("Language, startup and how widgets interact.", "Ngôn ngữ, khởi động và cách widget tương tác."),
                PageIcon::System,
                self.system_rows(),
            ),
            Page {
                badge: Some("PRO".into()),
                ..page(
                    "pro",
                    "Lumina Pro",
                    tr("Unlock more widgets and features.", "Mở khoá thêm widget và tính năng."),
                    PageIcon::Pro,
                    self.pro_rows(),
                )
            },
            page(
                "updates",
                tr("Updates", "Cập nhật"),
                tr("Keep Lumina up to date.", "Giữ Lumina luôn ở phiên bản mới nhất."),
                PageIcon::Updates,
                self.update_rows_list(),
            ),
            page(
                "about",
                tr("About", "Giới thiệu"),
                tr("Version, credits and licenses.", "Phiên bản, tác giả và giấy phép."),
                PageIcon::About,
                self.about_rows(),
            ),
        ];
        if !self.error.is_empty() {
            const ERROR: u32 = 0x3b3be0;
            for page in &mut pages {
                page.rows.insert(0, Row::highlight_note(&self.error, ERROR));
            }
        }
        pages
    }
    /// Every row of every page, in navigation order (tests look rows up by id).
    #[cfg(test)]
    fn rows(&self) -> Vec<Row> {
        self.pages().into_iter().flat_map(|page| page.rows).collect()
    }
    fn widget_rows(&self) -> Vec<Row> {
        use crate::locale::tr;
        let mut rows = vec![];
        for (i, widget) in self.packages.iter().enumerate() {
            let is_pro_widget = !crate::license::is_widget_allowed(&widget.id);
            let translated = match widget.id.as_str() {
                "launcher" => "Dock ứng dụng",
                "clock" => "Đồng hồ",
                "clock-two" => "Đồng hồ 2",
                "calendar" => "Lịch",
                "notes" => "Ghi chú",
                "music" => "YouTube",
                "controls" => "Trung tâm điều khiển",
                "pomodoro" => "Hẹn giờ Pomodoro",
                "weather" => "Thời tiết & Dự báo",
                "sysmon" => "Giám sát hệ thống",
                "battery" => "Pin & Nguồn điện",
                _ => &widget.name,
            };
            let name = tr(&widget.name, translated);
            let description_vi = match widget.id.as_str() {
                "launcher" => "Dock ứng dụng bằng kính.",
                "clock" => "Giờ với nhiều mặt đồng hồ.",
                "clock-two" => "Đồng hồ thứ hai, múi giờ khác.",
                "calendar" => "Xem theo tháng, tuần, năm, vòng.",
                "notes" => "Ghi chú nhanh trên bảng kính.",
                "music" => "YouTube trên Cốc Cốc hoặc Chrome.",
                "controls" => "Âm lượng, độ sáng, đang phát.",
                "pomodoro" => "Hẹn giờ tập trung và bấm giờ.",
                "weather" => "Thời tiết và dự báo 3 ngày.",
                "sysmon" => "CPU, RAM và ổ đĩa trực tiếp.",
                "battery" => "Pin, sạc và chế độ nguồn.",
                _ => &widget.description,
            };
            let description = tr(&widget.description, description_vi);
            let label = if is_pro_widget {
                format!("{name} ★ Pro")
            } else {
                name.to_owned()
            };
            let hint = if is_pro_widget {
                format!(
                    "{} ({} · {})",
                    description,
                    tr("Requires Lumina Pro", "Cần Lumina Pro"),
                    crate::license::PRO_PRICE
                )
            } else {
                description.to_owned()
            };
            rows.push(Row::Widget {
                id: id::widget(i, WidgetControl::Visible),
                settings_id: if widget.has_settings && !is_pro_widget {
                    id::widget(i, WidgetControl::Settings)
                } else {
                    0
                },
                pin_id: if widget.id == "launcher" {
                    0
                } else {
                    id::widget(i, WidgetControl::Pin)
                },
                label,
                hint,
                value: self
                    .visibility
                    .iter()
                    .any(|(id, visible)| id == &widget.id && *visible),
                pinned: self.pinned.iter().any(|p| p == &widget.id),
            });
        }
        rows
    }
    fn appearance_rows(&self) -> Vec<Row> {
        use crate::locale::tr;
        vec![
            Row::section(tr("Glass effects", "Hiệu ứng kính")),
            Row::toggle(
                id::LIQUID_GLASS,
                tr("Liquid glass", "Kính lỏng"),
                tr(
                    "Subtle edge refraction and chromatic shift on glass surfaces",
                    "Khúc xạ nhẹ ở mép và lệch sắc trên bề mặt kính.",
                ),
                self.config.liquid_glass,
            ),
            Row::toggle(
                id::FROSTED_GLASS,
                tr("Frosted glass", "Kính mờ"),
                tr(
                    "Blend widget backgrounds with the desktop wallpaper",
                    "Hoà nền widget với hình nền desktop.",
                ),
                self.config.frosted_glass,
            ),
            Row::slider(id::BLUR, tr("Blur size", "Độ mờ"), self.config.blur, 0., 80., "px"),
            Row::section(tr("Performance", "Hiệu năng")),
            Row::toggle(
                id::LOW_POWER,
                tr("Low-power mode", "Chế độ tiết kiệm điện"),
                tr(
                    "Reduce animation rate and blur effects for lower-spec PCs",
                    "Giảm tần suất hoạt ảnh và hiệu ứng làm mờ.",
                ),
                self.config.low_power,
            ),
        ]
    }
    fn layout_rows(&self) -> Vec<Row> {
        use crate::locale::tr;
        let mut rows = vec![
            Row::templates(
                id::LAYOUT_PREVIEW,
                tr("Preset layouts", "Bố cục mẫu"),
                self.layout.key(),
                crate::layouts::Layout::ALL
                    .into_iter()
                    .map(|layout| settings_ui::Choice::new(layout.key(), layout.label(), None))
                    .collect(),
                crate::widget_templates::Preview::Layout,
            ),
            Row::button(id::APPLY_LAYOUT, tr("Apply layout", "Áp dụng bố cục")),
        ];
        if self.layout_undo {
            rows.push(Row::button(id::UNDO_LAYOUT, tr("Undo layout", "Hoàn tác bố cục")));
        }
        rows.push(Row::section(tr("Personal layouts · Pro", "Bố cục cá nhân · Pro")));
        if crate::store_pro::owned() {
            match &self.personal_layouts {
                Ok(layouts) => {
                    rows.push(Row::button(id::SAVE_PERSONAL_LAYOUT, tr("Save current desktop…", "Lưu desktop hiện tại…")));
                    for (index, layout) in layouts.iter().enumerate() {
                        rows.push(Row::button(
                            id::PERSONAL_LAYOUT_BASE + index as u32,
                            format!("{} {}", tr("Switch to", "Chuyển sang"), layout.name),
                        ));
                    }
                }
                Err(error) => rows.push(Row::note(error)),
            }
        } else {
            rows.push(Row::note(tr(
                "Lumina Pro lets you name, save and switch between your own layouts.",
                "Lumina Pro cho phép đặt tên, lưu và chuyển giữa các bố cục của riêng bạn.",
            )));
            if let Some(price) = self.store_pro.price() {
                rows.push(Row::button(id::BUY_PRO, format!("{} · {price}", tr("Buy Lumina Pro", "Mua Lumina Pro"))));
            }
        }
        rows.push(Row::section(tr(
            "Automatic monitor layouts · Pro",
            "Tự đổi bố cục theo màn hình · Pro",
        )));
        if crate::store_pro::owned() {
            match (&self.monitor_layouts, &self.personal_layouts) {
                (Ok(rules), personal) => {
                    use crate::monitor_layouts::Target;
                    let mut choices = vec![settings_ui::Choice::new("", tr("Off", "Tắt"), None)];
                    choices.extend(crate::layouts::Layout::ALL.into_iter().map(|layout| {
                        settings_ui::Choice::new(Target::Preset(layout).key(), layout.label(), None)
                    }));
                    if let Ok(layouts) = personal {
                        choices.extend(layouts.iter().map(|layout| {
                            settings_ui::Choice::new(Target::Personal(layout.name.clone()).key(), &layout.name, None)
                        }));
                    }
                    rows.push(Row::choices(
                        id::MONITOR_CONNECTED,
                        tr("When an external monitor connects", "Khi cắm màn hình ngoài"),
                        rules.connected.as_ref().map(Target::key).unwrap_or_default(),
                        choices.clone(),
                    ));
                    rows.push(Row::choices(
                        id::MONITOR_DISCONNECTED,
                        tr("When the last external monitor disconnects", "Khi rút màn hình ngoài cuối cùng"),
                        rules.disconnected.as_ref().map(Target::key).unwrap_or_default(),
                        choices,
                    ));
                }
                (Err(error), _) => rows.push(Row::note(error)),
            }
        } else {
            rows.push(Row::note(tr(
                "Switch layouts automatically when an external monitor connects or disconnects.",
                "Tự chuyển bố cục khi cắm hoặc rút màn hình ngoài.",
            )));
        }
        rows
    }
    fn desktop_mode_rows(&self) -> Vec<Row> {
        use crate::locale::tr;
        let mut rows = vec![];
        if !crate::desktop_mode::config::has_pro_access() {
            rows.push(Row::highlight_note(
                tr(
                    "★ Mac-Style Mode (Lumina Pro) — Start with a 3–7 day Free Trial on Monthly, Save 69% Yearly, or unlock Lifetime forever.",
                    "★ Giao diện kiểu Mac (Lumina Pro) — Dùng thử miễn phí 3–7 ngày ở gói Tháng, Tiết kiệm 69% ở gói Năm, hoặc mua Trọn đời.",
                ),
                0x7c9cff,
            ));
            rows.push(Row::section(tr("Included in Mac-Style Mode", "Có gì trong Giao diện kiểu Mac?")));
            rows.push(Row::note(tr(
                "• Seamless OLED Dynamic Island Notch — Live music controls, seek bar, File Shelf drag-and-drop tray, Pomodoro timer & Quick Hub.",
                "• Tai thỏ Dynamic Island OLED liền mạch — Điều khiển nhạc & tua bài, Khay thả tệp File Shelf, hẹn giờ Pomodoro & Tiện ích nhanh.",
            )));
            rows.push(Row::note(tr(
                "• Top Menu Bar & 120Hz Glass Dock — Active app menus, ultra-smooth Auto-hide & Intelli-hide, icon magnification & Recent Stacks.",
                "• Thanh Menu Bar & Dock kính 120Hz — Menu theo app đang mở, Tự ẩn & Tự ẩn thông minh siêu mượt, phóng to icon & Ngăn xếp tệp gần đây.",
            )));
            rows.push(Row::note(tr(
                "• macOS-Style Notification Banners, 2×2 Glass Widget Cluster, Optional Safe Taskbar Hiding, Saved Layouts & 3 Pro Clock Faces.",
                "• Banner thông báo góc trên phải, Cụm 4 widget kính 2×2, Tùy chọn ẩn Taskbar có bảo vệ tự khôi phục, Lưu bố cục & 3 mặt đồng hồ Pro.",
            )));
            if crate::license::is_msix_package() {
                self.push_store_pro_offer_rows(&mut rows);
            } else {
                rows.push(Row::accent_button(
                    id::UPGRADE_PRO,
                    format!("{} ({})", tr("Upgrade to Lumina Pro", "Nâng cấp Lumina Pro"), crate::license::PRO_PRICE),
                    0x7c9cff,
                ));
            }
            return rows;
        }

        let dm = &self.desktop_mode;
        rows.push(Row::section(tr("Master control", "Điều khiển chính")));
        rows.push(Row::toggle(
            id::DM_ENABLED,
            tr("Enable Mac-Style Mode", "Bật Giao diện kiểu Mac"),
            tr(
                "Switch to the Top Menu Bar, Dynamic Island Notch, 120Hz glass Dock and 4-card widget cluster. Turning off restores your previous layout.",
                "Chuyển sang thanh Menu Bar, tai thỏ Dynamic Island, Dock kính 120Hz và cụm 4 widget. Tắt đi sẽ khôi phục bố cục cũ.",
            ),
            dm.enabled,
        ));
        rows.push(Row::note(tr(
            "Quick tips: Hover the bottom edge to reveal Auto-hide Dock · Drag Dock icons to reorder or drag up to unpin · Press Win or click Restore Taskbar anytime.",
            "Mẹo nhanh: Đưa chuột xuống mép dưới để gọi Dock tự ẩn · Kéo icon trên Dock để đổi vị trí hoặc kéo lên để bỏ ghim · Nhấn phím Win hoặc nút Khôi phục Taskbar bất kỳ lúc nào.",
        )));
        rows.push(Row::choices(
            id::DM_THEME,
            tr("Theme", "Giao diện"),
            dm.theme.key(),
            vec![
                settings_ui::Choice::new("dark", tr("Dark Glass", "Kính tối"), None),
                settings_ui::Choice::new("light", tr("Light Glass", "Kính sáng"), None),
                settings_ui::Choice::new("auto", tr("Follow Windows", "Theo Windows"), None),
            ],
        ));

        rows.push(Row::section(tr("Shell components", "Thành phần giao diện")));
        rows.push(Row::toggle(
            id::DM_MENUBAR,
            tr("Top Menu Bar", "Thanh Menu Bar trên cùng"),
            tr(
                "Active app menus, system controls, battery, Wi-Fi, search and clock.",
                "Menu ứng dụng đang mở, điều khiển cửa sổ, pin, Wi-Fi, tìm kiếm và đồng hồ.",
            ),
            dm.menu_bar,
        ));
        rows.push(Row::toggle(
            id::DM_ISLAND,
            tr("Dynamic Island", "Dynamic Island"),
            tr(
                "Compact top pill with clock, SMTC music controls and quick Pomodoro timer.",
                "Viên thuốc trên cùng hiển thị giờ, điều khiển nhạc SMTC và hẹn giờ nhanh.",
            ),
            dm.dynamic_island,
        ));
        rows.push(Row::toggle(
            id::DM_DOCK,
            tr("Single-row glass Dock", "Dock kính 1 hàng"),
            tr(
                "Bottom dock with Start, Explorer, running apps, Downloads and Recycle Bin.",
                "Dock đáy màn hình gồm Start, Explorer, app đang chạy, Tải xuống và Thùng rác.",
            ),
            dm.glass_dock,
        ));
        let size_key = if dm.dock_icon_size <= 40.0 {
            "small"
        } else if dm.dock_icon_size >= 49.0 {
            "large"
        } else {
            "medium"
        };
        rows.push(Row::choices(
            id::DM_DOCK_SIZE,
            tr("Dock icon size", "Kích thước icon thanh Dock"),
            size_key,
            vec![
                settings_ui::Choice::new("small", tr("Small (38px)", "Nhỏ (38px)"), None),
                settings_ui::Choice::new("medium", tr("Medium (44px)", "Vừa (44px)"), None),
                settings_ui::Choice::new("large", tr("Large (52px)", "Lớn (52px)"), None),
            ],
        ));
        let mag_key = if !dm.dock_magnification || dm.dock_mag_scale <= 0.02 {
            "off"
        } else if dm.dock_mag_scale <= 0.25 {
            "subtle"
        } else {
            "macos"
        };
        rows.push(Row::choices(
            id::DM_DOCK_MAG_STRENGTH,
            tr("Hover magnification (120Hz)", "Độ phóng to khi rê chuột (120Hz)"),
            mag_key,
            vec![
                settings_ui::Choice::new("off", tr("Off", "Tắt"), None),
                settings_ui::Choice::new("subtle", tr("Subtle", "Nhẹ"), None),
                settings_ui::Choice::new("macos", tr("macOS Standard", "Chuẩn macOS"), None),
            ],
        ));
        rows.push(Row::toggle(
            id::DM_DOCK_AUTOHIDE,
            tr("Auto-hide Dock", "Tự ẩn Dock"),
            tr("Slide the Dock down until you move the cursor to the bottom edge.", "Tự trượt ẩn Dock và hiện lại khi đưa chuột xuống mép dưới."),
            dm.dock_auto_hide,
        ));
        rows.push(Row::toggle(
            id::DM_DOCK_INTELLIHIDE,
            tr("Intelli-hide Dock", "Tự ẩn thông minh (Intelli-hide)"),
            tr("Hide the Dock automatically when a maximized or bottom window touches it.", "Tự trượt ẩn Dock khi cửa sổ phóng to chạm đáy; rê chuột xuống mép dưới để hiện."),
            dm.dock_intelli_hide,
        ));
        rows.push(Row::toggle(
            id::DM_DOCK_RESERVE_SPACE,
            tr("Reserve bottom space (Never overlap apps)", "Chừa vùng trống đáy (không đè app)"),
            tr("Register a bottom AppBar so maximized windows stop above the Dock.", "Đăng ký AppBar đáy để cửa sổ phóng to dừng phía trên Dock, không bao giờ bị che."),
            dm.dock_reserve_space,
        ));

        rows.push(Row::section(tr("Windows Desktop & Taskbar", "Desktop & Taskbar Windows")));
        rows.push(Row::toggle(
            id::DM_HIDE_DESKTOP_ICONS,
            tr("Hide Windows Desktop icons", "Ẩn icon ngoài Desktop Windows"),
            tr(
                "Clean wallpaper without duplicate shortcut icons (files are never modified; auto-restored on exit).",
                "Giữ màn hình sạch không bị trùng icon shortcut (không xóa/sửa file nào; tự hiện lại khi tắt).",
            ),
            dm.hide_desktop_icons,
        ));
        rows.push(Row::toggle(
            id::DM_HIDE_TASKBAR,
            tr("Hide Windows Taskbar", "Ẩn Taskbar Windows"),
            tr(
                "Off by default. Protected by a lightweight recovery guard that restores the Taskbar automatically if Lumina stops.",
                "Tắt mặc định. Có tiến trình canh gác tự động hiện lại Taskbar nếu Lumina thoát đột ngột.",
            ),
            dm.hide_taskbar,
        ));
        rows.push(Row::button(
            id::DM_RESTORE_TASKBAR,
            tr("Restore Taskbar & Desktop Icons now", "Khôi phục Taskbar & Icon Desktop ngay"),
        ));

        rows.push(Row::section(tr("Desktop widget cluster", "Cụm 4 widget kính góc phải")));
        rows.push(Row::toggle(
            id::DM_WIDGETS,
            tr("Show 2×2 desktop widget cluster", "Hiển thị cụm 4 widget vuông 2×2"),
            tr("Draggable glass cards on the top-right of your primary monitor.", "Các thẻ kính kéo di chuyển được ở góc phải trên màn hình chính."),
            dm.widgets_enabled,
        ));
        if dm.widgets_enabled {
            rows.push(Row::toggle(id::DM_WIDGET_CAL, tr("Calendar card", "Thẻ Lịch ngày"), "", dm.widget_calendar));
            rows.push(Row::toggle(id::DM_WIDGET_CLOCK, tr("Analog Clock card", "Thẻ Đồng hồ kim"), "", dm.widget_clock));
            rows.push(Row::toggle(id::DM_WIDGET_BATTERY, tr("Battery Ring card", "Thẻ Vòng tròn Pin"), "", dm.widget_battery));
            rows.push(Row::toggle(id::DM_WIDGET_SYSTEM, tr("System CPU & RAM card", "Thẻ Hệ thống CPU & RAM"), "", dm.widget_system));
        }

        rows.push(Row::section(tr("Notifications (macOS Style)", "Thông báo kiểu macOS")));
        rows.push(Row::choices(
            id::DM_NOTIF_STYLE,
            tr("Notification style", "Kiểu hiển thị thông báo"),
            dm.notification_style.key(),
            vec![
                settings_ui::Choice::new("banner", tr("Top-Right Banner", "Banner góc trên phải"), None),
                settings_ui::Choice::new("island", "Dynamic Island", None),
                settings_ui::Choice::new("off", tr("Windows Default", "Mặc định Windows"), None),
            ],
        ));
        rows.push(Row::toggle(
            id::DM_SUPPRESS_WIN_TOAST,
            tr("Hide duplicate Windows bottom-right popup", "Ẩn popup góc dưới phải của Windows"),
            tr(
                "Pair with Windows Do Not Disturb for a completely clean top-right / Dynamic Island alert experience.",
                "Kết hợp bật Không làm phiền (Do Not Disturb) của Windows để không bị nhảy trùng góc dưới phải.",
            ),
            dm.suppress_windows_toast,
        ));
        rows.push(Row::button(
            id::DM_TEST_NOTIF,
            tr("Send Test macOS Notification Banner", "Gửi thông báo thử (macOS Banner)"),
        ));
        rows.push(Row::button(
            id::DM_GRANT_NOTIF_ACCESS,
            tr("Grant Notification Access & Open Windows Settings", "Cấp quyền đọc Thông báo & Mở Cài đặt Windows"),
        ));
        rows.push(Row::note(tr(
            "Note: Captures standard Windows notifications (Chrome, Edge, Mail, Teams, System). Apps with custom Electron popups (such as Zalo PC) draw their own corner popups outside Windows Notification Center.",
            "Lưu ý: Hỗ trợ toàn bộ thông báo chuẩn Windows (Chrome, Edge, Mail, Teams, Hệ thống). Các app tự vẽ popup riêng ngoài Windows (như Zalo PC) sẽ vẫn hiển thị ở góc mặc định của app đó.",
        )));
        rows.push(Row::button(
            id::DM_RESET_LAYOUT,
            tr("Reset Dock Size & Widget Positions", "Đặt lại cỡ Dock & vị trí 4 Widget"),
        ));

        rows.push(Row::section(tr("Menu Bar logo", "Logo thanh Menu Bar")));
        rows.push(Row::button(
            id::DM_PICK_LOGO,
            tr("Choose custom logo image…", "Chọn ảnh logo tùy chỉnh…"),
        ));
        if dm.custom_logo_path.is_some() {
            rows.push(Row::button(
                id::DM_RESET_LOGO,
                tr("Reset to Lumina logo", "Khôi phục logo Lumina mặc định"),
            ));
        }

        rows
    }
    fn system_rows(&self) -> Vec<Row> {
        use crate::locale::tr;
        let mut rows = vec![Row::choices(
            id::LANGUAGE,
            tr("Language", "Ngôn ngữ"),
            &self.config.language,
            vec![
                settings_ui::Choice::new("auto", tr("Follow Windows", "Theo Windows"), None),
                settings_ui::Choice::new("en", "English", None),
                settings_ui::Choice::new("vi", "Tiếng Việt", None),
            ],
        )];
        if !crate::license::is_msix_package() {
            rows.extend([
                Row::section(tr("Startup", "Khởi động")),
                Row::toggle(
                    id::START_WITH_WINDOWS,
                    tr("Start with Windows", "Khởi động cùng Windows"),
                    tr(
                        "Open Lumina Desktop Widgets automatically when you sign in",
                        "Tự mở Lumina khi bạn đăng nhập Windows.",
                    ),
                    self.config.start_with_windows,
                ),
                Row::toggle(
                    id::FAST_STARTUP,
                    tr("Fast startup (no OS delay)", "Khởi động nhanh"),
                    tr(
                        "Opens via Task Scheduler at sign-in (admin); app restarts",
                        "Mở qua Task Scheduler khi đăng nhập (cần Admin); app sẽ khởi động lại.",
                    ),
                    self.config.fast_startup,
                ),
            ]);
        }
        rows.extend([
            Row::section(tr("Interaction", "Tương tác")),
            Row::toggle(
                id::SNAP_FUSE,
                tr("Snap & fuse widgets", "Hít và ghép widget"),
                tr("Join nearby widgets; drag apart to separate", "Ghép các widget ở gần nhau. Kéo ra để tách."),
                crate::fusion::enabled(),
            ),
        ]);
        rows
    }
    fn push_store_pro_offer_rows(&self, rows: &mut Vec<Row>) {
        use crate::locale::tr;
        use crate::store_pro::{Plan, Status};
        if let Some(price) = self.store_pro.price_for(Plan::Monthly) {
            rows.push(Row::button(
                id::BUY_PRO_MONTHLY,
                format!(
                    "{} · {price}",
                    tr("Lumina Pro Monthly (Free trial)", "Lumina Pro gói Tháng (Có dùng thử)")
                ),
            ));
        }
        if let Some(price) = self.store_pro.price_for(Plan::Yearly) {
            rows.push(Row::accent_button(
                id::BUY_PRO_YEARLY,
                format!(
                    "{} · {price}",
                    tr("Lumina Pro Yearly (Save 69%)", "Lumina Pro gói Năm (Tiết kiệm 69%)")
                ),
                0x7c9cff,
            ));
        }
        if let Some(price) = self.store_pro.price_for(Plan::Lifetime) {
            rows.push(Row::accent_button(
                id::BUY_PRO,
                format!(
                    "{} · {price}",
                    tr("Lumina Pro Lifetime (One-time)", "Lumina Pro Trọn đời (Mua 1 lần)")
                ),
                0x22c55e,
            ));
        }
        let status = match self.store_pro.status() {
            Status::Checking => tr("Checking Microsoft Store…", "Đang kiểm tra Microsoft Store…"),
            Status::Purchasing => tr("Waiting for Microsoft Store…", "Đang chờ Microsoft Store…"),
            Status::Unavailable => tr(
                "Microsoft Store could not confirm the add-on. Try again later.",
                "Microsoft Store chưa xác nhận được gói. Hãy thử lại sau.",
            ),
            Status::NotPurchased => tr("Purchase was not completed.", "Giao dịch chưa hoàn tất."),
            Status::Idle => "",
        };
        if !status.is_empty() {
            rows.push(Row::note(status));
        }
        rows.push(Row::button(
            id::RESTORE_PURCHASE,
            tr("Check or restore purchase", "Kiểm tra hoặc khôi phục giao dịch"),
        ));
    }
    fn pro_rows(&self) -> Vec<Row> {
        use crate::locale::tr;
        let mut rows = vec![];
        if crate::license::is_msix_package() {
            rows.push(Row::note(tr(
                "Microsoft Store edition · All included widgets are free.",
                "Bản Microsoft Store · Miễn phí mọi widget cơ bản đi kèm.",
            )));
            rows.push(Row::note(tr(
                "Desktop Mode (Menu Bar, Dynamic Island, glass Dock & widgets), personal layouts, automatic monitor switching and three clock faces: Studio Analog, Neon Flip and Minimal Digital.",
                "Chế độ Desktop (Menu Bar, Dynamic Island, Dock kính & cụm widget), bố cục cá nhân, tự đổi bố cục theo màn hình và ba mặt đồng hồ: Studio Analog, Neon Flip và Minimal Digital.",
            )));
            if crate::store_pro::owned() {
                rows.push(Row::note(tr(
                    "Owned · Desktop Mode, personal layouts, monitor switching and Pro clock faces are unlocked.",
                    "Đã sở hữu · Đã mở khóa Chế độ Desktop, bố cục cá nhân, tự đổi màn hình và mặt đồng hồ Pro.",
                )));
                rows.push(Row::button(
                    id::RESTORE_PURCHASE,
                    tr("Check or restore purchase", "Kiểm tra hoặc khôi phục giao dịch"),
                ));
            } else {
                self.push_store_pro_offer_rows(&mut rows);
            }
        } else if crate::license::is_pro() {
            rows.push(Row::highlight_note(
                tr(
                    "★ Lumina Pro Active — All widgets and glass features unlocked",
                    "★ Lumina Pro đã kích hoạt — Đã mở khoá mọi widget và hiệu ứng kính",
                ),
                0x22c55e,
            ));
        } else {
            let price = crate::license::PRO_PRICE;
            rows.push(Row::highlight_note(
                format!(
                    "{} ({price}) {}",
                    tr("Lumina Free Edition — Upgrade to Pro", "Lumina bản miễn phí — Nâng cấp Pro"),
                    tr(
                        "for Music Coverflow, Sticky Notes, Control Center, Magnification & Auto-Hide",
                        "để có Nhạc Coverflow, Ghi chú dán, Trung tâm điều khiển, Phóng to & Tự ẩn Dock",
                    ),
                ),
                0xe5881e,
            ));
            rows.push(Row::accent_button(
                id::UPGRADE_PRO,
                format!("{} ({price})", tr("Upgrade to Lumina Pro", "Nâng cấp Lumina Pro")),
                0x7c9cff,
            ));
        }
        rows
    }
    fn update_rows_list(&self) -> Vec<Row> {
        use crate::locale::tr;
        const UPDATE_ACCENT: u32 = 0xe5881e;
        let mut rows = vec![];
        if crate::license::is_msix_package() {
            rows.push(Row::note(tr("Updates are managed by Microsoft Store.", "Microsoft Store quản lý cập nhật.")));
        } else if self.update_rx.is_none() {
            rows.push(Row::button(id::CHECK_UPDATES, tr("Check for updates", "Kiểm tra cập nhật")));
            if let Some(release) = &self.update_candidate {
                if crate::update::portable(&self.root) && !crate::update::pending(&self.root) {
                    rows.push(Row::accent_button(
                        id::UPDATE_NOW,
                        format!("{} · v{}", tr("Update now", "Cập nhật ngay"), release.version),
                        UPDATE_ACCENT,
                    ));
                    rows.push(Row::button(
                        id::DOWNLOAD_PACKAGE,
                        format!("{} v{}", tr("Download package", "Tải gói"), release.version),
                    ));
                } else if !crate::update::portable(&self.root) {
                    rows.push(Row::accent_button(
                        id::DOWNLOAD_PACKAGE,
                        format!("{} v{}", tr("Download package", "Tải gói"), release.version),
                        UPDATE_ACCENT,
                    ));
                }
            }
            if crate::update::pending(&self.root) {
                rows.push(Row::accent_button(
                    id::RESTART_UPDATE,
                    tr("Restart and apply update", "Khởi động lại và cập nhật"),
                    UPDATE_ACCENT,
                ));
            }
            rows.push(Row::button(id::OPEN_RELEASES, tr("Open GitHub Releases", "Mở GitHub Releases")));
        }
        if !self.update_status.is_empty() {
            if self.update_candidate.is_some()
                || crate::update::pending(&self.root)
                || self.update_rx.is_some()
            {
                rows.push(Row::highlight_note(&self.update_status, UPDATE_ACCENT));
            } else {
                rows.push(Row::note(&self.update_status));
            }
        }
        rows
    }
    fn about_rows(&self) -> Vec<Row> {
        use crate::locale::tr;
        vec![
            Row::note(format!(
                "Lumina Desktop Widgets {} · MTD Studio · {} · MIT License",
                crate::update::installed_version(&self.root),
                tr("Based on Lumen by Nhat Ng", "Dựa trên Lumen của Nhat Ng"),
            )),
            Row::button(id::CREDITS, tr("Credits & licenses", "Tác giả và giấy phép")),
            Row::button(id::PRIVACY, tr("Privacy notice", "Thông báo quyền riêng tư")),
        ]
    }
    fn update_rows(&mut self) {
        self.ui.set_titles(
            crate::locale::tr("Lumina Desktop Widgets Settings", "Cài đặt Lumina Desktop Widgets"),
            crate::locale::tr("Manage your desktop widgets", "Quản lý widget trên màn hình"),
        );
        self.ui.set_pages(self.pages());
    }
    pub unsafe fn show(&mut self) {
        if !self.smoke { self.store_pro.refresh(true); }
        self.update_rows();
        self.ui.show();
    }
    pub unsafe fn hide(&mut self) {
        self.ui.hide();
    }
    pub fn hwnd(&self) -> HWND {
        self.ui.hwnd()
    }
    pub fn set_packages(&mut self, packages: Vec<crate::widget_packages::Manifest>) {
        self.packages = packages;
        self.update_rows();
    }
    pub fn set_visibility(&mut self, visibility: Vec<(String, bool)>) {
        if self.visibility == visibility {
            return;
        }
        self.visibility = visibility;
        self.update_rows();
    }
    pub fn set_pinned(&mut self, pinned: Vec<String>) {
        if self.pinned == pinned {
            return;
        }
        self.pinned = pinned;
        self.update_rows();
    }
    pub fn set_layout_undo(&mut self, available: bool) {
        self.layout_undo = available;
        self.error.clear();
        self.update_rows();
    }
    pub fn set_desktop_mode_config(&mut self, cfg: crate::desktop_mode::config::Config) {
        self.desktop_mode = cfg;
        self.update_rows();
    }
    pub fn set_desktop_mode_and_visibility(
        &mut self,
        cfg: crate::desktop_mode::config::Config,
        visibility: Vec<(String, bool)>,
    ) {
        self.desktop_mode = cfg;
        self.visibility = visibility;
        self.update_rows();
    }
    pub fn monitor_rules(&self) -> Option<&crate::monitor_layouts::Rules> {
        if !crate::store_pro::owned() {
            return None;
        }
        self.monitor_layouts.as_ref().ok().filter(|rules| rules.enabled())
    }

    fn set_monitor_layout(&mut self, connected: bool, key: &str) -> Result<(), String> {
        use crate::monitor_layouts::Target;
        let mut rules = self.monitor_layouts.as_ref().map_err(Clone::clone)?.clone();
        let layout = if key.is_empty() {
            None
        } else {
            let target = Target::from_key(key).ok_or_else(|| "Unknown monitor layout.".to_owned())?;
            if let Target::Personal(name) = &target {
                self.personal_layout(name)?;
            }
            Some(target)
        };
        if connected {
            rules.connected = layout;
        } else {
            rules.disconnected = layout;
        }
        if !self.smoke {
            rules.save(&self.root)?;
        }
        self.monitor_layouts = Ok(rules);
        Ok(())
    }

    pub fn personal_layout(&self, name: &str) -> Result<crate::layouts::Snapshot, String> {
        let layouts = self.personal_layouts.as_ref().map_err(Clone::clone)?;
        layouts.iter().find(|layout| layout.name == name)
            .map(|layout| layout.desktop.clone())
            .ok_or_else(|| crate::locale::tr("Personal layout not found.", "Không tìm thấy bố cục cá nhân.").into())
    }

    pub unsafe fn save_personal_layout(&mut self, desktop: crate::layouts::Snapshot) -> Result<(), String> {
        use crate::locale::tr;
        let layouts = self.personal_layouts.as_ref().map_err(Clone::clone)?;
        let owner = self.hwnd();
        let Some(name) = crate::text_prompt::choose(owner, tr("Name this desktop layout", "Đặt tên bố cục desktop"), "") else {
            return Ok(());
        };
        if layouts.iter().any(|layout| layout.name == name.trim()) {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            if MessageBoxW(
                owner,
                wide(tr("Replace the saved layout with this name?", "Ghi đè bố cục đã lưu cùng tên?")).as_ptr(),
                wide(tr("Personal layouts", "Bố cục cá nhân")).as_ptr(),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            ) != IDYES {
                return Ok(());
            }
        }
        self.personal_layouts = Ok(crate::layouts::save_personal(&self.root, layouts, &name, desktop)?);
        self.error.clear();
        self.update_rows();
        Ok(())
    }

    fn apply_changes(&mut self, changes: Vec<Change>) -> Vec<Action> {
        let mut actions = vec![];
        let mut dirty = false;
        for change in changes {
            if let Some((index, control)) = id::widget_target(change.id) {
                let Some(widget) = self.packages.get(index) else {
                    continue;
                };
                match (control, change.value) {
                    (WidgetControl::Visible, Value::Bool(open)) => actions.push(if open {
                        Action::Show(widget.id.clone())
                    } else {
                        Action::Hide(widget.id.clone())
                    }),
                    (WidgetControl::Settings, Value::Action) => {
                        actions.push(Action::Settings(widget.id.clone()))
                    }
                    (WidgetControl::Pin, Value::Bool(pin)) => {
                        if pin {
                            if !self.pinned.iter().any(|p| p == &widget.id) {
                                self.pinned.push(widget.id.clone());
                            }
                        } else {
                            self.pinned.retain(|p| p != &widget.id);
                        }
                        actions.push(Action::Pin(widget.id.clone(), pin));
                    }
                    _ => {}
                }
                continue;
            }
            match (change.id, change.value) {
                (id::LAYOUT_PREVIEW, Value::Choice(value)) => {
                    if let Some(layout) = crate::layouts::Layout::ALL.into_iter().find(|l| l.key() == value) {
                        self.layout = layout;
                    }
                }
                (id::APPLY_LAYOUT, Value::Action) => actions.push(Action::ApplyLayout(self.layout)),
                (id::UNDO_LAYOUT, Value::Action) if self.layout_undo => actions.push(Action::UndoLayout),
                (id::SAVE_PERSONAL_LAYOUT, Value::Action) if crate::store_pro::owned() => {
                    actions.push(Action::SavePersonalLayout)
                }
                (rule @ (id::MONITOR_CONNECTED | id::MONITOR_DISCONNECTED), Value::Choice(name))
                    if crate::store_pro::owned() =>
                {
                    self.error = self
                        .set_monitor_layout(rule == id::MONITOR_CONNECTED, &name)
                        .err()
                        .unwrap_or_default();
                }
                (row, Value::Action)
                    if (id::PERSONAL_LAYOUT_BASE
                        ..id::PERSONAL_LAYOUT_BASE + crate::layouts::PERSONAL_LIMIT as u32)
                        .contains(&row)
                        && crate::store_pro::owned() =>
                {
                    let index = (row - id::PERSONAL_LAYOUT_BASE) as usize;
                    if let Some(layout) = self.personal_layouts.as_ref().ok().and_then(|layouts| layouts.get(index)) {
                        actions.push(Action::ApplyPersonalLayout(layout.name.clone()));
                    }
                }
                (id::BUY_PRO, Value::Action) if !self.smoke => {
                    self.store_pro.buy_plan(self.ui.hwnd(), crate::store_pro::Plan::Lifetime);
                    self.update_rows();
                }
                (id::BUY_PRO_MONTHLY, Value::Action) if !self.smoke => {
                    self.store_pro.buy_plan(self.ui.hwnd(), crate::store_pro::Plan::Monthly);
                    self.update_rows();
                }
                (id::BUY_PRO_YEARLY, Value::Action) if !self.smoke => {
                    self.store_pro.buy_plan(self.ui.hwnd(), crate::store_pro::Plan::Yearly);
                    self.update_rows();
                }
                (id::RESTORE_PURCHASE, Value::Action) if !self.smoke => {
                    self.store_pro.refresh(true);
                    self.update_rows();
                }
                (id::LANGUAGE, Value::Choice(value)) if ["auto", "en", "vi"].contains(&value.as_str()) => {
                    self.config.language = value;
                    crate::locale::set_preference(&self.config.language);
                    dirty = true;
                }
                (id::START_WITH_WINDOWS, Value::Bool(v)) if !crate::license::is_msix_package() => {
                    if crate::update::portable(&self.root) {
                        match crate::startup::set_enabled(&self.root, v) {
                            Ok(()) => {
                                self.config.start_with_windows = v;
                                dirty = true;
                                self.error.clear();
                            }
                            Err(error) => self.error = error,
                        }
                        continue;
                    }
                    use std::os::windows::process::CommandExt;
                    let python =
                        std::env::var_os("LUMEN_PYTHON").unwrap_or_else(|| "python".into());
                    match std::process::Command::new(python)
                        .arg(self.root.join("startup_windows.py"))
                        .arg(if v { "--enable" } else { "--disable" })
                        .creation_flags(0x08000000)
                        .output()
                    {
                        Ok(out) if out.status.success() => {
                            self.config.start_with_windows = v;
                            dirty = true;
                            self.error.clear();
                        }
                        Ok(out) => {
                            self.error = String::from_utf8_lossy(&out.stderr).trim().to_string()
                        }
                        Err(e) => self.error = e.to_string(),
                    }
                }
                (id::SNAP_FUSE, Value::Bool(v)) => {
                    self.config.snap_fuse = v;
                    crate::fusion::set_enabled(v);
                    dirty = true;
                }
                (id::LOW_POWER, Value::Bool(v)) => {
                    self.config.low_power = v;
                    crate::motion::set_low_power(v);
                    crate::glass::clear_cache();
                    if v {
                        crate::render::clear_caches();
                        unsafe {
                            windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx(
                                windows_sys::Win32::System::Threading::GetCurrentProcess(),
                                usize::MAX,
                                usize::MAX,
                                0,
                            );
                        }
                    }
                    actions.push(Action::RefreshGlass);
                    dirty = true;
                }
                (id::LIQUID_GLASS, Value::Bool(v)) => {
                    self.config.liquid_glass = v;
                    crate::glass::set_liquid_glass(v);
                    actions.push(Action::RefreshGlass);
                    dirty = true;
                }
                (id::FAST_STARTUP, Value::Bool(v)) if !crate::license::is_msix_package() => {
                    match crate::startup::set_fast_startup_elevated(v) {
                        Ok(()) => {
                            self.config.fast_startup = v;
                            dirty = true;
                            self.error.clear();
                        }
                        Err(error) => self.error = error,
                    }
                }
                (id::FROSTED_GLASS, Value::Bool(v)) => {
                    self.config.frosted_glass = v;
                    crate::glass::set_frosted_glass(v);
                    actions.push(Action::RefreshGlass);
                    dirty = true;
                }
                (id::BLUR, Value::Number(v)) => {
                    self.config.blur = v.clamp(0., 80.);
                    crate::glass::set_global_blur(self.config.blur);
                    actions.push(Action::RefreshGlass);
                    dirty = true;
                }
                (id::UPGRADE_PRO, Value::Action) => {
                    crate::license::open_store_purchase();
                }
                (id::DM_ENABLED, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.enabled = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_MENUBAR, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.menu_bar = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_ISLAND, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.dynamic_island = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_DOCK, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.glass_dock = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_HIDE_TASKBAR, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.hide_taskbar = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_WIDGETS, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.widgets_enabled = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_WIDGET_CAL, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.widget_calendar = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_WIDGET_CLOCK, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.widget_clock = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_WIDGET_BATTERY, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.widget_battery = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_WIDGET_SYSTEM, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.widget_system = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_THEME, Value::Choice(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.theme = crate::desktop_mode::config::ThemeMode::from_key(&v);
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_DOCK_MAG, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.dock_magnification = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_DOCK_SIZE, Value::Choice(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.dock_icon_size = match v.as_str() {
                        "small" => 38.0,
                        "large" => 52.0,
                        _ => 44.0,
                    };
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_DOCK_MAG_STRENGTH, Value::Choice(v)) if crate::desktop_mode::config::has_pro_access() => {
                    match v.as_str() {
                        "off" => {
                            self.desktop_mode.dock_magnification = false;
                            self.desktop_mode.dock_mag_scale = 0.0;
                        }
                        "subtle" => {
                            self.desktop_mode.dock_magnification = true;
                            self.desktop_mode.dock_mag_scale = 0.20;
                        }
                        _ => {
                            self.desktop_mode.dock_magnification = true;
                            self.desktop_mode.dock_mag_scale = 0.36;
                        }
                    }
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_TEST_NOTIF, Value::Action) if crate::desktop_mode::config::has_pro_access() => {
                    actions.push(Action::TestDesktopNotification);
                }
                (id::DM_RESET_LAYOUT, Value::Action) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.dock_icon_size = 44.0;
                    self.desktop_mode.dock_mag_scale = 0.36;
                    self.desktop_mode.dock_magnification = true;
                    self.desktop_mode.widget_positions = [None, None, None, None];
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_DOCK_AUTOHIDE, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.dock_auto_hide = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_DOCK_INTELLIHIDE, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.dock_intelli_hide = v;
                    if v {
                        self.desktop_mode.dock_reserve_space = false;
                    }
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_DOCK_RESERVE_SPACE, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.dock_reserve_space = v;
                    if v {
                        self.desktop_mode.dock_auto_hide = false;
                        self.desktop_mode.dock_intelli_hide = false;
                    }
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_HIDE_DESKTOP_ICONS, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.hide_desktop_icons = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_NOTIF_STYLE, Value::Choice(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.notification_style =
                        crate::desktop_mode::config::NotificationStyle::from_key(&v);
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_SUPPRESS_WIN_TOAST, Value::Bool(v)) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.suppress_windows_toast = v;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_GRANT_NOTIF_ACCESS, Value::Action) if !self.smoke => {
                    actions.push(Action::RequestNotificationAccess);
                }
                (id::DM_PICK_LOGO, Value::Action) if crate::desktop_mode::config::has_pro_access() && !self.smoke => {
                    if let Some(path) = pick_logo_file(self.ui.hwnd()) {
                        self.desktop_mode.custom_logo_path = Some(path);
                        actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                    }
                }
                (id::DM_RESET_LOGO, Value::Action) if crate::desktop_mode::config::has_pro_access() => {
                    self.desktop_mode.custom_logo_path = None;
                    actions.push(Action::UpdateDesktopMode(self.desktop_mode.clone()));
                }
                (id::DM_RESTORE_TASKBAR, Value::Action) => {
                    self.desktop_mode.hide_taskbar = false;
                    actions.push(Action::RestoreTaskbar);
                }
                (id::CHECK_UPDATES, Value::Action) => self.start_update_check(),
                (id::UPDATE_NOW, Value::Action) => actions.extend(self.trigger_update_now()),
                (id::RESTART_UPDATE, Value::Action) if self.update_rx.is_none() && !self.smoke => {
                    actions.push(Action::RestartUpdate)
                }
                (id::OPEN_RELEASES, Value::Action) if !self.smoke => unsafe {
                    crate::update::open_releases();
                },
                (id::DOWNLOAD_PACKAGE, Value::Action) if !self.smoke => unsafe {
                    let url = self
                        .update_candidate
                        .as_ref()
                        .map(|release| release.url.as_str())
                        .unwrap_or("");
                    crate::update::open_download(url);
                },
                (doc @ (id::CREDITS | id::PRIVACY), Value::Action) if !self.smoke => {
                    let path = if doc == id::CREDITS { "LICENSES/CREDITS.txt" } else { "docs/PRIVACY.txt" };
                    let file = crate::model::resource_root(&self.root).join(path);
                    if file.is_file() {
                        crate::model::shell_open_async(file.to_string_lossy().into_owned(), None);
                    } else {
                        self.error = format!("Missing information file: {path}");
                    }
                },
                _ => {}
            }
        }
        if dirty && !self.smoke {
            if let Err(e) = self.config.save(&self.root) {
                self.error = e;
            }
        }
        self.update_rows();
        actions
    }
    pub fn take_actions(&mut self) -> Vec<Action> {
        let changes = self.ui.take_changes();
        self.apply_changes(changes)
    }
    pub fn report_error(&mut self, error: &str) {
        if self.error == error {
            return;
        }
        self.error = error.into();
        self.update_rows();
    }
    pub unsafe fn refresh(&mut self) {
        self.ui.refresh();
    }
    pub fn has_update(&self) -> bool {
        self.update_candidate.is_some() || crate::update::pending(&self.root)
    }
    pub fn start_update_check(&mut self) {
        if self.update_rx.is_some() || self.smoke || crate::license::is_msix_package() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let root = self.root.clone();
        self.update_rx = Some(rx);
        self.update_candidate = None;
        self.auto_apply_update = false;
        self.update_status = "Checking GitHub…".into();
        std::thread::spawn(move || {
            let _ = tx.send(crate::update::check(&root));
        });
        self.update_rows();
    }
    pub fn trigger_update_now(&mut self) -> Vec<Action> {
        if self.update_rx.is_some() || self.smoke || crate::license::is_msix_package() {
            return Vec::new();
        }
        if crate::update::pending(&self.root) {
            return vec![Action::RestartUpdate];
        }
        if let Some(candidate) = self.update_candidate.clone() {
            if crate::update::portable(&self.root) {
                let (tx, rx) = std::sync::mpsc::channel();
                let root = self.root.clone();
                self.update_rx = Some(rx);
                self.auto_apply_update = true;
                self.update_status =
                    format!("Downloading and extracting Lumina Desktop Widgets {}…", candidate.version);
                std::thread::spawn(move || {
                    let _ = tx.send(crate::update::stage(&root, &candidate).map(|_| None));
                });
                self.update_rows();
            } else {
                unsafe {
                    crate::update::open_download(&candidate.url);
                }
            }
        }
        Vec::new()
    }
    pub fn poll_update(&mut self) -> Vec<Action> {
        let owned = crate::store_pro::owned();
        if self.store_pro.poll() {
            self.update_rows();
        }
        let mut actions = Vec::new();
        if owned != crate::store_pro::owned() {
            actions.push(Action::RefreshGlass);
        }
        let result = self.update_rx.as_ref().map(|rx| rx.try_recv());
        match result {
            Some(Ok(value)) => {
                self.update_rx = None;
                match value {
                    Ok(Some(release)) => {
                        self.auto_apply_update = false;
                        self.update_status =
                            format!("New version Lumina Desktop Widgets {} is available!", release.version);
                        self.update_candidate = Some(release);
                    }
                    Ok(None) => {
                        self.update_candidate = None;
                        if crate::update::pending(&self.root) {
                            if self.auto_apply_update {
                                self.auto_apply_update = false;
                                self.update_status =
                                    "Update extracted. Restarting Lumina Desktop Widgets to apply…".into();
                                actions.push(Action::RestartUpdate);
                            } else {
                                self.update_status =
                                    "Verified update ready. Restart to apply.".into();
                            }
                        } else {
                            self.auto_apply_update = false;
                            self.update_status =
                                "No newer compatible stable release is published.".into();
                        }
                    }
                    Err(error) => {
                        self.auto_apply_update = false;
                        self.update_status = error;
                    }
                }
                self.update_rows();
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                self.update_rx = None;
                self.auto_apply_update = false;
                self.update_status = "Update worker stopped. Try again.".into();
                self.update_rows();
            }
            _ => {}
        }
        actions
    }
}

fn pick_logo_file(owner: HWND) -> Option<String> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    unsafe {
        let mut buf = [0u16; 1024];
        let filter: Vec<u16> = "Images (*.png;*.ico;*.jpg;*.bmp)\0*.png;*.ico;*.jpg;*.bmp\0\0"
            .encode_utf16()
            .collect();
        let mut ofn: OPENFILENAMEW = zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
        if GetOpenFileNameW(&mut ofn) != 0 {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let path = String::from_utf16_lossy(&buf[..len]);
            if !path.is_empty() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Review aid: renders every General page in Vietnamese when
    /// `LUMEN_SETTINGS_PNG` is set (locale is process-wide, so it is not run otherwise).
    #[test]
    fn vietnamese_pages_render_for_review() {
        if std::env::var_os("LUMEN_SETTINGS_PNG").is_none() {
            return;
        }
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        crate::locale::set_preference("vi");
        let root = std::env::temp_dir().join(format!("lumen-general-vi-{}", std::process::id()));
        unsafe {
            let glass = Rc::new(RefCell::new(Glass::new(13., 1.)));
            let mut host = Host::create(std::ptr::null_mut(), &root, glass, true).unwrap();
            let registry = crate::widget_packages::Registry::discover(&crate::model::root());
            host.set_packages(registry.manifests().to_vec());
            for (index, page) in host.pages().iter().enumerate() {
                let mut pages = host.pages();
                // Show page `index` by moving it first; keys keep it selected.
                let chosen = pages.remove(index);
                pages.insert(0, chosen);
                let mut ui = settings_ui::Host::create(
                    std::ptr::null_mut(),
                    "Cài đặt Lumina Desktop Widgets",
                    "",
                    Rc::new(RefCell::new(Glass::new(13., 1.))),
                    vec![],
                    ACTION_MESSAGE,
                )
                .unwrap();
                ui.set_pages(pages);
                let (w, h, pixels) = ui.render_for_test();
                settings_ui::snapshot_check(&format!("general-vi-{}", page.key), w, h, &pixels);
            }
        }
        crate::locale::set_preference("auto");
    }
    #[test]
    fn widget_row_ids_round_trip_and_keep_their_numbers() {
        assert_eq!(id::widget(0, WidgetControl::Visible), 1000);
        assert_eq!(id::widget(2, WidgetControl::Settings), 1007);
        assert_eq!(id::widget(4, WidgetControl::Pin), 1014);
        for index in 0..12 {
            for control in [WidgetControl::Visible, WidgetControl::Settings, WidgetControl::Pin] {
                assert_eq!(id::widget_target(id::widget(index, control)), Some((index, control)));
            }
        }
        assert_eq!(id::widget_target(id::UPGRADE_PRO), None);
        assert_eq!(id::widget_target(id::PERSONAL_LAYOUT_BASE), None);
    }
    #[test]
    fn update_controls_follow_worker_state_without_starting_network_in_tests() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-update-ui-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        unsafe {
            let glass = Rc::new(RefCell::new(Glass::new(13., 1.)));
            let mut host = Host::create(std::ptr::null_mut(), &root, glass, true).unwrap();
            let has = |rows: &Vec<Row>, wanted| {
                rows.iter()
                    .any(|row| matches!(row,Row::Button{id,..} if *id==wanted))
            };
            assert!(has(&host.rows(), 7));
            assert!(!has(&host.rows(), 8));
            assert!(has(&host.rows(), 11));
            assert!(!has(&host.rows(), 4) && !has(&host.rows(), 5));
            assert!(!host
                .rows()
                .iter()
                .any(|r| matches!(r, Row::Slider { id: 1, .. })));
            assert!(host
                .rows()
                .iter()
                .any(|row| matches!(row,Row::Note(text) if text.contains("Nhat Ng"))));
            let (tx, rx) = std::sync::mpsc::channel();
            host.update_rx = Some(rx);
            assert!(!has(&host.rows(), 7));
            tx.send(Ok(Some(crate::update::Release {
                version: "0.2.0".into(),
                url: String::new(),
                digest: String::new(),
            })))
            .unwrap();
            assert!(host.poll_update().is_empty());
            assert!(host.update_status.contains("0.2.0"));
            assert!(host
                .rows()
                .iter()
                .any(|row| matches!(row, Row::HighlightNote { text, .. } if text.contains("0.2.0"))));
            assert!(has(&host.rows(), 7));
            assert!(
                !has(&host.rows(), 8),
                "source builds must not install portable updates over source"
            );
            assert!(
                has(&host.rows(), 14),
                "source builds should offer a direct Download Package button"
            );
            std::fs::write(root.join("lumen-portable.json"), "{}").unwrap();
            assert!(has(&host.rows(), 8));
            assert!(has(&host.rows(), 14));
            let (tx, rx) = std::sync::mpsc::channel();
            host.update_rx = Some(rx);
            tx.send(Err("offline".into())).unwrap();
            assert!(host.poll_update().is_empty());
            assert_eq!(host.update_status, "offline");
            assert!(has(&host.rows(), 7));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn general_config_round_trips_and_rejects_corruption() {
        assert!(Config::default().start_with_windows);
        let root = std::env::temp_dir().join(format!("lumen-general-model-{}", std::process::id()));
        let c = Config {
            opacity: 42.,
            floating: true,
            start_with_windows: false,
            ..Config::default()
        };
        c.save(&root).unwrap();
        let c = Config::load(&root).unwrap();
        assert_eq!(c.opacity, 42.);
        assert!(c.floating);
        assert!(!c.start_with_windows);
        let file = root.join("config/native-general.json");
        std::fs::write(&file, "{broken").unwrap();
        assert!(Config::load(&root).is_err());
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{broken");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn hidden_host_emits_real_widget_actions_and_releases_surfaces() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        let root =
            std::env::temp_dir().join(format!("lumen-general-adapter-{}", std::process::id()));
        unsafe {
            let glass = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(glass.clone());
            let mut host = Host::create(std::ptr::null_mut(), &root, glass, true).unwrap();
            let registry = crate::widget_packages::Registry::discover(&crate::model::root());
            host.set_packages(registry.manifests().to_vec());
            host.set_visibility(registry.ids().into_iter().map(|id| (id, true)).collect());
            let (width, height, pixels) = host.ui.render_for_test();
            assert!(pixels.chunks_exact(4).any(|p| p[3] > 200));
            crate::settings_ui::snapshot_check("general", width, height, &pixels);
            if let Some(path) = std::env::var_os("LUMEN_MANAGER_PREVIEW") {
                let mut rgba = pixels.clone();
                for pixel in rgba.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                    if pixel[3] > 0 {
                        for c in 0..3 {
                            pixel[c] = (pixel[c] as u32 * 255 / pixel[3] as u32).min(255) as u8;
                        }
                    }
                }
                image::save_buffer(
                    path,
                    &rgba,
                    width as u32,
                    height as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            assert!(host.apply_changes(vec![Change {
                id: 22,
                value: Value::Choice("work".into()),
            }]).is_empty());
            assert_eq!(host.apply_changes(vec![Change { id: 23, value: Value::Action }]),
                vec![Action::ApplyLayout(crate::layouts::Layout::Work)]);
            assert!(host.apply_changes(vec![Change { id: 24, value: Value::Action }]).is_empty());
            host.set_layout_undo(true);
            assert_eq!(host.apply_changes(vec![Change { id: 24, value: Value::Action }]),
                vec![Action::UndoLayout]);

            let changes = registry
                .manifests()
                .iter()
                .enumerate()
                .map(|(i, _)| Change {
                    id: 1001 + i as u32 * 3,
                    value: Value::Action,
                })
                .collect();
            assert_eq!(
                host.apply_changes(changes),
                registry
                    .ids()
                    .into_iter()
                    .map(Action::Settings)
                    .collect::<Vec<_>>()
            );
            let toggles = registry
                .ids()
                .into_iter()
                .enumerate()
                .map(|(i, _)| Change {
                    id: 1000 + i as u32 * 3,
                    value: Value::Bool(i % 2 == 0),
                })
                .collect();
            let expected = registry
                .ids()
                .into_iter()
                .enumerate()
                .map(|(i, id)| {
                    if i % 2 == 0 {
                        Action::Show(id)
                    } else {
                        Action::Hide(id)
                    }
                })
                .collect::<Vec<_>>();
            assert_eq!(host.apply_changes(toggles), expected);
            let pins = registry
                .ids()
                .into_iter()
                .enumerate()
                .skip(1)
                .map(|(i, _)| Change {
                    id: 1002 + i as u32 * 3,
                    value: Value::Bool(i % 2 == 1),
                })
                .collect();
            let expected_pins = registry
                .ids()
                .into_iter()
                .enumerate()
                .skip(1)
                .map(|(i, id)| Action::Pin(id, i % 2 == 1))
                .collect::<Vec<_>>();
            assert_eq!(host.apply_changes(pins), expected_pins);
            let actions = host.apply_changes(vec![
                Change {
                    id: 1,
                    value: Value::Number(35.),
                },
                Change {
                    id: 2,
                    value: Value::Bool(true),
                },
                Change {
                    id: 3,
                    value: Value::Bool(false),
                },
                Change {
                    id: 4,
                    value: Value::Action,
                },
                Change {
                    id: 5,
                    value: Value::Action,
                },
            ]);
            assert_eq!(actions, Vec::<Action>::new());
            assert!(!crate::fusion::enabled());
            host.hide();
            drop(host);
            crate::fusion::shutdown();
        }
        assert!(!root.join("config/native-general.json").exists());
    }
}
