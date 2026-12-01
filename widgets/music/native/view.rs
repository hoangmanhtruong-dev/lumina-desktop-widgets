//! Rebuilt Apple / YouTube Music Glass Studio renderer:
//! 1. `studio` (Default Bento-first Studio Card with Ambient Album Glow)
//! 2. `turntable` (120Hz Spinning Vinyl Turntable with spring tonearm)
//! 3. `compact` (Sleek horizontal Mini Pill)
//! Plus Source Switcher Pill, Inline Quick Search for music.youtube.com,
//! interactive Seek Scrubber (`00:00 / -03:45`), Shuffle/Repeat, and Per-App Volume.
use super::*;
use crate::render::Canvas;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Browse,
    Close,
    Settings,
    Search,
    SearchClear,
    SwitchSource,
    Previous,
    Toggle,
    Next,
    Seek,
    Shuffle,
    Repeat,
    Mute,
    Volume,
}

pub struct Button {
    pub rect: [f32; 4],
    pub action: Action,
}

pub fn contains(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3]
}

fn format_remaining(pos: f64, dur: f64) -> String {
    if dur <= 0.5 || !dur.is_finite() {
        return "--:--".into();
    }
    let rem = (dur - pos).max(0.0);
    format!("-{}", model::time(rem))
}

impl State {
    pub(super) fn accent_color(&self) -> u32 {
        let base = self.art_accent.unwrap_or(0x4b55ff);
        if self.light {
            // Keep accent readable on bright glass surfaces.
            let r = ((base & 0xff) as f32 * 0.72) as u32;
            let g = (((base >> 8) & 0xff) as f32 * 0.72) as u32;
            let b = (((base >> 16) & 0xff) as f32 * 0.72) as u32;
            r | (g << 8) | (b << 16)
        } else {
            // Gently lift dark accents so they pop on dark glass.
            let r = ((base & 0xff) as f32 * 0.75 + 64.).min(255.) as u32;
            let g = (((base >> 8) & 0xff) as f32 * 0.75 + 64.).min(255.) as u32;
            let b = (((base >> 16) & 0xff) as f32 * 0.75 + 64.).min(255.) as u32;
            r | (g << 8) | (b << 16)
        }
    }

    pub(super) fn source_label(&self) -> String {
        let src = self.playback.source.trim();
        if src.is_empty() {
            "YouTube Music".into()
        } else if matches!(src, "Chrome" | "Cốc Cốc" | "Edge" | "Firefox") {
            format!("YouTube · {src}")
        } else {
            src.to_string()
        }
    }

    pub(super) fn track_title(&self) -> &str {
        if !self.playback.title.is_empty() {
            &self.playback.title
        } else {
            crate::locale::tr("Nothing playing", "Chưa phát nhạc")
        }
    }

    pub(super) fn track_subtitle(&self) -> String {
        if !self.playback.artist.is_empty() {
            self.playback.artist.clone()
        } else if self.playback.available {
            self.source_label()
        } else {
            crate::locale::tr(
                "Click 🔍 or Play in browser",
                "Bấm 🔍 hoặc mở YouTube Music",
            )
            .into()
        }
    }

    pub unsafe fn content(&mut self, dc: HDC, w: f32, h: f32) {
        self.buttons.clear();
        self.seek_track = None;
        self.volume_track = None;
        self.control_plates.clear();

        let c = Canvas::new(dc, self.dpi);

        // Subtle Adaptive Album-Art Ambient Glow layered softly under Pro designs.
        let use_glow = matches!(
            self.config.design.as_str(),
            "studio" | "turntable" | "coverflow" | "orbit" | "disc"
        );
        if use_glow {
            if let Some(accent) = self.art_accent {
                let glow_alpha = if self.light { 22 } else { 34 };
                c.round([12., 12., w * 0.62, h * 0.68], 44., accent, glow_alpha, false, false);
                c.round(
                    [w * 0.35, h * 0.32, w - 12., h - 12.],
                    44.,
                    accent,
                    glow_alpha / 2,
                    false,
                    false,
                );
            }
        }

        // Dispatch into all 7 crisp responsive layouts on the zero-jank SMTC v2 engine.
        let compact = self.config.design == "compact" || h < 156. || w < 236.;
        if compact {
            self.draw_compact(&c, w, h);
        } else {
            match self.config.design.as_str() {
                "turntable" => self.draw_turntable(&c, w, h),
                "coverflow" => self.draw_coverflow(&c, w, h),
                "orbit" => self.draw_orbit(&c, w, h),
                "disc" => self.draw_disc(&c, w, h),
                _ => self.draw_studio(&c, w, h),
            }
        }

        // Inline Quick Search overlay or standard top bar (Source Pill + Search/Open/Settings/Close).
        if self.search_open {
            self.draw_search_bar(&c, w);
        } else {
            self.draw_header(&c, w, compact);
        }

        // Brief floating Volume HUD badge when scrolling mouse wheel over the widget.
        if self
            .volume_hud_until
            .is_some_and(|until| Instant::now() < until)
        {
            self.draw_volume_hud(&c, w, h);
        }
    }

