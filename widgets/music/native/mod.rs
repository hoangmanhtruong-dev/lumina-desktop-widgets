//! Native YouTube Music / Media Studio widget.
//! - Zero-polling event-driven Windows SMTC (`PostMessageW` wakeup, 0% idle CPU).
//! - Background art decode & vibrant dominant colour extraction (Ambient Glow).
//! - Per-app CoreAudio volume & mute via `controls::mixer::Client` (+ scroll wheel HUD).
//! - Inline Quick Search for `music.youtube.com` & 1-click Source Switcher Pill.
mod chrome;
mod icons;
mod model;
pub(crate) mod package;
mod session;
mod settings;
pub(crate) mod smtc;
mod view;
mod wave;
mod youtube;

use crate::{
    compositor::{Buffer, WindowShadow},
    controls::mixer::{self, AppAudio},
    desktop_mode::popup::{open_glass_menu, PopupItem, POPUP_RESULT_MSG},
    glass::Glass,
    model::wide,
    render::{self, Canvas, Image},
};
use model::{Config, Playback};
use std::{
    cell::RefCell,
    collections::HashMap,
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    rc::Rc,
    time::{Duration, Instant},
};
use view::{Action, Button};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        LibraryLoader::GetModuleHandleW,
        Memory::{GlobalLock, GlobalUnlock},
    },
    UI::{
        Controls::WM_MOUSELEAVE,
        HiDpi::*,
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

const APPLY_MODE: u32 = WM_APP + 82;
const SMTC_CHANGED: u32 = WM_APP + 84;
const TIMER_TIMELINE: usize = 91;
const TIMER_VOLUME_HUD: usize = 96;
const SOURCE_POPUP_CTX: isize = 0x4D55_5343;

struct State {
    hwnd: HWND,
    root: PathBuf,
    config: Config,
    glass: Rc<RefCell<Glass>>,
    smtc: Option<smtc::SmtcClient>,
    mixer: Option<mixer::Client>,
    app_audios: Vec<AppAudio>,
    playback: Playback,
    sessions: Vec<smtc::SessionEntry>,
    active_session_id: String,
    pinned_session_id: Option<String>,
    can_shuffle: bool,
    shuffle_active: Option<bool>,
    can_repeat: bool,
    repeat_mode: smtc::RepeatMode,
    last_cover: Option<String>,
    art_accent: Option<u32>,
    session_signature: String,
    media_icons: icons::Icons,
    received: Instant,
    last_seek: Option<Instant>,
    // Turntable 120Hz spin
    spin_angle: f32,
    spin_updated: Instant,
    spin_active: bool,
    // Fast-strip audio wave
    wave: wave::Wave,
    meter: Option<wave::Meter>,
    wave_active: bool,
    wave_band: Option<[f32; 4]>,
    wave_base: Option<Buffer>,
    frame_queued: bool,
    // Volume state (per-app CoreAudio or master fallback)
    volume_pct: f32,
    volume_muted: bool,
    volume_hud_until: Option<Instant>,
    // Inline Quick Search state
    search_open: bool,
    search_query: String,
    // Caches
    images: HashMap<String, Image>,
    rounded_art: RefCell<HashMap<String, Image>>,
    art_files: HashMap<String, String>,
    buttons: Vec<Button>,
    seek_track: Option<[f32; 4]>,
    volume_track: Option<[f32; 4]>,
    control_plates: Vec<([f32; 4], f32)>,
    hover: Option<Action>,
    pressed: Option<Action>,
    frost: Option<Image>,
    background: Option<Buffer>,
    frame: Option<Buffer>,
    overlay: Option<Image>,
    shadow: Option<WindowShadow>,
    dpi: f32,
    ink: u32,
    muted: u32,
    light: bool,
    settings: Option<crate::settings_ui::Host>,
    local_glass: Option<Glass>,
    settings_dirty: bool,
    blur_dirty: bool,
    moving: bool,
    resizing: bool,
    error: String,
    smoke: bool,
    inspect: bool,
    revision: u64,
    fusion_revision: u64,
    window_origin: [i32; 2],
    was_low_power_moving: bool,
}

impl State {
    fn save(&mut self) {
        if let Err(error) = self.config.save(&self.root) {
            self.error = error;
        }
    }

    pub(super) fn live_position(&self) -> f64 {
        let base = if self.playback.playing && self.pressed != Some(Action::Seek) {
            self.playback.position + self.received.elapsed().as_secs_f64()
        } else {
            self.playback.position
        };
        if self.playback.duration > 0. {
            base.clamp(0., self.playback.duration)
        } else {
            base.max(0.)
        }
    }

    /// Resolves the `controls::mixer` app key matching the currently playing media source.
    fn matching_audio_app(&self) -> Option<&AppAudio> {
        if self.app_audios.is_empty() {
            return None;
        }
        let src_lower = self.playback.source.to_ascii_lowercase();
        let id_lower = self.active_session_id.to_ascii_lowercase();
        let needle = if src_lower.contains("cốc cốc") || id_lower.contains("coccoc") {
            "coccoc"
        } else if src_lower.contains("chrome") || id_lower.contains("chrome") {
            "chrome"
        } else if src_lower.contains("edge") || id_lower.contains("msedge") {
            "msedge"
        } else if src_lower.contains("firefox") || id_lower.contains("firefox") {
            "firefox"
        } else if src_lower.contains("spotify") || id_lower.contains("spotify") {
            "spotify"
        } else if src_lower.contains("vlc") || id_lower.contains("vlc") {
            "vlc"
        } else {
            ""
        };
        if !needle.is_empty() {
            if let Some(app) = self
                .app_audios
                .iter()
                .find(|a| a.key.contains(needle) || a.name.to_ascii_lowercase().contains(needle))
            {
                return Some(app);
            }
        }
        // Fallback: whichever app is actively producing audio right now.
        self.app_audios.iter().find(|a| a.active).or_else(|| self.app_audios.first())
    }

    fn sync_volume_from_mixer(&mut self) {
        if let Some(app) = self.matching_audio_app().cloned() {
            self.volume_pct = app.volume.clamp(0., 100.);
            self.volume_muted = app.muted;
        }
    }

    fn apply_volume(&mut self, pct: f32, show_hud: bool) {
        let clamped = pct.clamp(0., 100.);
        self.volume_pct = clamped;
        if clamped > 0.5 {
            self.volume_muted = false;
        }
        if let Some(app) = self.matching_audio_app().cloned() {
            if let Some(mixer) = &self.mixer {
                mixer.set_volume(&app.key, clamped);
                if clamped > 0.5 && app.muted {
                    mixer.set_mute(&app.key, false);
                }
            }
        }
        if show_hud {
            self.volume_hud_until = Some(Instant::now() + Duration::from_millis(1200));
            unsafe {
                SetTimer(self.hwnd, TIMER_VOLUME_HUD, 1250, None);
            }
        }
    }

    fn toggle_mute(&mut self) {
        self.volume_muted = !self.volume_muted;
        if let Some(app) = self.matching_audio_app().cloned() {
            if let Some(mixer) = &self.mixer {
                mixer.set_mute(&app.key, self.volume_muted);
            }
        }
        self.volume_hud_until = Some(Instant::now() + Duration::from_millis(1200));
        unsafe {
            SetTimer(self.hwnd, TIMER_VOLUME_HUD, 1250, None);
        }
    }

    /// Drains event-driven SMTC updates (zero polling!).
    fn drain_smtc(&mut self) -> bool {
        let mut latest = None;
        if let Some(client) = &self.smtc {
            while let Ok(state) = client.updates.try_recv() {
                latest = Some(state);
            }
        }
        let Some(state) = latest else {
            return false;
        };
        self.accept_smtc(&state);
        true
    }

    fn drain_mixer(&mut self) -> bool {
        let mut latest = None;
        if let Some(mixer) = &self.mixer {
            while let Ok(apps) = mixer.rx.try_recv() {
                latest = Some(apps);
            }
        }
        let Some(apps) = latest else {
            return false;
        };
        self.app_audios = apps;
        if self.pressed != Some(Action::Volume) {
            self.sync_volume_from_mixer();
        }
        true
    }

    fn accept_smtc(&mut self, state: &smtc::SmtcState) {
        self.sessions = state.sessions.clone();
        self.active_session_id = state.session_id.clone();
        self.can_shuffle = state.can_shuffle;
        self.shuffle_active = state.shuffle;
        self.can_repeat = state.can_repeat;
        self.repeat_mode = state.repeat_mode;

        // Ignore transient empty browser placeholder between YouTube tracks.
        let placeholder = state.has_session
            && state.artist.is_empty()
            && !self.playback.title.is_empty()
            && (state.title.is_empty()
                || state.title.eq_ignore_ascii_case(&state.source_app)
                || state.title.ends_with("Audio"));
        if placeholder {
            return;
        }

        // Upload pre-decoded art & dominant accent colour directly from background worker!
        if let (Some(url), Some(decoded)) = (&state.art_url, &state.art_decoded) {
            self.art_accent = Some(decoded.accent_rgb);
            if !self.images.contains_key(url) {
                if let Some(img) =
                    Image::from_rgba(decoded.width, decoded.height, decoded.rgba.clone())
                {
                    if self.images.len() >= 12 {
                        self.images.clear();
                        self.rounded_art.borrow_mut().clear();
                    }
                    self.images.insert(url.clone(), img);
                }
            }
            self.last_cover = Some(url.clone());
        }
        if let (Some(url), Some(file)) = (&state.art_url, &state.art_file) {
            self.art_files.insert(url.clone(), file.clone());
        }

        let video_id = if !state.title.is_empty() {
            format!("smtc:{}:{}", state.source_app, state.title)
        } else {
            String::new()
        };
        let next = Playback {
            video_id,
            available: state.has_session && state.available,
            playing: state.has_session && state.playing,
            title: state.title.clone(),
            artist: state.artist.clone(),
            album: state.album.clone(),
            art: state.art_url.clone(),
            position: state.position,
            duration: state.duration,
            can_next: state.can_next,
            can_previous: state.can_previous,
            can_seek: state.can_seek,
            source: state.source_app.clone(),
            ..Playback::default()
        };
        self.accept_playback(next);
        self.sync_volume_from_mixer();
        self.remember_view();
        self.sync_animation_timers();
    }

    /// Restores cached cover art once on cold start or show (never during playback ticks).
    fn restore_art(&mut self) {
        let Some(url) = self
            .playback
            .art
            .clone()
            .or_else(|| self.last_cover.clone())
        else {
            return;
        };
        if self.images.contains_key(&url) {
            self.last_cover = Some(url);
            return;
        }
        let Some(file) = self.art_files.get(&url).cloned() else {
            return;
        };
        if !session::valid_file(&file) {
            return;
        }
        let path = self.root.join("config/native-music-player/art").join(file);
        if let Ok(bytes) = std::fs::read(&path) {
            if let Some(decoded) = smtc::decode_art_and_accent(&url, &bytes) {
                self.art_accent = Some(decoded.accent_rgb);
                if let Some(img) =
                    Image::from_rgba(decoded.width, decoded.height, decoded.rgba.clone())
                {
                    self.images.insert(url.clone(), img);
                    self.last_cover = Some(url);
                }
            }
        }
    }

    /// Adaptive timer management: 0 timers when paused/hidden (0% idle CPU),
    /// 1Hz timeline tick when playing, 33ms fast-strip wave, 120Hz VSync only for Turntable.
    fn sync_animation_timers(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        let visible = unsafe { IsWindowVisible(self.hwnd) != 0 };
        let playing = visible && self.playback.available && self.playback.playing;

        unsafe {
            if playing {
                SetTimer(self.hwnd, TIMER_TIMELINE, 1000, None);
            } else {
                KillTimer(self.hwnd, TIMER_TIMELINE);
            }
        }

        // 120Hz Vinyl Turntable & Orbit spin
        let want_spin = playing
            && matches!(self.config.design.as_str(), "turntable" | "orbit")
            && !self.moving;
        if want_spin != self.spin_active {
            self.spin_active = want_spin;
            if want_spin {
                self.spin_updated = Instant::now();
                unsafe { InvalidateRect(self.hwnd, null(), 0) };
            }
        }

        // Fast-strip audio wave in Studio Card mode
        let want_wave = playing && self.config.design == "studio" && !self.moving && !self.smoke;
        if want_wave != self.wave_active {
            self.wave_active = want_wave;
            if want_wave {
                let meter = self.meter.get_or_insert_with(wave::Meter::start);
                meter.set_active(true);
                unsafe { SetTimer(self.hwnd, wave::TIMER, wave::TICK_MS, None) };
            } else {
                unsafe { KillTimer(self.hwnd, wave::TIMER) };
                if let Some(meter) = &self.meter {
                    meter.set_active(false);
                }
                self.wave.clear();
                self.wave_base = None;
            }
        }

        if let Some(mixer) = &self.mixer {
            mixer.set_active(visible && !self.smoke);
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<Action> {
        if let Some(r) = self.seek_track {
            if view::contains(r, [x, y]) {
                return Some(Action::Seek);
            }
        }
        if let Some(r) = self.volume_track {
            if view::contains(r, [x, y]) {
                return Some(Action::Volume);
            }
        }
        self.buttons
            .iter()
            .rev()
            .find(|b| view::contains(b.rect, [x, y]))
            .map(|b| b.action.clone())
    }

    unsafe fn activate(&mut self, action: Action, x: f32) {
        match action {
            Action::Close => {
                self.config.open = false;
                self.save();
                self.remember_view();
                self.search_open = false;
                self.search_query.clear();
                KillTimer(self.hwnd, TIMER_TIMELINE);
                KillTimer(self.hwnd, wave::TIMER);
                KillTimer(self.hwnd, TIMER_VOLUME_HUD);
                self.spin_active = false;
                self.wave_active = false;
                self.wave_base = None;
                self.images.clear();
                self.rounded_art.borrow_mut().clear();
                self.media_icons.clear();
                if let Some(mixer) = &self.mixer {
                    mixer.set_active(false);
                }
                ShowWindow(self.hwnd, SW_HIDE);
            }
            Action::Settings => self.open_settings(),
            Action::Browse => youtube::open(&self.config.browser, &self.playback.source),
            Action::Search => {
                self.search_open = true;
                self.search_query.clear();
                SetForegroundWindow(self.hwnd);
                SetFocus(self.hwnd);
                InvalidateRect(self.hwnd, null(), 0);
            }
            Action::SearchClear => {
                self.search_open = false;
                self.search_query.clear();
                InvalidateRect(self.hwnd, null(), 0);
            }
            Action::SwitchSource => self.open_source_menu(),
            Action::Toggle => {
                if self.playback.available {
                    self.playback.position = self.live_position();
                    self.playback.playing = !self.playback.playing;
                    self.received = Instant::now();
                    if let Some(smtc) = &self.smtc {
                        smtc.send(smtc::SmtcCommand::Toggle);
                    }
                    self.sync_animation_timers();
                    InvalidateRect(self.hwnd, null(), 0);
                } else {
                    youtube::open(&self.config.browser, &self.playback.source);
                }
            }
            Action::Previous => {
                if let Some(smtc) = &self.smtc {
                    smtc.send(smtc::SmtcCommand::Previous);
                }
            }
            Action::Next => {
                if let Some(smtc) = &self.smtc {
                    smtc.send(smtc::SmtcCommand::Next);
                }
            }
            Action::Shuffle => {
                let next = !self.shuffle_active.unwrap_or(false);
                self.shuffle_active = Some(next);
                if let Some(smtc) = &self.smtc {
                    smtc.send(smtc::SmtcCommand::SetShuffle(next));
                }
                InvalidateRect(self.hwnd, null(), 0);
            }
            Action::Repeat => {
                self.repeat_mode = match self.repeat_mode {
                    smtc::RepeatMode::None => smtc::RepeatMode::List,
                    smtc::RepeatMode::List => smtc::RepeatMode::Track,
                    smtc::RepeatMode::Track => smtc::RepeatMode::None,
                };
                if let Some(smtc) = &self.smtc {
                    smtc.send(smtc::SmtcCommand::CycleRepeat);
                }
                InvalidateRect(self.hwnd, null(), 0);
            }
            Action::Mute => {
                self.toggle_mute();
                InvalidateRect(self.hwnd, null(), 0);
            }
            Action::Seek => {
                if let Some(r) = self.seek_track {
                    let frac = ((x - r[0]) / (r[2] - r[0]).max(1.)).clamp(0., 1.) as f64;
                    let seconds = frac * self.playback.duration;
                    self.playback.position = seconds;
                    self.received = Instant::now();
                    self.last_seek = Some(Instant::now());
                    if let Some(smtc) = &self.smtc {
                        smtc.send(smtc::SmtcCommand::Seek(seconds));
                    }
                    InvalidateRect(self.hwnd, null(), 0);
                }
            }
            Action::Volume => {
                if let Some(r) = self.volume_track {
                    let frac = ((x - r[0]) / (r[2] - r[0]).max(1.)).clamp(0., 1.);
                    self.apply_volume(frac * 100., true);
                    InvalidateRect(self.hwnd, null(), 0);
                }
            }
        }
    }

    unsafe fn open_source_menu(&mut self) {
        let mut items = Vec::new();
        let auto_checked = self.pinned_session_id.is_none();
        items.push(PopupItem::item(
            1,
            format!(
                "{}{}",
                if auto_checked { "✓ " } else { "   " },
                crate::locale::tr("Automatic (Active player)", "Tự động (Nguồn đang phát)")
            ),
        ));
        if !self.sessions.is_empty() {
            items.push(PopupItem::sep());
            for (idx, sess) in self.sessions.iter().enumerate() {
                let checked = self.pinned_session_id.as_deref() == Some(sess.id.as_str());
                let state_dot = if sess.playing { "▶ " } else { "" };
                let title_snip = if sess.title.is_empty() {
                    String::new()
                } else {
                    let s: String = sess.title.chars().take(24).collect();
                    format!(" — {s}")
                };
                items.push(PopupItem::item(
                    10 + idx as u32,
                    format!(
                        "{}{state_dot}{}{title_snip}",
                        if checked { "✓ " } else { "   " },
                        sess.app_name
                    ),
                ));
            }
        }
        items.push(PopupItem::sep());
        items.push(PopupItem::item(
            999,
            crate::locale::tr("Open YouTube Music ↗", "Mở YouTube Music ↗"),
        ));

        let mut wr: RECT = zeroed();
        GetWindowRect(self.hwnd, &mut wr);
        let anchor_x = wr.left + (14. * self.dpi).round() as i32;
        let anchor_y = wr.top + (38. * self.dpi).round() as i32;
        open_glass_menu(
            self.hwnd,
            SOURCE_POPUP_CTX,
            anchor_x,
            anchor_y,
            self.light,
            items,
        );
    }

    fn handle_source_menu_result(&mut self, choice: u32) {
        match choice {
            1 => {
                self.pinned_session_id = None;
                if let Some(smtc) = &self.smtc {
                    smtc.send(smtc::SmtcCommand::SelectSession(None));
                }
            }
            999 => youtube::open(&self.config.browser, &self.playback.source),
            id if id >= 10 => {
                let idx = (id - 10) as usize;
                if let Some(sess) = self.sessions.get(idx).cloned() {
                    self.pinned_session_id = Some(sess.id.clone());
                    if let Some(smtc) = &self.smtc {
                        smtc.send(smtc::SmtcCommand::SelectSession(Some(sess.id)));
                    }
                }
            }
            _ => {}
        }
    }

    unsafe fn read_clipboard_text() -> Option<String> {
        if OpenClipboard(null_mut()) == 0 {
            return None;
        }
        let mut out = None;
        let handle = GetClipboardData(13); // CF_UNICODETEXT
        if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while len < 256 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                let cleaned: String = s.chars().filter(|c| !c.is_control()).collect();
                if !cleaned.is_empty() {
                    out = Some(cleaned);
                }
                GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        out
    }

    fn wave_pixels(&self, band: [f32; 4]) -> [i32; 4] {
        [
            (band[0] * self.dpi).floor() as i32,
            (band[1] * self.dpi).floor() as i32,
            (band[2] * self.dpi).ceil() as i32,
            (band[3] * self.dpi).ceil() as i32,
        ]
    }

    unsafe fn draw_wave(&self, frame: &Buffer, band: [f32; 4]) {
        let batch = render::AlphaBatch::new(frame.dc, self.dpi);
        let c = Canvas::new(frame.dc, self.dpi);
        let accent = self.accent_color();
        for (rect, fade) in self.wave.bars(band) {
            let alpha = (fade * 215.).round().clamp(30., 230.) as u8;
            c.round(rect, 1.5, accent, alpha, false, false);
        }
        drop(batch);
    }

    unsafe fn present_wave(&mut self) -> bool {
        let (Some(band), Some(base), Some(mut frame)) =
            (self.wave_band, self.wave_base.as_ref(), self.frame.take())
        else {
            return false;
        };
        let [x0, y0, x1, y1] = self.wave_pixels(band);
        frame.copy_region_from(base, x0, y0, x1, y1);
        self.draw_wave(&frame, band);
        frame.upload(self.hwnd);
        self.frame = Some(frame);
        true
    }

    unsafe fn paint(&mut self) {
        let frame_started = Instant::now();
        let mut ps = zeroed();
        BeginPaint(self.hwnd, &mut ps);
        let mut r = zeroed();
        GetClientRect(self.hwnd, &mut r);
        let (w, h) = (r.right, r.bottom);
        if w <= 0 || h <= 0 {
            EndPaint(self.hwnd, &ps);
            return;
        }
        if self.spin_active {
            let dt = self.spin_updated.elapsed().as_secs_f32().min(0.1);
            self.spin_updated = Instant::now();
            // 33 1/3 RPM ≈ 3.49 rad/s
            self.spin_angle = (self.spin_angle + dt * 3.49) % std::f32::consts::TAU;
        }

        let revision = self.glass.borrow().revision();
        if revision != self.revision && !self.moving {
            self.revision = revision;
            self.background = None;
            self.overlay = None;
            if let Some(glass) = &mut self.local_glass {
                glass.refresh();
            }
        }
        crate::fusion::prepare(self.hwnd, 34.);
        let fusion_revision = crate::fusion::revision(self.hwnd);
        let mut fusion_changed = false;
        if fusion_revision != self.fusion_revision && !self.moving {
            self.fusion_revision = fusion_revision;
            fusion_changed = true;
        }
        let changed = self
            .frame
            .as_ref()
            .is_none_or(|b| !b.matches_geometry(w, h, self.dpi, 34.));
        if changed {
            self.frame = Buffer::new(w, h, self.dpi, 34.);
            self.background = None;
            if !self.moving {
                self.overlay = None;
            }
        }
        let Some(mut frame) = self.frame.take() else {
            EndPaint(self.hwnd, &ps);
            return;
        };
        let (width, height) = (w as f32 / self.dpi, h as f32 / self.dpi);
        let wr = crate::fusion::window_rect(self.hwnd);
        let low_moving = crate::motion::low_power() && crate::fusion::is_moving(self.hwnd);
        let move_backdrop_dirty = crate::glass::frosted_glass()
            && ([wr.left, wr.top] != self.window_origin || low_moving != self.was_low_power_moving);

        if self.background.is_none() || fusion_changed || move_backdrop_dirty {
            let reuse_frost = fusion_changed
                && !move_backdrop_dirty
                && !crate::glass::liquid_glass()
                && self.background.is_some()
                && self.frost.is_some();
            if let Some(mut bg) = self
                .background
                .take()
                .filter(|b| b.matches_geometry(w, h, self.dpi, 34.))
                .or_else(|| Buffer::new(w, h, self.dpi, 34.))
            {
                self.window_origin = [wr.left, wr.top];
                self.was_low_power_moving = low_moving;
                let brush = CreateSolidBrush(if crate::accent::light(self.surface_color()) {
                    0xf5f2f0
                } else {
                    0x231b16
                });
                FillRect(bg.dc, &r, brush);
                DeleteObject(brush);
                if !reuse_frost {
                    self.local_glass = None;
                    if crate::glass::frosted_glass() {
                        let strength = (self.config.frost_strength * 2.55).round() as u8;
                        self.glass
                            .borrow()
                            .draw_blended(bg.dc, self.hwnd, w, h, strength);
                    }
                    if !self.moving {
                        let mut pixels = bg.snapshot();
                        for pixel in pixels.chunks_exact_mut(4) {
                            pixel.swap(0, 2);
                            pixel[3] = 255;
                        }
                        self.frost = Image::from_rgba(w as u32, h as u32, pixels);
                    }
                } else if let Some(frost) = &self.frost {
                    Canvas::new(bg.dc, self.dpi).image(frost, [0., 0., width, height]);
                }
                self.chrome(&mut bg, [width, height]);
                render::flush(bg.dc);
                if !self.moving {
                    let bg_lum = crate::contrast::sample(
                        bg.dc,
                        self.dpi,
                        [20., 20., (width - 20.).max(24.), (height - 20.).max(24.)],
                    );
                    (self.ink, self.muted) = crate::contrast::inks(bg_lum, Some(self.ink));
                    self.light = crate::contrast::luminance(self.ink) < 0.5;
                }
                bg.bevel_for(self.hwnd);
                bg.background_alpha(255);
                self.background = Some(bg);
            }
        }
        if let Some(bg) = &self.background {
            frame.copy_from(bg.dc);
        }
        frame.background_alpha_for(self.hwnd, (self.config.opacity * 2.55) as u8);
        let batch = render::AlphaBatch::new(frame.dc, self.dpi);
        self.wave_band = None;
        self.content(frame.dc, width, height);
        drop(batch);

        if !self.moving {
            if let Some(bg) = &self.background {
                for (rect, radius) in &self.control_plates {
                    frame.retain_control_backing(bg, *rect, *radius, 1.);
                }
            }
        }
        if let Some(band) = self.wave_band {
            let [x0, y0, x1, y1] = self.wave_pixels(band);
            if let Some(mut base) = self
                .wave_base
                .take()
                .filter(|b| b.width == w && b.height == h)
                .or_else(|| Buffer::plain(w, h, self.dpi))
            {
                base.copy_region_from(&frame, x0, y0, x1, y1);
                self.wave_base = Some(base);
            }
            self.draw_wave(&frame, band);
        } else {
            self.wave_base = None;
        }
        frame.present_with_alpha(self.hwnd, true);
        crate::widget_interaction::sync_shadow(
            self.hwnd,
            self.moving,
            self.resizing,
            &mut self.shadow,
            self.dpi,
            (self.config.opacity * 2.55) as u8,
        );
        self.frame = Some(frame);
        EndPaint(self.hwnd, &ps);

        if IsWindowVisible(self.hwnd) != 0 && !self.moving && self.spin_active {
            crate::motion::pace_vsync(
                self.hwnd,
                frame_started,
                &mut self.frame_queued,
                crate::motion::VSYNC_FRAME,
            );
        }
    }
}

pub struct Host {
    state: Box<RefCell<State>>,
    hwnd: HWND,
}

impl Host {
    pub unsafe fn create(
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        inspect: bool,
        smoke: bool,
    ) -> Result<Self, String> {
        let config = Config::load(root)?;
        let instance = GetModuleHandleW(null());
        let class = wide("LumenNativeMusic");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..zeroed()
        };
        RegisterClassW(&wc);
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as _, 0);
        let dpi = GetDpiForSystem() as f32 / 96.;
        let width = (config.size[0] as f32 * dpi) as i32;
        let height = (config.size[1] as f32 * dpi) as i32;
        let p = config.position.unwrap_or([work.left + 80, work.top + 100]);
        let mut rect = RECT {
            left: p[0],
            top: p[1],
            right: p[0] + width,
            bottom: p[1] + height,
        };
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            rect.left = rect.left.clamp(
                info.rcWork.left,
                (info.rcWork.right - width).max(info.rcWork.left),
            );
            rect.top = rect.top.clamp(
                info.rcWork.top,
                (info.rcWork.bottom - height).max(info.rcWork.top),
            );
        }
        let previous = if smoke {
            None
        } else {
            session::Snapshot::load(root)
        };
        let (playback, art_files, last_cover) = previous
            .map(|s| (s.playback, s.art_files.into_iter().collect(), s.last_cover))
            .unwrap_or_default();

        let state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            root: root.into(),
            config,
            glass,
            smtc: if smoke {
                None
            } else {
                Some(smtc::SmtcClient::start(root))
            },
            mixer: if smoke {
                None
            } else {
                Some(mixer::Client::start())
            },
            app_audios: Vec::new(),
            playback,
            sessions: Vec::new(),
            active_session_id: String::new(),
            pinned_session_id: None,
            can_shuffle: false,
            shuffle_active: None,
            can_repeat: false,
            repeat_mode: smtc::RepeatMode::None,
            last_cover,
            art_accent: None,
            session_signature: String::new(),
            media_icons: icons::Icons::default(),
            received: Instant::now(),
            last_seek: None,
            spin_angle: 0.,
            spin_updated: Instant::now(),
            spin_active: false,
            wave: wave::Wave::default(),
            meter: None,
            wave_active: false,
            wave_band: None,
            wave_base: None,
            frame_queued: false,
            volume_pct: 100.,
            volume_muted: false,
            volume_hud_until: None,
            search_open: false,
            search_query: String::new(),
            images: HashMap::new(),
            rounded_art: RefCell::new(HashMap::new()),
            art_files,
            buttons: Vec::new(),
            seek_track: None,
            volume_track: None,
            control_plates: Vec::new(),
            hover: None,
            pressed: None,
            frost: None,
            background: None,
            frame: None,
            overlay: None,
            shadow: None,
            dpi,
            ink: 0xfdfaf8,
            muted: 0xd7cac1,
            light: false,
            settings: None,
            local_glass: None,
            settings_dirty: false,
            blur_dirty: false,
            moving: false,
            resizing: false,
            error: String::new(),
            smoke,
            inspect,
            revision: 0,
            fusion_revision: 0,
            window_origin: [i32::MIN, i32::MIN],
            was_low_power_moving: false,
        }));
        let hwnd = CreateWindowExW(
            crate::gpu::window_ex_style() | if inspect { 0 } else { WS_EX_TOOLWINDOW },
            class.as_ptr(),
            wide("Lumina Desktop Widgets · YouTube Music").as_ptr(),
            WS_POPUP | WS_THICKFRAME,
            rect.left,
            rect.top,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            &*state as *const RefCell<State> as _,
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        {
            let mut s = state.borrow_mut();
            s.hwnd = hwnd;
            if let Some(smtc) = &s.smtc {
                smtc.attach_hwnd(hwnd, SMTC_CHANGED);
            }
            if let Some(mixer) = &s.mixer {
                mixer.attach(hwnd);
            }
            s.restore_art();
        }
        eprintln!(
            "native-music-ready pid={} design={}",
            std::process::id(),
            state.borrow().config.design
        );
        Ok(Self { state, hwnd })
    }

    pub unsafe fn show(&mut self) {
        let (hwnd, floating, inspect) = {
            let mut s = self.state.borrow_mut();
            s.config.open = true;
            s.save();
            (s.hwnd, s.config.floating, s.inspect)
        };
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        crate::window::apply_window_mode(hwnd, floating, inspect);
        let mut s = self.state.borrow_mut();
        s.drain_smtc();
        s.drain_mixer();
        s.restore_art();
        s.sync_animation_timers();
        s.paint();
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd()) != 0 }
    }

    pub unsafe fn hide(&mut self) {
        self.state.borrow_mut().activate(Action::Close, 0.);
    }

    pub unsafe fn show_settings(&mut self) {
        self.state.borrow_mut().open_settings();
    }

    pub unsafe fn refresh(&mut self) {
        let mut s = self.state.borrow_mut();
        s.glass.borrow_mut().refresh();
        if let Some(glass) = &mut s.local_glass {
            glass.refresh();
        }
        s.background = None;
        s.overlay = None;
        s.frost = None;
        s.window_origin = [i32::MIN, i32::MIN];
        if IsWindowVisible(s.hwnd) != 0 {
            InvalidateRect(s.hwnd, null(), 0);
        }
    }

    pub unsafe fn apply_common(&mut self, opacity: Option<f32>, floating: Option<bool>) {
        let mut s = self.state.borrow_mut();
        if let Some(opacity) = opacity.filter(|v| v.is_finite()) {
            s.config.opacity = opacity.clamp(0., 100.);
            s.background = None;
        }
        if let Some(floating) = floating {
            s.config.floating = floating;
        }
        s.save();
        if s.settings.is_some() {
            let rows = s.settings_rows();
            s.settings.as_mut().unwrap().set_rows(rows);
        }
        let (hwnd, inspect) = (s.hwnd, s.inspect);
        drop(s);
        if let Some(floating) = floating {
            crate::window::apply_window_mode(hwnd, floating, inspect);
        }
        if IsWindowVisible(hwnd) != 0 {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            let mut s = self.state.borrow_mut();
            s.flush_settings();
            s.remember_view();
            s.settings.take();
            s.shadow.take();
            s.smtc.take();
            s.mixer.take();
            let hwnd = s.hwnd;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(s);
            DestroyWindow(hwnd);
        }
    }
}

