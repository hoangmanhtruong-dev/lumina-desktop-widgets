mod forecast;
mod location;
mod place;
mod provider;
pub(crate) mod model;
pub(crate) mod package;

use crate::{
    compositor::{Buffer, WindowShadow},
    glass::Glass,
    model::wide,
    render::{self, Canvas},
};
use forecast::{Forecast, Status};
use model::{Config, WeatherIcon};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::*,
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
        WindowsAndMessaging::*,
    },
};

const TIMER_REFRESH: usize = 1;
const WALLPAPER_READY: u32 = WM_APP + 66;
const CONTENT_WIDTH: f32 = 255.;
const CONTENT_BOTTOM: f32 = 210.;
const TIMER_SAVE_SETTINGS: usize = 99;
const SETTINGS_CHANGED: u32 = WM_APP + 69;
/// Wait before asking OpenStreetMap again about a point it could not name.
const PLACE_RETRY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

pub struct Host {
    state: Box<RefCell<State>>,
    /// Window handle, readable while State is borrowed: the dock may ask for it
    /// from a message that arrives during this widget's own paint/show.
    hwnd: HWND,
}

struct State {
    hwnd: HWND,
    root: PathBuf,
    config: Config,
    glass: Rc<RefCell<Glass>>,
    dpi: f32,
    inspect: bool,
    moving: bool,
    resizing: bool,
    frame: Option<Buffer>,
    background: Option<Buffer>,
    key: String,
    shadow: Option<WindowShadow>,
    ink: u32,
    muted: u32,
    forecast: Forecast,
    status: Status,
    save_failed: bool,
    last_vi: bool,
    location_apartment: Option<location::Apartment>,
    smoke: bool,
    settings: Option<crate::settings_ui::Host>,
    pressed_header: Option<crate::settings_ui::HeaderAction>,
    /// Automatic name of the "my location" point (point, Vietnamese?, name). Memory only.
    place: Option<(location::Point, bool, String)>,
    place_request: Option<(location::Point, bool, std::sync::mpsc::Receiver<Result<String, ()>>)>,
    /// Last failed lookup; retried after `PLACE_RETRY`.
    place_failed: Option<(location::Point, bool, std::time::Instant)>,
}

pub fn should_open(root: &Path) -> bool {
    Config::load(root).map(|c| c.open).unwrap_or(false)
}

impl Host {
    pub unsafe fn create(
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        inspect: bool,
        smoke: bool,
    ) -> Result<Self, String> {
        let config = Config::load(root)?;
        let class = wide("LumenNativeWeatherWindow");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(std::io::Error::last_os_error().to_string());
        }