    unsafe fn draw_header(&mut self, c: &Canvas, w: f32, compact: bool) {
        let y = 11.;
        let h_btn = 24.;

        // Right-side utility buttons: Close, Settings, Open YouTube Music, Search.
        let mut rx = w - 14.;
        let close_r = [rx - h_btn, y, rx, y + h_btn];
        self.header_icon_btn(c, close_r, Action::Close, None, Some("×"));
        rx -= h_btn + 4.;

        let gear_r = [rx - h_btn, y, rx, y + h_btn];
        self.header_icon_btn(c, gear_r, Action::Settings, None, Some("⚙"));
        rx -= h_btn + 4.;

        if w >= 220. {
            let open_r = [rx - h_btn, y, rx, y + h_btn];
            self.header_icon_btn(c, open_r, Action::Browse, Some(icons::Kind::Open), None);
            rx -= h_btn + 4.;

            let search_r = [rx - h_btn, y, rx, y + h_btn];
            self.header_icon_btn(c, search_r, Action::Search, Some(icons::Kind::Search), None);
            rx -= h_btn + 6.;
        }

        // Left-side Source Switcher Pill (only when room allows).
        if !compact && rx > 92. {
            let label = self.source_label();
            let max_pill_w = (rx - 14.).min(168.).max(72.);
            let pill = [14., y, 14. + max_pill_w, y + h_btn];
            let hover = self.hover == Some(Action::SwitchSource);
            c.round(
                pill,
                12.,
                self.ink,
                if hover { 34 } else { 20 },
                false,
                false,
            );
            // Live status dot (green when playing, amber when paused, muted when idle).
            let dot_color = if self.playback.playing {
                0x5ee37d
            } else if self.playback.available {
                0x58b8ff
            } else {
                self.muted
            };
            c.round(
                [pill[0] + 8., y + 9., pill[0] + 14., y + 15.],
                3.,
                dot_color,
                245,
                false,
                false,
            );
            c.text_medium(
                &label,
                [pill[0] + 19., y + 3.5, pill[2] - 20., y + h_btn - 2.5],
                10.5,
                self.ink,
                0,
            );
            self.media_icons.draw(
                c,
                self.dpi,
                icons::Kind::ChevronDown,
                [pill[2] - 11., y + h_btn * 0.5],
                10.5,
                self.muted,
                210,
            );
            self.buttons.push(Button {
                rect: pill,
                action: Action::SwitchSource,
            });
        }
    }

    unsafe fn header_icon_btn(
        &mut self,
        c: &Canvas,
        r: [f32; 4],
        action: Action,
        icon: Option<icons::Kind>,
        glyph: Option<&str>,
    ) {
        let hover = self.hover.as_ref() == Some(&action);
        let down = hover && self.pressed.as_ref() == Some(&action);
        if hover || down {
            c.round(
                r,
                (r[3] - r[1]) * 0.5,
                self.ink,
                if down { 42 } else { 24 },
                false,
                false,
            );
        }
        let cx = (r[0] + r[2]) * 0.5;
        let cy = (r[1] + r[3]) * 0.5;
        if let Some(kind) = icon {
            self.media_icons.draw(
                c,
                self.dpi,
                kind,
                [cx, cy],
                12.5,
                if hover { self.ink } else { self.muted },
                if hover { 245 } else { 205 },
            );
        } else if let Some(text) = glyph {
            c.text(
                text,
                [r[0], r[1] - 0.5, r[2], r[3] - 0.5],
                13.,
                false,
                if hover { self.ink } else { self.muted },
                1,
            );
        }
        self.buttons.push(Button { rect: r, action });
    }