pub fn should_open(root: &Path) -> bool {
    Config::load(root).map(|c| c.open).unwrap_or(false)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = &*(lp as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        return 1;
    }
    if msg == WM_NCCALCSIZE {
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<State>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Ok(mut s) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_PAINT => {
            s.paint();
            0
        }
        SMTC_CHANGED => {
            if s.drain_smtc() && IsWindowVisible(hwnd) != 0 {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        mixer::APPS_CHANGED => {
            if s.drain_mixer() && IsWindowVisible(hwnd) != 0 {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        crate::motion::VSYNC_FRAME => {
            s.frame_queued = false;
            if s.spin_active && IsWindowVisible(hwnd) != 0 && !s.moving {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_TIMER if wp == settings::FLUSH_TIMER => {
            s.flush_settings();
            0
        }
        WM_TIMER if wp == TIMER_TIMELINE => {
            if s.playback.playing && IsWindowVisible(hwnd) != 0 && !s.moving {
                InvalidateRect(hwnd, null(), 0);
            } else {
                KillTimer(hwnd, TIMER_TIMELINE);
            }
            0
        }
        WM_TIMER if wp == TIMER_VOLUME_HUD => {
            KillTimer(hwnd, TIMER_VOLUME_HUD);
            s.volume_hud_until = None;
            if IsWindowVisible(hwnd) != 0 {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_TIMER if wp == wave::TIMER => {
            if !s.wave_active || s.moving || IsWindowVisible(hwnd) == 0 {
                KillTimer(hwnd, wave::TIMER);
                return 0;
            }
            let level = s.meter.as_ref().map_or(0., wave::Meter::level);
            s.wave.push(level);
            if !s.present_wave() {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        APPLY_MODE => {
            let (floating, inspect) = (s.config.floating, s.inspect);
            drop(s);
            crate::window::apply_window_mode(hwnd, floating, inspect);
            0
        }
        POPUP_RESULT_MSG if lp == SOURCE_POPUP_CTX => {
            s.handle_source_menu_result(wp as u32);
            0
        }
        settings::NOTIFY => {
            s.settings_changed();
            0
        }
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: (lp & 0xffff) as i16 as i32,
                y: ((lp >> 16) & 0xffff) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut pt);
            let mut r = zeroed();
            GetClientRect(hwnd, &mut r);
            let edge = crate::geometry::widget_edge(
                pt.x as f32 / s.dpi,
                pt.y as f32 / s.dpi,
                r.right as f32 / s.dpi,
                r.bottom as f32 / s.dpi,
            );
            if edge != HTCLIENT {
                return edge as LRESULT;
            }
            if s.search_open || s.hit(pt.x as f32 / s.dpi, pt.y as f32 / s.dpi).is_some() {
                HTCLIENT as LRESULT
            } else {
                HTCAPTION as LRESULT
            }
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) as i16) as f32 / 120.0;
            if delta.abs() > 0.01 {
                let next = s.volume_pct + delta * 4.0;
                s.apply_volume(next, true);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = (lp & 0xffff) as i16 as f32 / s.dpi;
            let y = ((lp >> 16) & 0xffff) as i16 as f32 / s.dpi;
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
            if s.pressed == Some(Action::Seek) {
                s.activate(Action::Seek, x);
                return 0;
            }
            if s.pressed == Some(Action::Volume) {
                s.activate(Action::Volume, x);
                return 0;
            }
            let hover = s.hit(x, y);
            if hover != s.hover {
                s.hover = hover;
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            if s.hover.take().is_some() {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lp & 0xffff) as i16 as f32 / s.dpi;
            let y = ((lp >> 16) & 0xffff) as i16 as f32 / s.dpi;
            let hit = s.hit(x, y);
            if hit.is_none() && s.search_open && y > 40. {
                s.search_open = false;
                s.search_query.clear();
                InvalidateRect(hwnd, null(), 0);
                return 0;
            }
            s.pressed = hit.clone();
            if matches!(hit, Some(Action::Seek | Action::Volume)) {
                SetCapture(hwnd);
                if let Some(act) = hit {
                    s.activate(act, x);
                }
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            let x = (lp & 0xffff) as i16 as f32 / s.dpi;
            let y = ((lp >> 16) & 0xffff) as i16 as f32 / s.dpi;
            let pressed = s.pressed.take();
            if matches!(pressed, Some(Action::Seek | Action::Volume)) {
                ReleaseCapture();
            } else if let Some(action) = pressed {
                if s.hit(x, y) == Some(action.clone()) {
                    s.activate(action, x);
                }
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_KEYDOWN => {
            if s.search_open {
                match wp as u32 {
                    0x1B => {
                        // VK_ESCAPE
                        s.search_open = false;
                        s.search_query.clear();
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0x0D => {
                        // VK_RETURN
                        let query = s.search_query.trim().to_string();
                        s.search_open = false;
                        s.search_query.clear();
                        if !query.is_empty() {
                            youtube::search(&s.config.browser, &s.playback.source, &query);
                        }
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0x08 => {
                        // VK_BACK
                        s.search_query.pop();
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0x56 => {
                        // Ctrl+V paste
                        if (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 {
                            if let Some(clip) = State::read_clipboard_text() {
                                for ch in clip.chars() {
                                    if s.search_query.chars().count() < 80 {
                                        s.search_query.push(ch);
                                    }
                                }
                                InvalidateRect(hwnd, null(), 0);
                            }
                        }
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CHAR => {
            if s.search_open {
                if let Some(ch) = char::from_u32(wp as u32) {
                    if !ch.is_control() && s.search_query.chars().count() < 80 {
                        s.search_query.push(ch);
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
            }
            0
        }
        WM_ENTERSIZEMOVE => {
            s.moving = true;
            s.resizing = false;
            s.sync_animation_timers();
            0
        }
        WM_EXITSIZEMOVE => {
            s.moving = false;
            s.resizing = false;
            let mut wr = zeroed();
            GetWindowRect(hwnd, &mut wr);
            s.config.position = Some([wr.left, wr.top]);
            s.config.size = [
                ((wr.right - wr.left) as f32 / s.dpi).round() as i32,
                ((wr.bottom - wr.top) as f32 / s.dpi).round() as i32,
            ];
            let _ = s.config.validate();
            s.save();
            s.background = None;
            s.sync_animation_timers();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lp as *mut MINMAXINFO);
            info.ptMinTrackSize.x = (model::MIN_SIZE[0] as f32 * s.dpi).round() as i32;
            info.ptMinTrackSize.y = (model::MIN_SIZE[1] as f32 * s.dpi).round() as i32;
            0
        }
        WM_SIZE => {
            if s.moving {
                s.resizing = true;
            }
            s.frame = None;
            s.background = None;
            s.wave_base = None;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_DPICHANGED => {
            s.dpi = (wp & 0xffff) as f32 / 96.;
            s.frame = None;
            s.background = None;
            s.wave_base = None;
            s.rounded_art.borrow_mut().clear();
            s.media_icons.clear();
            let rect = &*(lp as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            if msg == WM_SETTINGCHANGE && wp == SPI_SETWORKAREA as usize {
                return 0;
            }
            let mut changed = s.glass.borrow_mut().refresh();
            if let Some(glass) = &mut s.local_glass {
                changed |= glass.refresh();
            }
            if !s.moving && (changed || msg == WM_DISPLAYCHANGE) {
                s.background = None;
                s.overlay = None;
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_CLOSE => {
            s.activate(Action::Close, 0.);
            0
        }
        WM_NCDESTROY => {
            crate::gpu::remove_surface(hwnd);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => {
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

    fn test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "lumen-music-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn studio_keeps_previous_art_across_restart_loading_failure_and_hide() {
        let _ui = crate::native_ui_test_lock();
        unsafe {
            let _runtime = render::Runtime::start().unwrap();
            let root = test_root("studio-restore");
            let folder = root.join("config/native-music-player/art");
            std::fs::create_dir_all(&folder).unwrap();
            let previous = "https://i.ytimg.com/previous.jpg";
            let incoming = "https://i.ytimg.com/incoming.jpg";
            let old_file = format!("{}.img", "b".repeat(64));
            let new_file = format!("{}.img", "c".repeat(64));
            image::RgbaImage::from_pixel(32, 32, image::Rgba([180, 90, 60, 255]))
                .save_with_format(folder.join(&old_file), image::ImageFormat::Png)
                .unwrap();
            let host = Host::create(
                &root,
                Rc::new(RefCell::new(Glass::new(13., 1.))),
                true,
                false,
            )
            .unwrap();
            {
                let mut s = host.state.borrow_mut();
                s.playback = Playback {
                    title: "Previous track".into(),
                    artist: "Previous artist".into(),
                    art: Some(previous.into()),
                    available: true,
                    ..Playback::default()
                };
                s.art_files.insert(previous.into(), old_file);
                s.restore_art();
                assert!(s.cover_image(previous).is_some());
                s.remember_view();
            }
            drop(host);
            let host = Host::create(
                &root,
                Rc::new(RefCell::new(Glass::new(13., 1.))),
                true,
                false,
            )
            .unwrap();
            {
                let mut s = host.state.borrow_mut();
                assert_eq!(s.playback.title, "Previous track");
                assert!(!s.playback.available && !s.playback.playing);
                let old = s.cover_image(previous).unwrap().identity();
                s.accept_playback(Playback::default());
                assert_eq!(s.playback.title, "Previous track");
                assert_eq!(s.cover_image("").unwrap().identity(), old);
                s.accept_playback(Playback {
                    title: "Incoming track".into(),
                    art: Some(incoming.into()),
                    available: true,
                    ..Playback::default()
                });
                s.restore_art();
                assert_eq!(
                    s.cover_image(incoming).unwrap().identity(),
                    old,
                    "keep previous cover while replacement is missing"
                );
                image::RgbaImage::from_pixel(32, 32, image::Rgba([60, 110, 190, 255]))
                    .save_with_format(folder.join(&new_file), image::ImageFormat::Png)
                    .unwrap();
                s.art_files.insert(incoming.into(), new_file);
                s.restore_art();
                assert_eq!(s.last_cover.as_deref(), Some(incoming));
                assert_ne!(s.cover_image(incoming).unwrap().identity(), old);
                s.activate(Action::Close, 0.);
                assert!(s.images.is_empty());
                s.restore_art();
                assert!(s.cover_image(incoming).is_some());
            }
            drop(host);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn host_answers_the_dock_while_its_state_is_borrowed() {
        let _ui = crate::native_ui_test_lock();
        unsafe {
            let _runtime = render::Runtime::start().unwrap();
            let glass = Rc::new(RefCell::new(Glass::new(13., 1.)));
            let host = Host::create(&test_root("reentrant-hwnd"), glass, true, true).unwrap();
            let expected = host.state.borrow().hwnd;
            assert!(!expected.is_null());
            let held = host.state.borrow_mut();
            assert_eq!(host.hwnd(), expected);
            let _ = host.is_visible();
            drop(held);
        }
    }

    #[test]
    fn music_chrome_matches_dock_coating_for_light_dark_and_tint_endpoints() {
        let _ui = crate::native_ui_test_lock();
        unsafe {
            let _runtime = render::Runtime::start().unwrap();
            let host = Host::create(
                &test_root("dock-material"),
                Rc::new(RefCell::new(Glass::new(13., 1.))),
                true,
                true,
            )
            .unwrap();
            let mut s = host.state.borrow_mut();
            s.dpi = 1.;
            for palette in [
                "ocean",
                "porcelain",
                "gradient:afterglow",
                "gradient:dawn",
                "gradient:dusk",
                "gradient:dust",
                "custom:#12ABEF",
            ] {
                for tint in [0., 24., 100.] {
                    s.config.palette = palette.into();
                    s.config.tint = tint;
                    s.overlay = None;
                    let mut actual = Buffer::plain(320, 240, 1.).unwrap();
                    let expected = Buffer::plain(320, 240, 1.).unwrap();
                    let rect = RECT {
                        left: 0,
                        top: 0,
                        right: 320,
                        bottom: 240,
                    };
                    let brush = CreateSolidBrush(0xb49b84);
                    FillRect(actual.dc, &rect, brush);
                    FillRect(expected.dc, &rect, brush);
                    DeleteObject(brush);
                    s.chrome(&mut actual, [320., 240.]);
                    let color = s.surface_color();
                    let light = crate::accent::light(color);
                    let pane = [4., 4., 316., 236.];
                    let c = Canvas::new(expected.dc, 1.);
                    if !crate::surface::managed(&s.config.palette) {
                        c.round(pane, 34., color, (tint * 2.55).round() as u8, false, false);
                    }
                    crate::surface::paint(&c, pane, &s.config.palette, tint / 100.);
                    c.coating(pane, 34.);
                    c.draw_pane_overlay([320, 240], 1., tint / 100., light, [0., 0., 320., 240.]);
                    c.widget_corner_reflection(pane, 34., light);
                    drop(c);
                    assert_eq!(
                        actual.snapshot(),
                        expected.snapshot(),
                        "Dock material differs for {palette}, tint {tint}"
                    );
                }
            }
        }
    }

    #[test]
    fn detached_settings_reuse_hwnd_preserve_music_and_isolate_material_changes() {
        let _ui = crate::native_ui_test_lock();
        unsafe {
            let _runtime = render::Runtime::start().unwrap();
            let root = test_root("detached-settings");
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let hit_dpi = host.state.borrow().dpi;
            crate::geometry::assert_widget_corner_hits(host.hwnd(), hit_dpi);
            let hwnd = host.hwnd();
            SetWindowPos(
                hwnd,
                null_mut(),
                40,
                50,
                312,
                220,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let mut before: RECT = zeroed();
            GetWindowRect(hwnd, &mut before);
            let settings_hwnd;
            {
                let mut s = host.state.borrow_mut();
                s.playback.title = "Paused fixture track".into();
                let before_config = serde_json::to_value(&s.config).unwrap();
                assert!(s.ensure_settings());
                settings_hwnd = s.settings.as_ref().unwrap().hwnd();
                assert!(s.ensure_settings());
                assert_eq!(settings_hwnd, s.settings.as_ref().unwrap().hwnd());
                assert_eq!(before_config, serde_json::to_value(&s.config).unwrap());
                let rows = s.settings_rows();
                for required in [102, 103, 105] {
                    assert!(
                        rows.iter().any(|r| matches!(r,
                            crate::settings_ui::Row::Slider { id, .. } if *id == required
                        )),
                        "appearance control {required} must remain a slider"
                    );
                }
                assert!(rows.iter().any(|r| matches!(
                    r,
                    crate::settings_ui::Row::Choices { id: 206, .. }
                )));
                let revision = shared.borrow().revision();
                for (id, value) in [(102, 17.), (103, 60.), (104, 27.), (105, 0.)] {
                    assert!(s.apply_setting(crate::settings_ui::Change {
                        id,
                        value: crate::settings_ui::Value::Number(value)
                    }));
                }
                assert!(!s.apply_setting(crate::settings_ui::Change {
                    id: 104,
                    value: crate::settings_ui::Value::Number(f32::NAN)
                }));
                assert!(!s.apply_setting(crate::settings_ui::Change {
                    id: 201,
                    value: crate::settings_ui::Value::Choice("unknown".into())
                }));
                for palette in ["gradient:afterglow", "custom:#12ABEF"] {
                    assert!(s.apply_setting(crate::settings_ui::Change {
                        id: 106,
                        value: crate::settings_ui::Value::Choice(palette.into())
                    }));
                    assert_eq!(
                        s.config.palette,
                        crate::surface::normalize(palette).unwrap()
                    );
                    assert!(s.background.is_none());
                    assert!(s.overlay.is_none());
                }
                for palette in ["custom", "custom:#GG0000"] {
                    assert!(!s.apply_setting(crate::settings_ui::Change {
                        id: 106,
                        value: crate::settings_ui::Value::Choice(palette.into())
                    }));
                }
                s.flush_settings();
                s.paint();
                assert_eq!(shared.borrow().revision(), revision);
                assert!(s.local_glass.is_none());
                assert_eq!(s.playback.title, "Paused fixture track");
                assert!(s.buttons.iter().any(|b| b.action == Action::Toggle));
                assert_eq!(s.config.blur, 27.);
                assert_eq!(s.config.tint, 17.);
            }
            let mut name = [0u16; 80];
            let n = GetClassNameW(settings_hwnd, name.as_mut_ptr(), 80);
            assert_eq!(
                String::from_utf16_lossy(&name[..n as usize]),
                "LumenNativeWidgetSettings"
            );
            SendMessageW(settings_hwnd, WM_KEYDOWN, 0x1b, 0);
            SendMessageW(settings_hwnd, WM_CLOSE, 0, 0);
            assert_eq!(IsWindowVisible(settings_hwnd), 0);
            let mut after: RECT = zeroed();
            GetWindowRect(hwnd, &mut after);
            assert_eq!(
                [before.left, before.top, before.right, before.bottom],
                [after.left, after.top, after.right, after.bottom]
            );
            assert_eq!(IsWindowVisible(hwnd), 0);
            drop(host);
        }
    }

    struct ReentryProbe {
        state: *const RefCell<State>,
        blocked: std::cell::Cell<bool>,
        sizes: std::cell::Cell<u32>,
    }

    unsafe extern "system" fn probe_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        _: usize,
        data: usize,
    ) -> LRESULT {
        let probe = &*(data as *const ReentryProbe);
        if matches!(msg, WM_WINDOWPOSCHANGING | WM_SIZE | WM_GETMINMAXINFO) {
            if (*probe.state).try_borrow_mut().is_err() {
                probe.blocked.set(true);
            }
            if msg == WM_SIZE {
                probe.sizes.set(probe.sizes.get() + 1);
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }

    #[test]
    fn native_resize_and_dpi_callbacks_can_reenter_and_persist_final_bounds() {
        let _ui = crate::native_ui_test_lock();
        unsafe {
            let root = test_root("resize");
            let host = Host::create(
                &root,
                Rc::new(RefCell::new(Glass::new(13., 1.))),
                true,
                true,
            )
            .unwrap();
            let hwnd = host.hwnd();
            let probe = Box::new(ReentryProbe {
                state: &*host.state,
                blocked: false.into(),
                sizes: 0.into(),
            });
            assert_ne!(
                SetWindowSubclass(
                    hwnd,
                    Some(probe_proc),
                    0x4d555349,
                    &*probe as *const ReentryProbe as usize
                ),
                0
            );
            SendMessageW(hwnd, WM_ENTERSIZEMOVE, 0, 0);
            assert!(host.state.borrow().moving);
            host.state.borrow_mut().frame = Buffer::plain(100, 100, 1.);
            SetWindowPos(
                hwnd,
                null_mut(),
                30,
                40,
                420,
                300,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            assert!(probe.sizes.get() > 0);
            assert!(!probe.blocked.get());
            assert!(host.state.borrow().frame.is_none());
            SendMessageW(hwnd, WM_EXITSIZEMOVE, 0, 0);
            assert!(!host.state.borrow().moving);
            let _ = RemoveWindowSubclass(hwnd, Some(probe_proc), 0x4d555349);
            drop(host);
            let _ = std::fs::remove_dir_all(root);
        }
    }
}
