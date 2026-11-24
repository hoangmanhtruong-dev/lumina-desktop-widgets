//! Clock schema/adaptor for the single shared App Dock settings implementation.
use super::*;
use crate::settings_ui::{Change, Choice, Row, Value};
pub(super) const SETTINGS_CHANGED: u32 = WM_APP + 185;
const FROST: u32 = 1;
const TINT: u32 = 2;
const STRENGTH: u32 = 3;
const BLUR: u32 = 4;
const OPACITY: u32 = 5;
const PALETTE: u32 = 6;
const THEME: u32 = 10;
const ZONE: u32 = 11;
const HOUR12: u32 = 12;
const SECONDS: u32 = 13;
const FLOAT: u32 = 14;
const MOTION: u32 = 20;
const ANIMATION_MODE: u32 = 21;
impl State {
    pub(super) fn surface_color(&self) -> u32 {
        if self.config.palette == "theme" {
            face::color(&self.config.theme)
        } else {
            crate::surface::color(&self.config.palette, self.glass.borrow().wallpaper_accent())
        }
    }
    fn palette_choices(&self) -> Vec<Choice> {
        let mut choices = vec![Choice::new(
            "theme",
            crate::locale::tr("Theme material", "Chất liệu theo mẫu"),
            Some(face::color(&self.config.theme)),
        )];
        choices.extend(crate::settings_ui::palette_choices());
        for item in &mut choices {
            if item.key == crate::accent::THEME {
                item.color = Some(self.glass.borrow().wallpaper_accent());
            }
        }
        choices
    }
    pub(super) fn settings_rows(&self) -> Vec<Row> {
        let c = &self.config;
        let mut rows = vec![
            Row::section(crate::locale::tr("Appearance", "Giao diện")),
            Row::slider(OPACITY, crate::locale::tr("Opacity", "Độ đậm nền"), c.opacity, 0., 100., "%"),
            Row::choices(
                PALETTE,
                crate::locale::tr("Palette", "Bảng màu"),
                &c.palette,
                self.palette_choices(),
            ),
            // The palette is laid over the frost at Glass tint strength, so the
            // two sit together.
            Row::slider(TINT, crate::locale::tr("Glass tint", "Sắc kính"), c.tint, 0., 100., "%"),
            Row::slider(STRENGTH, crate::locale::tr("Frost strength", "Độ mờ kính"), c.frost_strength, 0., 100., "%"),
            Row::templates(
                THEME,
                crate::locale::tr("Clock template", "Mẫu đồng hồ"),
                &c.theme,
                THEMES
                    .iter()
                    .filter(|(key, _)| crate::store_pro::face_available(key))
                    .map(|(key, name)| {
                        let label = if crate::store_pro::pro_face(key) {
                            format!("{name} · Pro")
                        } else {
                            (*name).to_owned()
                        };
                        Choice::new(*key, label, Some(face::color(key)))
                    })
                    .collect(),
                crate::widget_templates::Preview::Clock,
            ),
            Row::toggle(
                HOUR12,
                crate::locale::tr("12-hour time", "Định dạng 12 giờ"),
                crate::locale::tr("Show AM or PM alongside the time", "Hiện SA/CH bên cạnh giờ"),
                c.hour12,
            ),
            Row::toggle(
                SECONDS,
                crate::locale::tr("Show seconds", "Hiện giây"),
                crate::locale::tr("Update seconds and the companion dial", "Cập nhật giây và mặt số phụ"),
                c.show_seconds,
            ),
            Row::section(crate::locale::tr("Window", "Cửa sổ")),
        ];
        if c.theme == "sunset" {
            let at = rows.len() - 2;
            rows.splice(
                at..at,
                [
                    Row::section(crate::locale::tr("Afterglow motion", "Chuyển động Afterglow")),
                    Row::toggle(
                        MOTION,
                        crate::locale::tr("Dynamic animation", "Hoạt ảnh động"),
                        crate::locale::tr("Gentle sun rays, stars and a sun-to-moon transition", "Tia nắng nhẹ, sao và chuyển cảnh mặt trời sang mặt trăng"),
                        c.dynamic_animation,
                    ),
                    Row::choices(
                        ANIMATION_MODE,
                        crate::locale::tr("Sun and moon", "Mặt trời và mặt trăng"),
                        &c.animation_mode,
                        vec![
                            Choice::new("clock", crate::locale::tr("Follow clock time", "Theo giờ thực"), None),
                            Choice::new("loop", crate::locale::tr("Decorative loop", "Vòng lặp trang trí"), None),
                        ],
                    ),
                ],
            );
        }
        rows
    }
    pub(super) unsafe fn open_settings(&mut self) {
        if self.settings.is_none() {
            match crate::settings_ui::Host::create(
                self.hwnd,
                if self.secondary { crate::locale::tr("Clock 2 settings", "Cài đặt Đồng hồ 2") } else { crate::locale::tr("Clock settings", "Cài đặt Đồng hồ") },
                crate::locale::tr("Changes here apply only to Clock.", "Thay đổi ở đây chỉ áp dụng cho Đồng hồ."),
                self.glass.clone(),
                self.settings_rows(),
                SETTINGS_CHANGED,
            ) {
                Ok(host) => self.settings = Some(host),
                Err(e) => {
                    self.error = e;
                    eprintln!("native-clock-settings: {}", self.error);
                    return;
                }
            }
        }
        let color = self.surface_color();
        let light = crate::accent::light(color);
        let rows = self.settings_rows();
        if let Some(host) = &mut self.settings {
            host.set_rows(rows);
            host.set_surface(color, light);
            host.show();
        }
    }
    pub(super) fn sync_settings(&mut self) {
        let rows = self.settings_rows();
        let color = self.surface_color();
        if let Some(host) = &mut self.settings {
            host.set_rows(rows);
            host.set_surface(color, crate::accent::light(color));
        }
    }
    pub(super) unsafe fn settings_changed(&mut self) {
        let changes = self
            .settings
            .as_mut()
            .map(|h| h.take_changes())
            .unwrap_or_default();
        if changes.is_empty() {
            return;
        }
        let mut changed = false;
        let mut mode = false;
        let mut backdrop_changed = false;
        let mut structural = false;
        for change in changes {
            let window_mode = change.id == FLOAT;
            let is_opacity = change.id == OPACITY;
            let is_slider = matches!(change.id, TINT | STRENGTH | BLUR | OPACITY);
            if self.apply_setting(change) {
                changed = true;
                mode |= window_mode;
                backdrop_changed |= !is_opacity;
                structural |= !is_slider;
            }
        }
        if changed {
            if backdrop_changed {
                self.key.clear();
            }
            self.arm();
            SetTimer(self.hwnd, 99, 180, None);
            if mode {
                crate::window::apply_window_mode(self.hwnd, self.config.floating, self.inspect);
            }
            if structural {
                self.sync_settings();
            }
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    pub(super) fn apply_setting(&mut self, change: Change) -> bool {
        match (change.id, change.value) {
            (MOTION, Value::Bool(v)) => self.config.dynamic_animation = v,
            (ANIMATION_MODE, Value::Choice(v)) if ["clock", "loop"].contains(&v.as_str()) => {
                self.config.animation_mode = v
            }
            (FROST, Value::Bool(v)) => self.config.frosted_glass = v,
            (HOUR12, Value::Bool(v)) => self.config.hour12 = v,
            (SECONDS, Value::Bool(v)) => self.config.show_seconds = v,
            (FLOAT, Value::Bool(v)) => self.config.floating = v,
            (id, Value::Number(v)) if v.is_finite() => {
                let slot = match id {
                    TINT => &mut self.config.tint,
                    STRENGTH => &mut self.config.frost_strength,
                    BLUR => &mut self.config.blur,
                    OPACITY => &mut self.config.opacity,
                    _ => return false,
                };
                *slot = v.clamp(0., if id == BLUR { 80. } else { 100. });
            }
            (THEME, Value::Choice(v)) if crate::store_pro::face_available(&v) && THEMES.iter().any(|t| t.0 == v) => self.config.theme = v,
            (ZONE, Value::Choice(v)) => match zone(&v) {
                Ok(z) => {
                    self.location_label = model::location_label(&v);
                    self.config.time_zone = v;
                    self.zone = z
                }
                Err(e) => {
                    self.error = e;
                    return false;
                }
            },
            (PALETTE, Value::Choice(v)) if v == "theme" || crate::surface::valid(&v) => {
                self.config.palette = if v == "theme" {
                    v
                } else {
                    crate::surface::normalize(&v).unwrap_or(v)
                }
            }
            _ => return false,
        }
        true
    }
}