    unsafe fn draw_search_bar(&mut self, c: &Canvas, w: f32) {
        let bar = [12., 10., w - 12., 38.];
        let bg = if self.light { 0xf5f6fa } else { 0x161922 };
        c.soft_shadow(bar, 14., 22., 8., 2.);
        c.round(bar, 14., bg, 238, false, false);
        c.round(bar, 14., self.accent_color(), 150, true, false);
        self.media_icons.draw(
            c,
            self.dpi,
            icons::Kind::Search,
            [bar[0] + 15., (bar[1] + bar[3]) * 0.5],
            13.,
            self.accent_color(),
            235,
        );
        let placeholder = crate::locale::tr(
            "Search YouTube Music… (Enter)",
            "Tìm YouTube Music… (Enter)",
        );
        let display = if self.search_query.is_empty() {
            placeholder.to_string()
        } else {
            format!("{}|", self.search_query)
        };
        c.text_medium(
            &display,
            [bar[0] + 28., bar[1] + 5., bar[2] - 28., bar[3] - 4.],
            12.,
            if self.search_query.is_empty() {
                self.muted
            } else {
                self.ink
            },
            0,
        );
        let close_r = [bar[2] - 24., bar[1] + 2., bar[2] - 2., bar[3] - 2.];
        self.header_icon_btn(c, close_r, Action::SearchClear, None, Some("×"));
    }

    /// Flagship Studio Card layout: crisp cover art + 2-line title/artist +
    /// interactive scrubber with timestamps + full transport + shuffle/repeat + volume.
    unsafe fn draw_studio(&mut self, c: &Canvas, w: f32, h: f32) {
        let pad = 16.;
        let top = 44.;
        let controls_h = 44.;
        let seek_h = 28.;
        let controls_y = h - pad - controls_h + 6.;
        let seek_y = controls_y - seek_h - 4.;

        // Hero row: cover art on left + rich metadata on right.
        let hero_h = (seek_y - top - 8.).max(56.);
        let art_side = hero_h.min(116.).min((w - pad * 2.) * 0.36).max(56.);
        let art_y = top + (hero_h - art_side) * 0.5;
        let art_r = [pad, art_y, pad + art_side, art_y + art_side];

        c.soft_shadow(art_r, 14., 32., 12., 5.);
        self.rounded_cover(c, self.playback.art.as_deref().unwrap_or(""), art_r, 14.);
        c.round(art_r, 14., 0xffffff, if self.light { 40 } else { 32 }, true, false);

        // Title + Artist block (generous width, never truncated to 6 chars!).
        let tx = art_r[2] + 14.;
        let tw = (w - pad - tx).max(60.);
        let title_size = if w >= 360. { 16.5 } else { 14.5 };
        let artist_size = if w >= 360. { 12.5 } else { 11.5 };
        let text_top = art_y + (art_side - 54.).max(0.) * 0.38;

        // Draw 2-line wrapped title cleanly if long.
        let title = self.track_title().to_string();
        let (line1, line2) = split_two_lines(&title, tw, title_size);
        c.text_medium(
            &line1,
            [tx, text_top, tx + tw, text_top + title_size + 5.],
            title_size,
            self.ink,
            0,
        );
        let artist_y = if let Some(l2) = line2 {
            c.text_medium(
                &l2,
                [
                    tx,
                    text_top + title_size + 3.,
                    tx + tw,
                    text_top + title_size * 2. + 7.,
                ],
                title_size,
                self.ink,
                0,
            );
            text_top + title_size * 2. + 9.
        } else {
            text_top + title_size + 7.
        };
        let subtitle = self.track_subtitle();
        c.text(
            &subtitle,
            [tx, artist_y, tx + tw, artist_y + artist_size + 6.],
            artist_size,
            false,
            self.muted,
            0,
        );

        // Subtle live audio wave bars beside artist when playing and space allows.
        if self.playback.playing && hero_h >= 78. && w >= 290. {
            let wave_y = (art_r[3] - 12.).max(artist_y + artist_size + 6.);
            if wave_y + 10. <= seek_y - 4. {
                self.wave_band = Some([tx, wave_y, tx + (tw * 0.55).min(96.), wave_y + 10.]);
            }
        }

        // Interactive Seek Scrubber with `01:24` & `-02:31`.
        self.draw_seek_bar(c, [pad, seek_y, w - pad, seek_y + seek_h], true);

        // Bottom Control Deck: [Shuffle/Repeat]  [⏮ ⏯ ⏭]  [Mute + Volume]
        self.draw_control_deck(c, pad, controls_y, w - pad * 2., controls_h);
    }