        let dpi = GetDpiForSystem() as f32 / 96.;
        let size = std::array::from_fn::<_, 2, _>(|i| {
            (config.size[i].max(crate::geometry::WIDGET_MIN[i]) as f32 * dpi).round() as i32
        });
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0);
        let pos = config.position.unwrap_or([work.right - size[0] - 32, work.top + 300]);

        let bounds = RECT {
            left: pos[0],
            top: pos[1],
            right: pos[0] + size[0],
            bottom: pos[1] + size[1],
        };
        let monitor = MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let x = bounds.left.clamp(info.rcWork.left, (info.rcWork.right - size[0]).max(info.rcWork.left));
        let y = bounds.top.clamp(info.rcWork.top, (info.rcWork.bottom - size[1]).max(info.rcWork.top));

        let mut state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            root: root.to_path_buf(),
            config,
            glass: glass.clone(),
            dpi,
            inspect,
            moving: false,
            resizing: false,
            frame: None,
            background: None,
            key: String::new(),
            shadow: None,
            ink: 0xffffff,
            muted: 0xa0a0a0,
            forecast: Forecast::default(),
            status: Status::Choose,
            save_failed: false,
            last_vi: crate::locale::vietnamese(),
            location_apartment: None,
            smoke,
            settings: None,
            pressed_header: None,
            place: None,
            place_request: None,
            place_failed: None,
        }));

        let ex_style = crate::gpu::window_ex_style()
            | if inspect {
                WS_EX_APPWINDOW
            } else {
                WS_EX_TOOLWINDOW
            };

        let hwnd = CreateWindowExW(
            ex_style,
            class.as_ptr(),
            wide("Lumina Desktop Widgets · Weather").as_ptr(),
            WS_POPUP,
            x,
            y,
            size[0],
            size[1],
            null_mut(),
            null_mut(),
            instance,
            &mut *state as *mut _ as _,
        );

        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }

        SetWindowTextW(hwnd, wide("Lumina Desktop Widgets · Weather").as_ptr());
        {
            let mut s = state.borrow_mut();
            s.hwnd = hwnd;
            s.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
            if !smoke {
                s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
            }
        }

        let hwnd = state.borrow().hwnd;
        Ok(Self { state, hwnd })
    }

    pub unsafe fn show(&mut self) {
        let hwnd = self.hwnd;
        {
            let mut s = self.state.borrow_mut();
            s.config.open = true;
            if s.forecast.point.is_none() && s.status == Status::Choose {
                s.select_city();
            }
            s.poll_forecast();
            if s.shadow.is_none() {
                s.shadow = WindowShadow::new(hwnd);
            }
            s.save();
        }
        SetTimer(hwnd, TIMER_REFRESH, 1000, None);
        ShowWindow(
            hwnd,
            if self.state.borrow().inspect {
                SW_SHOW
            } else {
                SW_SHOWNOACTIVATE
            },
        );
        InvalidateRect(hwnd, null(), 0);
    }

    pub unsafe fn hide(&mut self) {
        let hwnd = self.hwnd;
        ShowWindow(hwnd, SW_HIDE);
        let mut s = self.state.borrow_mut();
        if !s.settings_visible() {
            KillTimer(hwnd, TIMER_REFRESH);
        }
        s.config.open = false;
        s.shadow = None;
        s.save();
    }

    pub unsafe fn is_visible(&self) -> bool {
        IsWindowVisible(self.hwnd) != 0
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub unsafe fn apply_common(&mut self, opacity: Option<f32>, floating: Option<bool>) {
        let mut s = self.state.borrow_mut();
        if let Some(op) = opacity {
            s.config.opacity = op;
        }
        if let Some(fl) = floating {
            s.config.floating = fl;
        }
        s.save();
        InvalidateRect(s.hwnd, null(), 0);
    }

    pub unsafe fn refresh(&mut self) {
        let mut s = self.state.borrow_mut();
        s.glass.borrow_mut().refresh();
        s.key.clear();
        if IsWindowVisible(s.hwnd) != 0 {
            InvalidateRect(s.hwnd, null(), 0);
        }
    }

    pub unsafe fn show_settings(&mut self) {
        self.state.borrow_mut().open_settings();
    }
}

impl State {
    fn poll_forecast(&mut self) -> bool {
        let vi = self.tr(false, true);
        let status_before = self.status;
        let language_changed = self.last_vi != vi;
        self.last_vi = vi;
        let forecast_changed = !self.smoke && self.forecast.poll(&mut self.status);
        let place_changed = self.poll_place();
        if language_changed || status_before != self.status || place_changed {
            self.sync_settings();
        }
        language_changed || forecast_changed || place_changed
    }

