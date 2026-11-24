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
        let mut rows = if crate::license::is_msix_package() {
            vec![
                Row::section(crate::locale::tr("Audio Source", "Nguồn âm thanh")),
                Row::note(crate::locale::tr("Uses active Windows media sessions. Start playback in a compatible player.", "Dùng phiên phát nhạc đang hoạt động của Windows. Hãy bắt đầu phát trong một trình phát tương thích.")),
            ]
        } else {
            vec![
                    Row::section(crate::locale::tr("Audio Source", "Nguồn âm thanh")),
                    Row::choices(205, crate::locale::tr("Playback source", "Nguồn phát"), &self.config.source, vec![
                        Choice::new("auto", crate::locale::tr("Auto detect", "Tự nhận diện"), None),
                        Choice::new("smtc", "Universal Media / Spotify", None),
                        Choice::new("ytmusic", "YouTube Music", None),
                    ]),
                    Row::note(crate::locale::tr("Auto detects active playback from Spotify, VLC, Windows Media, or YouTube Music.", "Tự nhận diện nội dung đang phát từ Spotify, VLC, Windows Media hoặc YouTube Music.")),
                    Row::section(crate::locale::tr("Account", "Tài khoản")),
                    Row::accent_button(204, if self.playback.signed_in { crate::locale::tr("Sign out of YouTube Music", "Đăng xuất YouTube Music") } else { crate::locale::tr("Sign in to YouTube Music", "Đăng nhập YouTube Music") }, 0x0000ff),
                    Row::note(if self.playback.signed_in { crate::locale::tr("Sign out clears the session only in Music's dedicated browser profile.", "Đăng xuất chỉ xoá phiên trong hồ sơ trình duyệt riêng của Nhạc.") } else { crate::locale::tr("Sign in in the browser, close it, then press Play to reconnect.", "Đăng nhập trong trình duyệt, đóng nó, rồi nhấn Phát để kết nối lại.") }),
            ]
        };
        rows.extend([
            Row::section(crate::locale::tr("Background", "Nền")),
            Row::slider(102, crate::locale::tr("Glass tint", "Sắc kính"), self.config.tint, 0., 100., "%"),
            Row::slider(103, crate::locale::tr("Frost strength", "Độ mờ kính"), self.config.frost_strength, 0., 100., "%"),
            Row::slider(105, crate::locale::tr("Background opacity", "Độ đậm nền"), self.config.opacity, 0., 100., "%"),
            Row::choices(106, crate::locale::tr("Surface palette", "Bảng màu bề mặt"), &self.config.palette, crate::settings_ui::palette_choices()),
            Row::section(crate::locale::tr("Layout", "Bố cục")),
            Row::templates(201, crate::locale::tr("Music design", "Thiết kế Nhạc"), &self.config.design, vec![
                Choice::new("coverflow", "Coverflow", None),
                Choice::new("compact", crate::locale::tr("Compact", "Thu gọn"), None),
                Choice::new("turntable", crate::locale::tr("Turntable", "Mâm đĩa"), None),
                Choice::new("orbit", crate::locale::tr("Orbit", "Quỹ đạo"), None),
                Choice::new("disc", crate::locale::tr("Disc", "Đĩa"), None),
            ],
                crate::widget_templates::Preview::Music,
            ),

            Row::note(crate::locale::tr("Themes scale down in place before switching to the pocket player. Minimum size: 168 × 104 DIP. ", "Các giao diện tự thu nhỏ trước khi chuyển sang trình phát mini. Kích thước tối thiểu: 168 × 104 DIP.")),
        ]);
        rows
    }
    pub(super) unsafe fn ensure_settings(&mut self) -> bool {
        let rows = self.settings_rows();
        if self.settings.is_none() {
            match SettingsHost::create(
                self.hwnd,
                crate::locale::tr("Music settings", "Cài đặt Nhạc"),
                crate::locale::tr("Changes here apply only to Music.", "Thay đổi ở đây chỉ áp dụng cho Nhạc."),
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
            (204, Value::Action) => {
                self.send(serde_json::json!({"action": if self.playback.signed_in { "signout" } else { "signin" }}));
                return false;
            }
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
                self.config.design = value
            }
            (205, Value::Choice(value)) if !crate::license::is_msix_package() && model::SOURCES.contains(&value.as_str()) => {
                self.config.source = value;
                self.apply_source_switch();
            }
            (202, Value::Bool(value)) => {
                self.config.queue = value;
                self.queue_offset = 0;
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
            // Coalesce disk writes and wallpaper decoding while dragging sliders.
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
    pub(super) fn sync_settings(&mut self) {
        if self.settings.is_some() {
            let rows = self.settings_rows();
            self.settings.as_mut().unwrap().set_rows(rows);
        }
    }
}