    /// 120Hz Vinyl Turntable layout with spinning record + animated tonearm + full Studio deck.
    unsafe fn draw_turntable(&mut self, c: &Canvas, w: f32, h: f32) {
        let pad = 16.;
        let top = 42.;
        let controls_h = 42.;
        let seek_h = 26.;
        let controls_y = h - pad - controls_h + 6.;
        let seek_y = controls_y - seek_h - 4.;
        let hero_h = (seek_y - top - 6.).max(64.);

        let side = hero_h.min((w - pad * 2.) * 0.44).min(156.).max(68.);
        let disc_y = top + (hero_h - side) * 0.5;
        let disc_r = [pad, disc_y, pad + side, disc_y + side];
        let cx = (disc_r[0] + disc_r[2]) * 0.5;
        let cy = (disc_r[1] + disc_r[3]) * 0.5;

        // Vinyl disc body + concentric light-catching grooves.
        c.soft_shadow(disc_r, side * 0.5, 34., 12., 5.);
        c.round(disc_r, side * 0.5, 0x16181e, 250, false, false);
        for frac in [0.46, 0.39, 0.32, 0.25] {
            let rad = side * frac;
            c.round(
                [cx - rad, cy - rad, cx + rad, cy + rad],
                rad,
                0xffffff,
                22,
                true,
                false,
            );
        }

        // Rotating specular sheen mark on vinyl so rotation is smoothly visible at 120Hz.
        let a = self.spin_angle;
        let gx1 = cx + a.cos() * side * 0.34;
        let gy1 = cy + a.sin() * side * 0.34;
        let gx2 = cx + (a + 0.55).cos() * side * 0.42;
        let gy2 = cy + (a + 0.55).sin() * side * 0.42;
        c.line(&[(gx1, gy1), (gx2, gy2)], 0xffffff, 48, 2.0);

        // Center cover art label + spindle hole.
        let label_r = side * 0.24;
        self.rounded_cover(
            c,
            self.playback.art.as_deref().unwrap_or(""),
            [cx - label_r, cy - label_r, cx + label_r, cy + label_r],
            label_r,
        );
        c.round([cx - 3.5, cy - 3.5, cx + 3.5, cy + 3.5], 3.5, 0x16181e, 255, false, false);
        c.round([cx - 2., cy - 2., cx + 2., cy + 2.], 2., 0xdbe0ea, 235, false, false);

        // Smoothly interpolated tonearm (rests on vinyl when playing, lifts when paused).
        let pivot = (disc_r[2] + 6., disc_r[1] + 6.);
        let arm_reach = side * 0.58;
        let arm_angle: f32 = if self.playback.playing { 0.44 } else { 0.14 };
        let tip = (
            pivot.0 - arm_angle.sin() * arm_reach,
            pivot.1 + arm_angle.cos() * arm_reach,
        );
        c.round(
            [pivot.0 - 5., pivot.1 - 5., pivot.0 + 5., pivot.1 + 5.],
            5.,
            self.muted,
            210,
            false,
            false,
        );
        c.line(&[pivot, tip], self.ink, 215, 2.6);

        // Right-side track title + artist.
        let tx = disc_r[2] + 16.;
        let tw = (w - pad - tx).max(60.);
        let title_y = disc_y + (side - 52.).max(0.) * 0.4;
        let title = self.track_title().to_string();
        let (line1, line2) = split_two_lines(&title, tw, 15.);
        c.text_medium(&line1, [tx, title_y, tx + tw, title_y + 20.], 15., self.ink, 0);
        let artist_y = if let Some(l2) = line2 {
            c.text_medium(&l2, [tx, title_y + 18., tx + tw, title_y + 38.], 15., self.ink, 0);
            title_y + 40.
        } else {
            title_y + 22.
        };
        c.text(
            &self.track_subtitle(),
            [tx, artist_y, tx + tw, artist_y + 18.],
            12.,
            false,
            self.muted,
            0,
        );

        self.draw_seek_bar(c, [pad, seek_y, w - pad, seek_y + seek_h], true);
        self.draw_control_deck(c, pad, controls_y, w - pad * 2., controls_h);
    }