    /// Starts or collects the OpenStreetMap lookup naming the "my location"
    /// point. Only while using device location without a custom name, once per
    /// point and language. Returns whether the shown name changed.
    fn poll_place(&mut self) -> bool {
        let mut changed = false;
        if let Some((point, vi, rx)) = &self.place_request {
            match rx.try_recv() {
                Ok(Ok(name)) => {
                    self.place = Some((*point, *vi, name));
                    self.place_request = None;
                    changed = true;
                }
                Ok(Err(())) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.place_failed = Some((*point, *vi, std::time::Instant::now()));
                    self.place_request = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            }
        }
        if self.smoke || !self.config.city.is_empty() || !self.config.place_name.is_empty() {
            return changed;
        }
        let Some(point) = self.forecast.point else {
            return changed;
        };
        let vi = self.tr(false, true);
        let known = self.place.as_ref().is_some_and(|(p, v, _)| *p == point && *v == vi);
        let failed = self
            .place_failed
            .is_some_and(|(p, v, at)| p == point && v == vi && at.elapsed() < PLACE_RETRY);
        if !known && !failed {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(place::lookup(point, vi));
            });
            self.place_request = Some((point, vi, rx));
        }
        changed
    }

    /// Place shown on the widget, and whether it came from OpenStreetMap
    /// (which then needs attribution).
    fn place_label(&self) -> (String, bool) {
        if let Some((_, en, vi, _)) = location::CITIES.iter().find(|(id, ..)| *id == self.config.city) {
            return (self.tr(*en, *vi).to_owned(), false);
        }
        if !self.config.place_name.is_empty() {
            return (self.config.place_name.clone(), false);
        }
        let vi = self.tr(false, true);
        match &self.place {
            Some((point, v, name)) if Some(*point) == self.forecast.point && *v == vi => (name.clone(), true),
            _ => (self.tr("My location", "Vị trí của tôi").to_owned(), false),
        }
    }

    fn settings_visible(&self) -> bool {
        self.settings.as_ref().is_some_and(|settings| settings.is_visible())
    }

    fn status_message(&self) -> &'static str {
        match self.status {
            Status::Choose => self.tr("Choose a city or use your location.", "Chọn thành phố hoặc dùng vị trí của bạn."),
            Status::Locating => self.tr("Checking Windows location…", "Đang xác định vị trí Windows…"),
            Status::Permission => self.tr("Windows did not grant location access. Check the location settings below or choose a city.", "Windows chưa cấp quyền vị trí. Hãy kiểm tra cài đặt vị trí bên dưới hoặc chọn thành phố."),
            Status::LocationUnavailable => self.tr("Windows could not determine your location. Try again or choose a city.", "Windows chưa xác định được vị trí. Hãy thử lại hoặc chọn thành phố."),
            Status::Unsupported => self.tr("Weather isn’t available in your area yet.", "Widget Thời tiết chưa hỗ trợ khu vực của bạn."),
            Status::Offline => self.tr("Forecast unavailable. Check your connection.", "Chưa tải được dự báo. Hãy kiểm tra kết nối."),
            Status::Loading => self.tr("Location selected. Loading forecast…", "Đã chọn vị trí. Đang tải dự báo…"),
            Status::Ready if self.config.city.is_empty() => self.tr("Using your location for the forecast.", "Đang dùng vị trí của bạn để dự báo."),
            Status::Ready => self.tr("Forecast ready.", "Dự báo đã sẵn sàng."),
        }
    }

    fn sync_settings(&mut self) {
        let rows = self.settings_rows();
        let title = self.tr("Weather settings", "Cài đặt Thời tiết");
        let subtitle = self.tr("Forecast and appearance", "Dự báo và giao diện");
        if let Some(settings) = &mut self.settings {
            settings.set_titles(title, subtitle);
            settings.set_rows(rows);
        }
    }

    fn tr<T>(&self, en: T, vi: T) -> T {
        let vietnamese = match self.config.language.as_str() {
            "vi" => true,
            "en" => false,
            _ => crate::locale::vietnamese(),
        };
        if vietnamese { vi } else { en }
    }

    fn select_city(&mut self) {
        self.forecast.location = None;
        self.forecast.point = location::CITIES.iter()
            .find(|(id, _, _, _)| *id == self.config.city)
            .map(|(_, _, _, point)| *point);
        self.status = Status::Choose;
    }

    fn use_location(&mut self) {
        if self.status == Status::Locating {
            return;
        }
        self.forecast.point = None;
        self.forecast.location = None;
        self.config.city.clear();
        if self.smoke {
            return;
        }
        if self.location_apartment.is_none() {
            self.location_apartment = location::Apartment::new();
        }
        self.status = Status::Permission;
        if self.location_apartment.is_some() {
            if let Ok(request) = location::LocationRequest::start() {
                self.forecast.location = Some(request);
                self.status = Status::Locating;
            }
        }
    }

    fn settings_rows(&self) -> Vec<crate::settings_ui::Row> {
        use crate::settings_ui::{Choice, Row};
        let mut cities = vec![Choice::new("", self.tr("No city selected", "Chưa chọn thành phố"), None)];
        cities.extend(location::CITIES.iter().map(|(id, en, vi, _)| Choice::new(*id, self.tr(*en, *vi), None)));
        let mut rows = vec![
            Row::choices(10, self.tr("Language", "Ngôn ngữ"), &self.config.language, vec![
                Choice::new("auto", self.tr("Follow app language", "Theo ngôn ngữ ứng dụng"), None),
                Choice::new("en", "English", None),
                Choice::new("vi", "Tiếng Việt", None),
            ]),
            Row::choices(11, self.tr("City", "Thành phố"), &self.config.city, cities),
            Row::button(12, if self.status == Status::Locating {
                self.tr("Checking location…", "Đang xác định vị trí…")
            } else {
                self.tr("Use my location", "Dùng vị trí của tôi")
            }),
            Row::highlight_note(self.status_message(), if matches!(
                self.status, Status::Permission | Status::LocationUnavailable | Status::Unsupported | Status::Offline
            ) { 0xca8c35 } else { 0x6a8cdb }),
            Row::note(self.tr(
                "Approximate coordinates go to MET Norway for forecasts and to OpenStreetMap to name your location.",
                "Tọa độ gần đúng được gửi đến MET Norway để lấy dự báo và đến OpenStreetMap để đặt tên vị trí.",
            )),
            Row::button(13, self.tr("Windows location settings", "Cài đặt vị trí Windows")),
            Row::toggle(14, self.tr("Fahrenheit", "Độ Fahrenheit"), self.tr("Otherwise show Celsius", "Nếu tắt, dùng độ Celsius"), self.config.use_fahrenheit),
        ];
        if self.config.city.is_empty() {
            // Right after "Use my location": naming applies to that position only.
            let mut naming = vec![Row::button(
                15,
                self.tr("Rename location…", "Đặt tên vị trí…"),
            )];
            if self.config.place_name.is_empty() {
                if let Some((_, _, name)) = &self.place {
                    naming.push(Row::note(format!(
                        "{}: {name} · © OpenStreetMap contributors",
                        self.tr("Automatic name", "Tên tự động"),
                    )));
                }
            } else {
                naming.push(Row::button(
                    16,
                    self.tr("Use automatic name", "Dùng tên tự động"),
                ));
            }
            let at = rows
                .iter()
                .position(|row| matches!(row, Row::Button { id: 12, .. }))
                .map_or(rows.len(), |i| i + 1);
            rows.splice(at..at, naming);
        }
        if self.save_failed {
            rows.push(Row::highlight_note(
                self.tr("Weather settings could not be saved.", "Không lưu được cài đặt Thời tiết."),
                0xca8c35,
            ));
        }
        let mut appearance = crate::settings_ui::appearance_rows(
            self.config.opacity,
            &self.config.palette,
            self.config.template,
            crate::widget_templates::Preview::Weather,
            self.tr("Forecast strip", "Dải dự báo"),
        );
        for row in &mut appearance {
            match row {
                Row::Slider { id: 1, label, .. } => *label = self.tr("Opacity", "Độ trong suốt").into(),
                Row::Choices { id: 2, label, .. } => *label = self.tr("Palette", "Bảng màu").into(),
                Row::Choices { id: 3, label, options, .. } => {
                    *label = self.tr("Weather template", "Mẫu Thời tiết").into();
                    for item in options {
                        if item.key == "standard" {
                            item.label = self.tr("Standard", "Tiêu chuẩn").into();
                        } else if item.key == "compact" {
                            item.label = self.tr("Compact", "Thu gọn").into();
                        }
                    }
                }
                _ => {}
            }
        }
        rows.extend(appearance);
        rows
    }

    unsafe fn open_settings(&mut self) {
        SetTimer(self.hwnd, TIMER_REFRESH, 1000, None);
        let rows = self.settings_rows();
        if let Some(settings) = &mut self.settings {
            settings.set_rows(rows);
            settings.show();
            return;
        }
        match crate::settings_ui::Host::create(
            self.hwnd,
            self.tr("Weather settings", "Cài đặt Thời tiết"),
            self.tr("Forecast and appearance", "Dự báo và giao diện"),
            self.glass.clone(),
            rows,
            SETTINGS_CHANGED,
        ) {
            Ok(mut settings) => {
                settings.show();
                self.settings = Some(settings);
            }
            Err(error) => crate::logger::error("weather", error),
        }
    }

    unsafe fn apply_settings(&mut self) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        let changes = settings.take_changes();
        let settings_hwnd = settings.hwnd();
        if changes.is_empty() {
            return;
        }
        let mut backdrop_changed = false;
        let mut sync = false;
        use crate::settings_ui::Value;
        for change in changes {
            match (change.id, &change.value) {
                (10, Value::Choice(value)) if ["en", "vi", "auto"].contains(&value.as_str()) => {
                    self.config.language = value.clone();
                    sync = true;
                    continue;
                }
                (11, Value::Choice(value)) => {
                    self.config.city = value.clone();
                    self.select_city();
                    sync = true;
                    continue;
                }
                (12, Value::Action) => {
                    self.use_location();
                    sync = true;
                    continue;
                }
                (13, Value::Action) => {
                    windows_sys::Win32::UI::Shell::ShellExecuteW(
                        self.hwnd, wide("open").as_ptr(), wide("ms-settings:privacy-location").as_ptr(),
                        null(), null(), SW_SHOWNORMAL,
                    );
                    continue;
                }
                (14, Value::Bool(value)) => {
                    self.config.use_fahrenheit = *value;
                    continue;
                }
                (15, Value::Action) => {
                    let initial = self.place_label().0;
                    let title = self.tr("Name this location", "Đặt tên cho vị trí này");
                    if let Some(name) = crate::text_prompt::choose(settings_hwnd, title, &initial) {
                        // Empty input returns to the automatic name.
                        self.config.place_name = name.trim().chars().take(40).collect();
                        sync = true;
                    }
                    continue;
                }
                (16, Value::Action) => {
                    self.config.place_name.clear();
                    sync = true;
                    continue;
                }
                _ => {}
            }
            backdrop_changed |= crate::settings_ui::apply_appearance(
                change,
                &mut self.config.opacity,
                &mut self.config.palette,
                &mut self.config.template,
            );
        }
        if backdrop_changed {
            self.key.clear();
        }
        if sync {
            self.sync_settings();
        }
        if IsWindowVisible(self.hwnd) != 0 || self.settings_visible() {
            self.poll_forecast();
        }
        SetTimer(self.hwnd, TIMER_SAVE_SETTINGS, 180, None);
        InvalidateRect(self.hwnd, null(), 0);
    }

    fn dimensions(&self) -> (f32, f32) {
        unsafe {
            let mut r = zeroed();
            GetClientRect(self.hwnd, &mut r);
            (r.right as f32 / self.dpi, r.bottom as f32 / self.dpi)
        }
    }

    fn surface_color(&self) -> u32 {
        crate::surface::color(&self.config.palette, self.glass.borrow().wallpaper_accent())
    }

    unsafe fn draw_frost(&self, dc: HDC, width: i32, height: i32) {
        self.glass.borrow().draw_blended(
            dc,
            self.hwnd,
            width,
            height,
            (self.config.frost_strength * 2.55).round() as u8,
        );
    }

    fn background_key(&self) -> String {
        let (w, h) = self.dimensions();
        format!(
            "{}:{}:{}:{}:{:.1}:{:.1}",
            self.config.palette,
            w as i32,
            h as i32,
            crate::glass::frosted_glass(),
            self.config.blur,
            self.config.tint
        )
    }

    unsafe fn paint(&mut self) {
        let mut r = zeroed();
        GetClientRect(self.hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }
        crate::fusion::prepare(self.hwnd, 28.);
        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.matches_geometry(r.right, r.bottom, self.dpi, 28.))
            .or_else(|| Buffer::new(r.right, r.bottom, self.dpi, 28.))
        else {
            return;
        };

        let (w, h) = self.dimensions();
        let fused = crate::fusion::fused(self.hwnd);
        let pane = if fused { [0., 0., w, h] } else { [4., 4., w - 4., h - 4.] };
        let radius = if fused { 0. } else { 28. };
        let key = self.background_key();
        let reusable = self
            .background
            .as_ref()
            .is_some_and(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi);

        if !reusable || key != self.key {
            let brush = CreateSolidBrush(self.surface_color());
            FillRect(frame.dc, &r, brush);
            DeleteObject(brush);

            if crate::glass::frosted_glass() && self.glass.borrow().available() {
                self.draw_frost(frame.dc, r.right, r.bottom);
            }

            let light = crate::accent::light(self.surface_color());
            let tint = self.config.tint;
            {
                let c = Canvas::new(frame.dc, self.dpi);
                if !crate::surface::managed(&self.config.palette) {
                    c.round(
                        pane,
                        radius,
                        self.surface_color(),
                        (tint * 2.55).round() as u8,
                        false,
                        false,
                    );
                }
                crate::surface::paint(&c, pane, &self.config.palette, tint / 100.);
                c.coating(pane, radius);
                c.draw_pane_overlay(
                    [r.right as u32, r.bottom as u32],
                    self.dpi,
                    tint / 100.,
                    light,
                    [0., 0., w, h],
                );
                c.widget_corner_reflection_for(self.hwnd, pane, radius, light);
            }
            frame.bevel_for(self.hwnd);
            let l = crate::contrast::sample(frame.dc, self.dpi, [20., 20., w - 20., h - 20.]);
            (self.ink, self.muted) = crate::contrast::inks(l, None);

            let Some(bg) = self
                .background
                .take()
                .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
                .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
            else {
                return;
            };
            bg.copy_from(frame.dc);
            self.background = Some(bg);
            self.key = key;
        } else {
            frame.copy_from(self.background.as_ref().unwrap().dc);
        }

        let _batch = render::AlphaBatch::new(frame.dc, self.dpi);
        frame.background_alpha_for(self.hwnd, (self.config.opacity * 2.55).round() as u8);

        // Content
        {
            let scale = self.content_scale(w, h);
            let c = Canvas::new(frame.dc, self.dpi);
            if scale < 1. {
                c.transform_about([0., crate::geometry::WIDGET_CONTENT_TOP], scale, 0.);
            }
            self.paint_content(&c, w / scale);
        }
        {
            crate::settings_ui::draw_widget_header(
                frame.dc,
                self.hwnd,
                self.dpi,
                w,
                self.tr("Weather", "Thời tiết"),
                self.ink,
                None,
                self.pressed_header,
            );
        }

        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    fn content_scale(&self, w: f32, h: f32) -> f32 {
        self.config
            .template
            .scale(crate::geometry::widget_content_scale(w, h, CONTENT_WIDTH, CONTENT_BOTTOM))
    }

    fn temperature_hit(&self, x: f32, y: f32) -> bool {
        let (w, h) = self.dimensions();
        let scale = self.content_scale(w, h);
        let top = crate::geometry::WIDGET_CONTENT_TOP;
        self.forecast.report().is_some()
            && (66. ..=150.).contains(&(x / scale))
            && (46. ..=84.).contains(&(top + (y - top) / scale))
    }

    fn paint_content(&self, c: &Canvas, w: f32) {
        let left = 20.;
        let right = w - 20.;

        let Some(report) = self.forecast.report() else {
            c.text(self.status_message(), [left, 52., right, 130.], 14., true, self.ink, 0);
            if self.status == Status::Unsupported {
                c.text(self.tr("Supported: Vietnam and the United Kingdom", "Hỗ trợ Việt Nam và Vương quốc Anh"), [left, 125., right, 155.], 10., false, self.muted, 0);
            }
            return;
        };

        let icon_x = left;
        let icon_y = 48.;
        self.draw_weather_icon(c, report.icon, icon_x, icon_y, 36.);

        let temp_disp = if self.config.use_fahrenheit {
            format!("{:.0}°F", report.temp_c * 1.8 + 32.)
        } else {
            format!("{:.0}°C", report.temp_c)
        };
        c.text(&temp_disp, [left + 46., icon_y - 2., left + 130., icon_y + 36.], 26., true, self.ink, 0);

        let (place, _) = self.place_label();
        let condition = match report.icon {
            WeatherIcon::Sun => self.tr("Clear", "Trời quang"),
            WeatherIcon::SunCloud => self.tr("Partly cloudy", "Mây rải rác"),
            WeatherIcon::Cloud => self.tr("Cloudy", "Nhiều mây"),
            WeatherIcon::Rain => self.tr("Rain", "Mưa"),
            WeatherIcon::Snow => self.tr("Snow", "Tuyết"),
            WeatherIcon::Thunder => self.tr("Thunder", "Dông"),
        };
        let loc_cond = format!("{place} · {condition}");
        c.text(&loc_cond, [left, icon_y + 40., right, icon_y + 56.], 12., true, self.ink, 0);

        // Stats pill
        let stat_str = format!("{}: {}%   {}: {:.0} km/h", self.tr("Humidity", "Độ ẩm"), report.humidity, self.tr("Wind", "Gió"), report.wind_kmh);
        c.text(&stat_str, [left, icon_y + 58., right, icon_y + 74.], 10., false, self.muted, 0);

        // 2. 3-Day Forecast Cards
        let forecast_y = icon_y + 82.;
        let card_w = (right - left - 12.) / 3.0;
        let strip = self.config.template == crate::settings_ui::WidgetTemplate::Dashboard;
        if strip {
            c.round([left, forecast_y, right, forecast_y + 60.], 12., 0x172332, 160, false, false);
        }
        for (i, day) in report.forecast.iter().enumerate() {
            let cx = left + i as f32 * (card_w + 6.);
            let card_rect = [cx, forecast_y, cx + card_w, forecast_y + 60.];
            if !strip {
                c.round(card_rect, 10., 0x000000, 30, false, false);
            } else if i > 0 {
                c.line(&[(cx - 3., forecast_y + 8.), (cx - 3., forecast_y + 52.)], self.muted, 130, 1.);
            }

            // Day label
            c.text(day.day_name.get(5..).unwrap_or(&day.day_name), [cx, forecast_y + 4., cx + card_w, forecast_y + 18.], 10., true, self.ink, 1);

            // Mini weather icon
            self.draw_weather_icon(c, day.icon, cx + card_w * 0.5 - 9., forecast_y + 20., 18.);

            // High / Low temp
            let temp = |celsius: i32| if self.config.use_fahrenheit {
                (celsius as f32 * 1.8 + 32.).round() as i32
            } else { celsius };
            let temp_str = format!("{}° / {}°", temp(day.temp_high), temp(day.temp_low));
            c.text(&temp_str, [cx, forecast_y + 42., cx + card_w, forecast_y + 56.], 10., false, self.muted, 1);
        }
        let source = if self.status == Status::Offline {
            self.tr("MET Norway · Last forecast (offline)", "MET Norway · Dự báo gần nhất (ngoại tuyến)")
        } else if self.place_label().1 {
            // OpenStreetMap data (ODbL) needs visible attribution.
            "MET Norway · CC BY 4.0 · © OpenStreetMap"
        } else {
            self.tr("Forecast by MET Norway · CC BY 4.0", "Dự báo từ MET Norway · CC BY 4.0")
        };
        c.text(source, [left, 192., right, 209.], 9., false, self.muted, 0);
    }

    fn draw_weather_icon(&self, c: &Canvas, icon: WeatherIcon, x: f32, y: f32, size: f32) {
        match icon {
            WeatherIcon::Sun => {
                c.round([x, y, x + size, y + size], size * 0.5, 0xfbbf24, 255, false, false);
            }
            WeatherIcon::SunCloud => {
                // Sun behind
                let sun_size = size * 0.65;
                c.round([x + size * 0.35, y, x + size * 0.35 + sun_size, y + sun_size], sun_size * 0.5, 0xfbbf24, 240, false, false);
                // Cloud in front
                let cy = y + size * 0.35;
                let ch = size * 0.65;
                c.round([x, cy, x + size * 0.85, cy + ch], ch * 0.45, 0xf1f5f9, 230, false, false);
            }
            WeatherIcon::Cloud => {
                c.round([x, y + size * 0.2, x + size, y + size * 0.9], size * 0.35, 0x94a3b8, 220, false, false);
            }
            WeatherIcon::Rain => {
                c.round([x, y + size * 0.1, x + size, y + size * 0.7], size * 0.3, 0x64748b, 220, false, false);
                let drop_pts1 = [(x + size * 0.3, y + size * 0.75), (x + size * 0.25, y + size * 0.95)];
                let drop_pts2 = [(x + size * 0.65, y + size * 0.75), (x + size * 0.6, y + size * 0.95)];
                c.line(&drop_pts1, 0x38bdf8, 200, 1.5);
                c.line(&drop_pts2, 0x38bdf8, 200, 1.5);
            }
            WeatherIcon::Thunder => {
                c.round([x, y + size * 0.1, x + size, y + size * 0.7], size * 0.3, 0x475569, 230, false, false);
                let bolt = [(x + size * 0.55, y + size * 0.65), (x + size * 0.4, y + size * 0.82), (x + size * 0.48, y + size * 0.98)];
                c.line(&bolt, 0xfacc15, 255, 2.0);
            }
            WeatherIcon::Snow => {
                c.round([x, y + size * 0.1, x + size, y + size * 0.7], size * 0.3, 0x94a3b8, 210, false, false);
                c.round([x + size * 0.3, y + size * 0.8, x + size * 0.4, y + size * 0.9], size * 0.05, 0xe2e8f0, 240, false, false);
                c.round([x + size * 0.6, y + size * 0.8, x + size * 0.7, y + size * 0.9], size * 0.05, 0xe2e8f0, 240, false, false);
            }
        }
    }

    fn save(&mut self) {
        let result = self.config.save(&self.root);
        if let Err(error) = &result {
            crate::logger::error("weather", format!("Could not save settings: {error}"));
        }
        if self.save_failed != result.is_err() {
            self.save_failed = result.is_err();
            if self.settings_visible() {
                self.sync_settings();
            }
        }
    }

    fn hit_header(&self, x: f32, y: f32) -> Option<crate::settings_ui::HeaderAction> {
        let (w, _) = self.dimensions();
        for (action, r) in crate::settings_ui::widget_header_hits(w) {
            if x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3] {
                return Some(action);
            }
        }
        None
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<State>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Ok(mut s_guard) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let s = &mut *s_guard;

    match msg {
        WM_NCDESTROY => {
            drop(s_guard);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_PAINT => {
            let mut ps = zeroed();
            BeginPaint(hwnd, &mut ps);
            if IsWindowVisible(hwnd) != 0 {
                s.paint();
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_TIMER if wp == TIMER_SAVE_SETTINGS => {
            KillTimer(hwnd, TIMER_SAVE_SETTINGS);
            s.save();
            0
        }
        SETTINGS_CHANGED => {
            s.apply_settings();
            0
        }
        WM_TIMER if wp == TIMER_REFRESH => {
            if IsWindowVisible(hwnd) != 0 || s.settings_visible() {
                if s.poll_forecast() {
                    InvalidateRect(hwnd, null(), 0);
                }
            } else {
                KillTimer(hwnd, TIMER_REFRESH);
            }
            0
        }
        m if m == WALLPAPER_READY => {
            if s.glass.borrow_mut().finish_async() {
                s.key.clear();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            s.key.clear();
            s.glass.borrow_mut().refresh();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_NCHITTEST => {
            let p = POINT {
                x: lp as i16 as i32,
                y: (lp >> 16) as i16 as i32,
            };
            let mut client_pt = p;
            ScreenToClient(hwnd, &mut client_pt);
            let (w, h) = s.dimensions();
            let cx = client_pt.x as f32 / s.dpi;
            let cy = client_pt.y as f32 / s.dpi;

            if crate::compositor::distance(cx, cy, w, h, 28., 4.) > 0. {
                return HTTRANSPARENT as isize;
            }
            if s.hit_header(cx, cy).is_some() {
                return HTCLIENT as isize;
            }
            // Check unit toggle click zone (left + 46 .. left + 130, 48 .. 84)
            if s.temperature_hit(cx, cy) {
                return HTCLIENT as isize;
            }
            let edge = crate::geometry::widget_edge(cx, cy, w, h);
            if edge != HTCLIENT {
                edge as isize
            } else {
                HTCAPTION as isize
            }
        }
        WM_LBUTTONDOWN => {
            let x = ((lp as i32) & 0xffff) as f32 / s.dpi;
            let y = (((lp as i32) >> 16) & 0xffff) as f32 / s.dpi;
            if let Some(action) = s.hit_header(x, y) {
                s.pressed_header = Some(action);
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
            } else if s.temperature_hit(x, y) {
                // Toggle Celsius / Fahrenheit
                s.config.use_fahrenheit = !s.config.use_fahrenheit;
                s.save();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            if let Some(action) = s.pressed_header.take() {
                ReleaseCapture();
                InvalidateRect(hwnd, null(), 0);
                let x = ((lp as i32) & 0xffff) as f32 / s.dpi;
                let y = (((lp as i32) >> 16) & 0xffff) as f32 / s.dpi;
                if s.hit_header(x, y) == Some(action) {
                    match action {
                        crate::settings_ui::HeaderAction::Settings => s.open_settings(),
                        crate::settings_ui::HeaderAction::Hide => {
                            if !s.settings_visible() {
                                KillTimer(hwnd, TIMER_REFRESH);
                            }
                            ShowWindow(hwnd, SW_HIDE);
                            s.config.open = false;
                            s.shadow = None;
                            s.save();
                        }
                    }
                }
            }
            0
        }
        WM_GETMINMAXINFO => {
            let limits = &mut *(lp as *mut MINMAXINFO);
            limits.ptMinTrackSize = POINT {
                x: (crate::geometry::WIDGET_MIN[0] as f32 * s.dpi).ceil() as i32,
                y: (crate::geometry::WIDGET_MIN[1] as f32 * s.dpi).ceil() as i32,
            };
            0
        }
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_ENTERSIZEMOVE => {
            crate::widget_interaction::enter_size_move(&mut s.moving);
            0
        }
        WM_EXITSIZEMOVE | crate::layouts::SAVE_POSITION => {
            if msg == WM_EXITSIZEMOVE {
                crate::widget_interaction::exit_size_move(hwnd, &mut s.moving, &mut s.resizing);
            }
            let mut r = zeroed();
            GetWindowRect(hwnd, &mut r);
            s.config.position = Some([r.left, r.top]);
            let (w, h) = s.dimensions();
            s.config.size = [w.round() as i32, h.round() as i32];
            s.save();
            s.key.clear();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_WINDOWPOSCHANGED => {
            crate::widget_interaction::on_window_pos_changed(
                &*(lp as *const WINDOWPOS),
                s.resizing,
                &mut s.shadow,
                GetDpiForWindow(hwnd) as f32 / 96.,
            );
            drop(s_guard);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DPICHANGED => {
            s.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
            s.key.clear();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        _ => {
            // Default caption handling runs a nested move/resize message loop.
            drop(s_guard);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}
