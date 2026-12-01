//! Music schema and callbacks for the shared Dock settings window/control kit.
use super::*;
use crate::settings_ui::{Change, Choice, Host as SettingsHost, Row, Value};

pub const NOTIFY: u32 = WM_APP + 83;
pub const FLUSH_TIMER: usize = 92;

impl State {
    pub(super) fn surface_color(&self) -> u32 {
        crate::surface::color(&self.config.palette, self.glass.borrow().wallpaper_accent())
    }
    pub(super) fn settings_rows(&self) -> Vec<Row> {
        let mut rows = vec![
            Row::section("YouTube Music"),
            Row::choices(
                206,
                crate::locale::tr("Open YouTube Music in", "Mở YouTube Music bằng"),
                &self.config.browser,
                vec![
                    Choice::new("auto", crate::locale::tr("Automatic", "Tự chọn"), None),
                    Choice::new("coccoc", "Cốc Cốc", None),
                    Choice::new("chrome", "Chrome", None),
                    Choice::new("edge", "Edge", None),
                ],
            ),
            Row::note(crate::locale::tr(
                "Controls any active YouTube Music, browser or media player session instantly via Windows SMTC. Scroll on the widget to adjust that player's volume.",
                "Điều khiển tức thì mọi tab YouTube Music, trình duyệt hoặc trình phát nhạc qua Windows SMTC. Lăn con lăn chuột trên widget để chỉnh âm lượng riêng của nguồn đang phát.",
            )),
        ];
        rows.extend([
            Row::section(crate::locale::tr("Background", "Nền")),
            Row::slider(
                102,
                crate::locale::tr("Glass tint", "Sắc kính"),
                self.config.tint,
                0.,
                100.,
                "%",
            ),
            Row::slider(
                103,
                crate::locale::tr("Frost strength", "Độ mờ kính"),
                self.config.frost_strength,
                0.,
                100.,
                "%",
            ),
            Row::slider(
                105,
                crate::locale::tr("Background opacity", "Độ đậm nền"),
                self.config.opacity,
                0.,
                100.,
                "%",
            ),
            Row::choices(
                106,
                crate::locale::tr("Surface palette", "Bảng màu bề mặt"),
                &self.config.palette,
                crate::settings_ui::palette_choices(),
            ),
            Row::section(crate::locale::tr("Layout", "Bố cục")),
            Row::templates(
                201,
                crate::locale::tr("Music design", "Thiết kế Nhạc"),
                &self.config.design,
                vec![
                    Choice::new("standard", crate::locale::tr("Standard", "Tiêu chuẩn"), None),
                    Choice::new("compact", crate::locale::tr("Mini Pill", "Thanh gọn"), None),
                    Choice::new("studio", crate::locale::tr("Studio Glow", "Thẻ Studio"), None),
                    Choice::new("turntable", crate::locale::tr("Vinyl Turntable", "Mâm đĩa"), None),
                    Choice::new("coverflow", "Coverflow", None),
                    Choice::new("orbit", crate::locale::tr("Orbit", "Quỹ đạo"), None),
                    Choice::new("disc", crate::locale::tr("Disc", "Đĩa CD"), None),
                ],
                crate::widget_templates::Preview::Music,
            ),
            Row::note(crate::locale::tr(
                "Automatically adapts into Mini Pill when shrunk vertically. Minimum size: 168 × 96 DIP.",
                "Tự chuyển sang Thanh gọn khi thu thấp chiều cao. Kích thước tối thiểu: 168 × 96 DIP.",
            )),
        ]);
        rows
    }
    pub(super) unsafe fn ensure_settings(&mut self) -> bool {
        let rows = self.settings_rows();
        if self.settings.is_none() {
            match SettingsHost::create(
                self.hwnd,
                crate::locale::tr("YouTube Music settings", "Cài đặt YouTube Music"),
                crate::locale::tr(
                    "Changes here apply only to YouTube Music.",
                    "Thay đổi ở đây chỉ áp dụng cho YouTube Music.",
                ),
                self.glass.clone(),
                rows,
                NOTIFY,
            ) {
                Ok(host) => self.settings = Some(host),
                Err(error) => {
                    self.error = error;
                    InvalidateRect(self.hwnd, null(), 0);
                    return false;
                }
            }
        } else {
            self.settings.as_mut().unwrap().set_rows(rows);
        }
        let color = self.surface_color();
        if let Some(host) = &mut self.settings {
            host.set_surface(color, crate::accent::light(color));
        }
        true
    }
    pub(super) unsafe fn open_settings(&mut self) {
        if self.ensure_settings() {
            self.settings.as_mut().unwrap().show();
        }
    }
    pub(super) fn apply_setting(&mut self, change: Change) -> bool {
        match (change.id, change.value) {
            (101, Value::Bool(value)) => {
                self.config.frosted_glass = value;
                self.local_glass = None;
            }
            (102, Value::Number(value)) if value.is_finite() => {
                self.config.tint = value.clamp(0., 100.)
            }
            (103, Value::Number(value)) if value.is_finite() => {
                self.config.frost_strength = value.clamp(0., 100.)
            }
            (104, Value::Number(value)) if value.is_finite() => {
                self.config.blur = value.clamp(0., 40.);
                self.local_glass = None;
                self.blur_dirty = false;
                self.background = None;
                self.overlay = None;
                self.settings_dirty = true;
                return true;
            }
            (105, Value::Number(value)) if value.is_finite() => {
                self.config.opacity = value.clamp(0., 100.);
                self.settings_dirty = true;
                return true;
            }
            (106, Value::Choice(value)) if crate::surface::valid(&value) => {
                self.config.palette = crate::surface::normalize(&value).unwrap_or(value)
            }
            (201, Value::Choice(value)) if model::DESIGNS.contains(&value.as_str()) => {
                if !crate::store_pro::template_available(
                    crate::widget_templates::Preview::Music,
                    &value,
                ) {
                    return false;
                }
                self.config.design = value;
                self.sync_animation_timers();
            }
            (206, Value::Choice(value)) if youtube::BROWSERS.contains(&value.as_str()) => {
                self.config.browser = value;
            }
            (203, Value::Bool(value)) => {
                self.config.floating = value;
                unsafe {
                    PostMessageW(self.hwnd, WM_APP + 82, 0, 0);
                }
            }
            _ => return false,
        }
        self.background = None;
        self.overlay = None;
        self.settings_dirty = true;
        true
    }
    pub(super) unsafe fn settings_changed(&mut self) {
        let changes = self
            .settings
            .as_mut()
            .map(|host| host.take_changes())
            .unwrap_or_default();
        let changed = changes.into_iter().fold(false, |changed, change| {
            self.apply_setting(change) || changed
        });
        if changed {
            SetTimer(self.hwnd, FLUSH_TIMER, 180, None);
            let color = self.surface_color();
            if let Some(host) = &mut self.settings {
                host.set_surface(color, crate::accent::light(color));
            }
            if IsWindowVisible(self.hwnd) != 0 {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }
    pub(super) unsafe fn flush_settings(&mut self) {
        KillTimer(self.hwnd, FLUSH_TIMER);
        if self.blur_dirty {
            self.local_glass = None;
            self.blur_dirty = false;
            self.background = None;
        }
        if self.settings_dirty {
            self.save();
            self.settings_dirty = false;
        }
        if IsWindowVisible(self.hwnd) != 0 {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
}