    /// Classic Coverflow gallery rebuilt on the zero-jank engine (side ghost sleeves + crisp center cover).
    unsafe fn draw_coverflow(&mut self, c: &Canvas, w: f32, h: f32) {
        let pad = 16.;
        let top = 42.;
        let controls_h = 42.;
        let seek_h = 24.;
        let controls_y = h - pad - controls_h + 6.;
        let seek_y = controls_y - seek_h - 4.;
        let hero_h = (seek_y - top - 40.).max(54.);
        let side = hero_h.min(110.).min(w * 0.42).max(52.);
        let cx = w * 0.5;
        let cy = top + hero_h * 0.5;

        // Flanking translucent album sleeves
        let ghost = side * 0.76;
        for dir in [-1.0_f32, 1.0_f32] {
            let gx = cx + dir * (side * 0.72);
            let gr = [gx - ghost * 0.5, cy - ghost * 0.5, gx + ghost * 0.5, cy + ghost * 0.5];
            c.round(gr, 12., self.ink, 24, false, false);
            c.round(gr, 12., self.accent_color(), 22, true, false);
        }
        // Main center album art
        let art_r = [cx - side * 0.5, cy - side * 0.5, cx + side * 0.5, cy + side * 0.5];
        c.soft_shadow(art_r, 14., 34., 12., 5.);
        self.rounded_cover(c, self.playback.art.as_deref().unwrap_or(""), art_r, 14.);

        let ty = art_r[3] + 6.;
        c.text_medium(self.track_title(), [pad, ty, w - pad, ty + 18.], 13.5, self.ink, 1);
        c.text(&self.track_subtitle(), [pad, ty + 18., w - pad, ty + 34.], 11., false, self.muted, 1);

        self.draw_seek_bar(c, [pad, seek_y, w - pad, seek_y + seek_h], true);
        self.draw_control_deck(c, pad, controls_y, w - pad * 2., controls_h);
    }

    /// Classic Orbit layout: circular rotating album art surrounded by an orbital progress ring.
    unsafe fn draw_orbit(&mut self, c: &Canvas, w: f32, h: f32) {
        let pad = 16.;
        let top = 42.;
        let controls_h = 42.;
        let seek_h = 24.;
        let controls_y = h - pad - controls_h + 6.;
        let seek_y = controls_y - seek_h - 4.;
        let hero_h = (seek_y - top - 6.).max(64.);
        let side = hero_h.min((w - pad * 2.) * 0.42).min(126.).max(64.);
        let cx = pad + side * 0.5 + 4.;
        let cy = top + hero_h * 0.5;
        let rad = side * 0.5;

        // Outer orbital ring
        c.round([cx - rad - 5., cy - rad - 5., cx + rad + 5., cy + rad + 5.], rad + 5., self.accent_color(), 75, true, false);
        let orb_x = cx + self.spin_angle.cos() * (rad + 5.);
        let orb_y = cy + self.spin_angle.sin() * (rad + 5.);
        c.round([orb_x - 3.5, orb_y - 3.5, orb_x + 3.5, orb_y + 3.5], 3.5, self.accent_color(), 250, false, false);
        self.rounded_cover(c, self.playback.art.as_deref().unwrap_or(""), [cx - rad, cy - rad, cx + rad, cy + rad], rad);

        let tx = cx + rad + 16.;
        let tw = (w - pad - tx).max(60.);
        let title_y = cy - 24.;
        let title = self.track_title().to_string();
        let (l1, l2) = split_two_lines(&title, tw, 15.);
        c.text_medium(&l1, [tx, title_y, tx + tw, title_y + 20.], 15., self.ink, 0);
        let ay = if let Some(l2) = l2 {
            c.text_medium(&l2, [tx, title_y + 18., tx + tw, title_y + 38.], 15., self.ink, 0);
            title_y + 40.
        } else {
            title_y + 22.
        };
        c.text(&self.track_subtitle(), [tx, ay, tx + tw, ay + 18.], 11.5, false, self.muted, 0);

        self.draw_seek_bar(c, [pad, seek_y, w - pad, seek_y + seek_h], true);
        self.draw_control_deck(c, pad, controls_y, w - pad * 2., controls_h);
    }

    /// Classic Disc CD layout: metallic CD jewel disc peeking beside crisp metadata.
    unsafe fn draw_disc(&mut self, c: &Canvas, w: f32, h: f32) {
        let pad = 16.;
        let top = 42.;
        let controls_h = 42.;
        let seek_h = 24.;
        let controls_y = h - pad - controls_h + 6.;
        let seek_y = controls_y - seek_h - 4.;
        let hero_h = (seek_y - top - 6.).max(64.);
        let side = hero_h.min((w - pad * 2.) * 0.42).min(126.).max(64.);
        let dy = top + (hero_h - side) * 0.5;
        let disc_cx = pad + side * 0.5 + 10.;
        let disc_cy = dy + side * 0.5;
        let rad = side * 0.5;

        // Metallic iridescent CD ring peeking to the right of the sleeve
        c.round([disc_cx - rad + 12., disc_cy - rad + 2., disc_cx + rad + 12., disc_cy + rad - 2.], rad, 0xe8ecf2, 165, false, false);
        c.round([disc_cx + 4., disc_cy - 8., disc_cx + 20., disc_cy + 8.], 8., 0x20242c, 220, false, false);
        // Square album sleeve
        let art_r = [pad, dy, pad + side, dy + side];
        c.soft_shadow(art_r, 12., 28., 10., 4.);
        self.rounded_cover(c, self.playback.art.as_deref().unwrap_or(""), art_r, 12.);

        let tx = art_r[2] + 22.;
        let tw = (w - pad - tx).max(60.);
        let title_y = dy + (side - 48.).max(0.) * 0.4;
        let title = self.track_title().to_string();
        let (l1, l2) = split_two_lines(&title, tw, 15.);
        c.text_medium(&l1, [tx, title_y, tx + tw, title_y + 20.], 15., self.ink, 0);
        let ay = if let Some(l2) = l2 {
            c.text_medium(&l2, [tx, title_y + 18., tx + tw, title_y + 38.], 15., self.ink, 0);
            title_y + 40.
        } else {
            title_y + 22.
        };
        c.text(&self.track_subtitle(), [tx, ay, tx + tw, ay + 18.], 11.5, false, self.muted, 0);

        self.draw_seek_bar(c, [pad, seek_y, w - pad, seek_y + seek_h], true);
        self.draw_control_deck(c, pad, controls_y, w - pad * 2., controls_h);
    }

    /// Ultra-compact horizontal Mini Pill layout (`>= 168 × 96` DIP).
    unsafe fn draw_compact(&mut self, c: &Canvas, w: f32, h: f32) {
        let pad = 12.;
        let top = 36.;
        let body_h = (h - top - 16.).max(40.);
        let art_side = body_h.min(54.).max(36.);
        let art_y = top + (body_h - art_side) * 0.5;
        let art_r = [pad, art_y, pad + art_side, art_y + art_side];

        c.soft_shadow(art_r, 10., 22., 8., 3.);
        self.rounded_cover(c, self.playback.art.as_deref().unwrap_or(""), art_r, 10.);

        // Transport cluster on the right.
        let btn_s = 30.;
        let show_skip = w >= 244.;
        let controls_w = if show_skip { btn_s * 3. + 8. } else { btn_s };
        let cx0 = w - pad - controls_w;
        let cy = art_y + art_side * 0.5;
        let live = self.playback.available;

        if show_skip {
            self.media_button(
                c,
                [cx0, cy - btn_s * 0.5, cx0 + btn_s, cy + btn_s * 0.5],
                Action::Previous,
                live && self.playback.can_previous,
                false,
            );
            let px = cx0 + btn_s + 4.;
            self.media_button(
                c,
                [px, cy - 17., px + 34., cy + 17.],
                Action::Toggle,
                true,
                false,
            );
            let nx = px + 38.;
            self.media_button(
                c,
                [nx, cy - btn_s * 0.5, nx + btn_s, cy + btn_s * 0.5],
                Action::Next,
                live && self.playback.can_next,
                false,
            );
        } else {
            self.media_button(
                c,
                [cx0, cy - 16., cx0 + 32., cy + 16.],
                Action::Toggle,
                true,
                false,
            );
        }

        // Metadata in middle.
        let tx = art_r[2] + 10.;
        let tw = (cx0 - tx - 8.).max(36.);
        let title_y = art_y + (art_side - 34.).max(0.) * 0.5;
        c.text_medium(
            self.track_title(),
            [tx, title_y, tx + tw, title_y + 18.],
            13.,
            self.ink,
            0,
        );
        c.text(
            &self.track_subtitle(),
            [tx, title_y + 18., tx + tw, title_y + 34.],
            11.,
            false,
            self.muted,
            0,
        );

        // Hairline seek bar along the bottom edge.
        self.draw_seek_bar(c, [pad, h - 12., w - pad, h - 4.], false);
    }

    unsafe fn draw_seek_bar(&mut self, c: &Canvas, r: [f32; 4], show_times: bool) {
        let hover = self.hover == Some(Action::Seek) || self.pressed == Some(Action::Seek);
        let bar_h = if hover { 5.5 } else { 4.0 };
        let bar_y = if show_times {
            r[1] + 5.
        } else {
            (r[1] + r[3] - bar_h) * 0.5
        };
        let track = [r[0], bar_y, r[2], bar_y + bar_h];
        let pos = self.live_position();
        let dur = self.playback.duration;
        let frac = if dur > 0.5 {
            (pos / dur).clamp(0., 1.) as f32
        } else {
            0.
        };

        // Background track + filled accent bar.
        c.round(track, bar_h * 0.5, self.ink, 42, false, false);
        let fill_w = ((track[2] - track[0]) * frac).max(if frac > 0.005 { bar_h } else { 0. });
        if fill_w > 0.5 {
            c.round(
                [track[0], track[1], track[0] + fill_w, track[3]],
                bar_h * 0.5,
                self.accent_color(),
                245,
                false,
                false,
            );
        }
        if hover && dur > 0.5 {
            let kx = track[0] + fill_w;
            let ky = (track[1] + track[3]) * 0.5;
            c.round([kx - 5.5, ky - 5.5, kx + 5.5, ky + 5.5], 5.5, 0xffffff, 255, false, false);
        }

        if show_times {
            let ty = track[3] + 3.;
            let left_str = model::time(pos);
            let right_str = format_remaining(pos, dur);
            c.text(&left_str, [r[0], ty, r[0] + 56., ty + 14.], 10., false, self.muted, 0);
            c.text(&right_str, [r[2] - 58., ty, r[2], ty + 14.], 10., false, self.muted, 2);
        }

        if self.playback.available && dur > 0.5 {
            self.seek_track = Some([r[0], bar_y - 7., r[2], bar_y + bar_h + 7.]);
        }
    }

    unsafe fn draw_control_deck(&mut self, c: &Canvas, x: f32, y: f32, w: f32, h: f32) {
        let cy = y + h * 0.5;
        let cx = x + w * 0.5;
        let live = self.playback.available;

        // Center primary transport: Previous · Play/Pause · Next
        let play_r = 19.;
        let skip_r = 15.;
        let gap = 10.;
        self.media_button(
            c,
            [cx - play_r, cy - play_r, cx + play_r, cy + play_r],
            Action::Toggle,
            true,
            false,
        );
        let prev_cx = cx - play_r - gap - skip_r;
        self.media_button(
            c,
            [prev_cx - skip_r, cy - skip_r, prev_cx + skip_r, cy + skip_r],
            Action::Previous,
            live && self.playback.can_previous,
            false,
        );
        let next_cx = cx + play_r + gap + skip_r;
        self.media_button(
            c,
            [next_cx - skip_r, cy - skip_r, next_cx + skip_r, cy + skip_r],
            Action::Next,
            live && self.playback.can_next,
            false,
        );

        // Left side: Shuffle & Repeat (when width >= 278 DIP).
        if w >= 246. {
            let small_r = 12.5;
            let shuf_cx = x + small_r;
            self.media_button(
                c,
                [shuf_cx - small_r, cy - small_r, shuf_cx + small_r, cy + small_r],
                Action::Shuffle,
                live && self.can_shuffle,
                self.shuffle_active == Some(true),
            );
            if w >= 286. {
                let rep_cx = shuf_cx + small_r * 2. + 4.;
                if rep_cx + small_r < prev_cx - skip_r - 4. {
                    self.media_button(
                        c,
                        [rep_cx - small_r, cy - small_r, rep_cx + small_r, cy + small_r],
                        Action::Repeat,
                        live && self.can_repeat,
                        self.repeat_mode != smtc::RepeatMode::None,
                    );
                }
            }
        }

        // Right side: Mute button + compact inline Volume slider.
        let right_space = (x + w) - (next_cx + skip_r + 6.);
        if right_space >= 26. {
            let vol_slider_w = if right_space >= 74. {
                (right_space - 30.).min(62.)
            } else {
                0.
            };
            let mute_r = 12.5;
            let mute_cx = x + w - vol_slider_w - mute_r - if vol_slider_w > 0. { 4. } else { 0. };
            self.media_button(
                c,
                [mute_cx - mute_r, cy - mute_r, mute_cx + mute_r, cy + mute_r],
                Action::Mute,
                true,
                self.volume_muted,
            );
            if vol_slider_w > 0. {
                let vx0 = mute_cx + mute_r + 4.;
                let vx1 = x + w;
                let vh = 4.0;
                let vt = [vx0, cy - vh * 0.5, vx1, cy + vh * 0.5];
                c.round(vt, 2., self.ink, 40, false, false);
                let frac = if self.volume_muted {
                    0.
                } else {
                    (self.volume_pct / 100.).clamp(0., 1.)
                };
                let fw = (vx1 - vx0) * frac;
                if fw > 0.5 {
                    c.round([vx0, vt[1], vx0 + fw, vt[3]], 2., self.ink, 225, false, false);
                }
                self.volume_track = Some([vx0 - 2., cy - 11., vx1 + 2., cy + 11.]);
            }
        }
    }

    unsafe fn draw_volume_hud(&self, c: &Canvas, w: f32, h: f32) {
        let label = if self.volume_muted {
            crate::locale::tr("Muted", "Đã tắt tiếng").to_string()
        } else {
            format!("{}%", self.volume_pct.round() as i32)
        };
        let pw = 76.;
        let ph = 24.;
        let r = [(w - pw) * 0.5, h - ph - 10., (w + pw) * 0.5, h - 10.];
        c.round(r, 12., 0x14171f, 220, false, false);
        c.round(r, 12., 0xffffff, 48, true, false);
        c.text_medium(&label, [r[0], r[1] + 4., r[2], r[3] - 3.], 11., 0xffffff, 1);
    }
}

/// Splits a long song title into at most 2 clean lines based on approximate width
/// so Vietnamese titles never get chopped to 6 characters.
fn split_two_lines(text: &str, max_width: f32, font_size: f32) -> (String, Option<String>) {
    let approx_chars = ((max_width / (font_size * 0.54)).floor() as usize).max(10);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= approx_chars {
        return (text.to_string(), None);
    }
    // Prefer breaking at the last whitespace before `approx_chars`.
    let split_at = chars[..approx_chars]
        .iter()
        .rposition(|c| c.is_whitespace())
        .filter(|&idx| idx >= approx_chars / 2)
        .unwrap_or(approx_chars);
    let first: String = chars[..split_at].iter().collect();
    let rest: String = chars[split_at..].iter().collect();
    let rest = rest.trim_start().to_string();
    if rest.is_empty() {
        (first.trim_end().to_string(), None)
    } else {
        (first.trim_end().to_string(), Some(rest))
    }
}
