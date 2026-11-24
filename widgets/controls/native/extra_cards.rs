//! App volume and Quick toggles cards: drawing, dragging and their workers'
//! updates. Geometry matches `model::extra_height`.
use super::{
    mixer::{self, AppAudio},
    quick::{self, Switch, SWITCHES},
    Action, State,
};
use crate::render::Canvas;
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::InvalidateRect,
};

const ROW: f32 = 36.;
const TITLE: f32 = 40.;

/// Rows of the App volume card: (mute target, slider track, percent).
pub(super) fn app_rows(r: [f32; 4], count: usize) -> Vec<([f32; 4], [f32; 4], [f32; 4])> {
    let w = r[2] - r[0];
    let strip = r[3] - r[1] < TITLE + ROW;
    let (top, n) = if strip {
        ((r[1] + r[3] - ROW) / 2., count.min(1))
    } else {
        let fit = ((r[3] - r[1] - TITLE - 4.) / ROW).floor().max(0.) as usize;
        (r[1] + TITLE, count.min(fit).min(mixer::MAX_APPS))
    };
    let name_w = (w * 0.34).clamp(64., 120.);
    (0..n)
        .map(|i| {
            let y = top + i as f32 * ROW;
            let mute = [r[0] + 10., y + 4., r[0] + 14. + 20. + name_w, y + ROW - 4.];
            let track = [mute[2] + 8., y + 4., r[2] - 48., y + ROW - 4.];
            let pct = [r[2] - 46., y, r[2] - 12., y + ROW];
            (mute, track, pct)
        })
        .collect()
}
/// Tiles of the Quick toggles card.
pub(super) fn toggle_tiles(r: [f32; 4]) -> [[f32; 4]; 3] {
    let gap = 8.;
    let pad = if r[3] - r[1] < 64. { 6. } else { 10. };
    let tw = ((r[2] - r[0]) - 2. * pad - 2. * gap) / 3.;
    std::array::from_fn(|i| {
        let x = r[0] + pad + i as f32 * (tw + gap);
        [x, r[1] + pad, x + tw, r[3] - pad]
    })
}
fn on_accent(accent: u32) -> u32 {
    if crate::contrast::luminance(accent) > 0.55 {
        0x1c1814
    } else {
        0xffffff
    }
}

impl State {
    /// Polls the workers only while their cards are on screen.
    pub(super) unsafe fn sync_extra_workers(&mut self, apps_shown: bool, toggles_shown: bool) {
        if apps_shown != self.apps_polling {
            self.apps_polling = apps_shown;
            if let Some(m) = &self.mixer {
                m.set_active(apps_shown);
            }
        }
        if toggles_shown != self.quick_polling {
            self.quick_polling = toggles_shown;
            if let Some(q) = &self.quick {
                q.set_active(toggles_shown);
            }
        }
    }
    pub(super) unsafe fn on_apps_changed(&mut self) {
        let Some(latest) = self.mixer.as_ref().and_then(|m| m.rx.try_iter().last()) else {
            return;
        };
        let rows = |a: &[AppAudio]| a.len().clamp(1, mixer::MAX_APPS);
        let resized = rows(&latest) != rows(&self.apps);
        let dragging = self.app_drag.as_ref().map(|(k, _)| k.clone());
        let mut latest = latest;
        // The hand wins over echoes of our own changes while dragging.
        if let Some(key) = dragging {
            if let (Some(new), Some(old)) = (
                latest.iter_mut().find(|a| a.key == key),
                self.apps.iter().find(|a| a.key == key),
            ) {
                new.volume = old.volume;
            }
        }
        self.apps = latest;
        if resized {
            self.fit_height();
        }
        InvalidateRect(self.hwnd, std::ptr::null(), 0);
    }
    pub(super) unsafe fn on_quick_changed(&mut self) {
        let Some(q) = &self.quick else { return };
        for message in q.rx.try_iter().collect::<Vec<_>>() {
            match message {
                Ok(state) => self.quick_state = state,
                Err(e) => self.error = e,
            }
        }
        InvalidateRect(self.hwnd, std::ptr::null(), 0);
    }
    pub(super) fn toggle_switch(&mut self, i: usize) {
        let Some(&switch) = SWITCHES.get(i) else { return };
        let Some(on) = self.quick_state.get(switch) else { return };
        // Flip now; the worker publishes the confirmed state.
        self.quick_state.set(switch, !on);
        if let Some(q) = &self.quick {
            q.set(switch, !on);
        }
    }
    pub(super) fn toggle_app_mute(&mut self, i: usize) {
        let Some(app) = self.apps.get_mut(i) else { return };
        app.muted = !app.muted;
        if let Some(m) = &self.mixer {
            m.set_mute(&app.key, app.muted);
        }
    }
    fn app_value_at(track: [f32; 4], x: f32) -> f32 {
        ((x - track[0] - 6.) / (track[2] - track[0] - 12.).max(1.) * 100.).clamp(0., 100.)
    }
    pub(super) fn begin_app_drag(&mut self, i: usize, p: POINT) {
        let track = self.hits.iter().find_map(|(a, r)| match a {
            Action::AppSlider(_, j) if *j == i => Some(*r),
            _ => None,
        });
        let (Some(track), Some(app)) = (track, self.apps.get(i)) else { return };
        self.app_drag = Some((app.key.clone(), track));
        self.app_drag_sent = Instant::now() - Duration::from_secs(1);
        self.move_app_drag(p);
    }
    pub(super) fn move_app_drag(&mut self, p: POINT) {
        let Some((key, track)) = self.app_drag.clone() else { return };
        let v = Self::app_value_at(track, p.x as f32 / self.dpi).round();
        if let Some(app) = self.apps.iter_mut().find(|a| a.key == key) {
            if (app.volume - v).abs() < 0.5 {
                return;
            }
            app.volume = v;
            if app.muted && v > 0. {
                app.muted = false;
                if let Some(m) = &self.mixer {
                    m.set_mute(&key, false);
                }
            }
        }
        // ~60 changes a second are plenty; the release always sends the last.
        if self.app_drag_sent.elapsed() >= Duration::from_millis(16) {
            self.app_drag_sent = Instant::now();
            if let Some(m) = &self.mixer {
                m.set_volume(&key, v);
            }
        }
    }
    pub(super) fn end_app_drag(&mut self) {
        if let Some((key, _)) = self.app_drag.take() {
            if let (Some(app), Some(m)) = (self.apps.iter().find(|a| a.key == key), &self.mixer) {
                m.set_volume(&key, app.volume);
            }
        }
    }

    pub(super) unsafe fn draw_apps(&mut self, cv: &Canvas, r: [f32; 4], index: usize, ink: u32, accent: u32) {
        let strip = r[3] - r[1] < TITLE + ROW;
        if !strip {
            cv.text_weighted(
                crate::locale::tr("App volume", "Âm lượng ứng dụng"),
                [r[0] + 14., r[1] + 10., r[2] - 14., r[1] + 32.],
                13.,
                650,
                ink,
                0,
            );
        }
        let rows = app_rows(r, self.apps.len());
        if self.apps.is_empty() {
            let y = if strip { r[1] } else { r[1] + TITLE };
            cv.text_alpha(
                crate::locale::tr("No app is playing sound", "Chưa có ứng dụng nào phát âm thanh"),
                [r[0] + 14., y, r[2] - 14., if strip { r[3] } else { y + ROW }],
                12.,
                false,
                ink,
                0,
                170,
            );
            return;
        }
        for (i, (mute, track, pct)) in rows.into_iter().enumerate() {
            let app = self.apps[i].clone();
            let mute_action = Action::AppMute(index, i);
            let slider_action = Action::AppSlider(index, i);
            let hovered = self.hover == Some(mute_action);
            if self.pressed == Some(mute_action) {
                cv.round(mute, 10., ink, 46, false, false);
            } else if hovered {
                cv.round(mute, 10., ink, 26, false, false);
            }
            let kind = if app.muted || app.volume < 0.5 { super::Kind::Mute } else { super::Kind::Volume };
            let cy = (mute[1] + mute[3]) / 2.;
            self.icons.draw(self.dpi, cv, kind, mute[0] + 4., cy - 8., 16., ink, !app.muted);
            cv.text_alpha(
                &app.name,
                [mute[0] + 24., mute[1], mute[2] - 2., mute[3]],
                12.,
                app.active,
                ink,
                0,
                if app.muted { 120 } else if app.active { 245 } else { 200 },
            );
            // Slim track with a round thumb.
            let mid = (track[1] + track[3]) / 2.;
            let line = [track[0] + 6., mid - 2.5, track[2] - 6., mid + 2.5];
            cv.round(line, 2.5, ink, 40, false, false);
            let t = (app.volume / 100.).clamp(0., 1.);
            let x = line[0] + (line[2] - line[0]) * t;
            let fill = if app.muted { ink } else { accent };
            if t > 0. {
                cv.round([line[0], line[1], x, line[3]], 2.5, fill, if app.muted { 90 } else { 235 }, false, false);
            }
            let dragging = self.app_drag.as_ref().is_some_and(|(k, _)| *k == app.key);
            let knob = if dragging || self.hover == Some(slider_action) { 8. } else { 6.5 };
            cv.round([x - knob, mid - knob, x + knob, mid + knob], knob, 0xffffff, 245, false, false);
            cv.round([x - knob, mid - knob, x + knob, mid + knob], knob, fill, 120, true, false);
            cv.text_alpha(&format!("{}%", app.volume.round()), pct, 11., false, ink, 2, 200);
            self.hits.push((mute_action, mute));
            self.hits.push((slider_action, track));
        }
    }

    pub(super) unsafe fn draw_toggles(&mut self, cv: &Canvas, r: [f32; 4], index: usize, ink: u32, accent: u32) {
        let tiles = toggle_tiles(r);
        for (i, switch) in SWITCHES.into_iter().enumerate() {
            let t = tiles[i];
            let state = self.quick_state.get(switch);
            let on = state == Some(true);
            let action = Action::Quick(index, i);
            let radius = ((t[3] - t[1]) / 2.).min(14.);
            if on {
                cv.round(t, radius, accent, 235, false, false);
            } else {
                cv.round(t, radius, ink, if state.is_some() { 20 } else { 10 }, false, false);
            }
            if state.is_some() {
                if self.pressed == Some(action) {
                    cv.round(t, radius, if on { 0x000000 } else { ink }, 40, false, false);
                } else if self.hover == Some(action) {
                    cv.round(t, radius, 0xffffff, 40, false, false);
                }
                self.hits.push((action, t));
            }
            let fg = if on { on_accent(accent) } else { ink };
            let alpha = if state.is_some() { 240 } else { 110 };
            let tall = t[3] - t[1] >= 44.;
            let (glyph_c, label_r) = if tall {
                ([(t[0] + t[2]) / 2., t[1] + (t[3] - t[1]) * 0.36], [t[0] + 4., t[3] - 20., t[2] - 4., t[3] - 4.])
            } else {
                ([t[0] + 16., (t[1] + t[3]) / 2.], [t[0] + 28., t[1], t[2] - 4., t[3]])
            };
            glyph(cv, switch, glyph_c, fg, alpha);
            cv.text_alpha(switch.label(), label_r, 11., on, fg, if tall { 1 } else { 0 }, alpha);
        }
    }
}

/// Small line glyphs: Wi‑Fi arcs, the Bluetooth rune, a crescent moon.
fn glyph(cv: &Canvas, switch: Switch, c: [f32; 2], color: u32, alpha: u8) {
    let arc = |r: f32, from: f32, to: f32, center: [f32; 2]| -> Vec<(f32, f32)> {
        (0..=16)
            .map(|k| {
                let a = (from + (to - from) * k as f32 / 16.).to_radians();
                (center[0] + r * a.cos(), center[1] + r * a.sin())
            })
            .collect()
    };
    match switch {
        Switch::Wifi => {
            let base = [c[0], c[1] + 6.];
            for r in [4.5, 8.5, 12.5] {
                cv.line(&arc(r, 225., 315., base), color, alpha, 1.8);
            }
            cv.round([base[0] - 1.6, base[1] - 1.6, base[0] + 1.6, base[1] + 1.6], 1.6, color, alpha, false, false);
        }
        Switch::Bluetooth => {
            let (x, y) = (c[0], c[1]);
            cv.line(
                &[(x - 5., y - 4.), (x + 5., y + 4.), (x, y + 9.), (x, y - 9.), (x + 5., y - 4.), (x - 5., y + 4.)],
                color,
                alpha,
                1.8,
            );
        }
        Switch::Dark => {
            let mut pts = arc(8., 300., 60. + 360., c);
            pts.extend(arc(6.2, 50. + 360., 310., [c[0] + 3.5, c[1] - 2.]));
            pts.push(pts[0]);
            cv.line(&pts, color, alpha, 1.8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
        a[0] < b[2] - 0.01 && b[0] < a[2] - 0.01 && a[1] < b[3] - 0.01 && b[1] < a[3] - 0.01
    }
    #[test]
    fn app_rows_fit_the_card_and_never_overlap() {
        for apps in 1..=mixer::MAX_APPS {
            let h = super::super::model::extra_height(super::super::Kind::Apps, apps, false).unwrap();
            for w in [240., 334., 520.] {
                let r = [18., 60., 18. + w, 60. + h];
                let rows = app_rows(r, apps);
                assert_eq!(rows.len(), apps, "every app gets a row at the card's own height");
                for (i, (m, t, p)) in rows.iter().enumerate() {
                    for a in [m, t, p] {
                        assert!(a[0] >= r[0] && a[2] <= r[2] && a[1] >= r[1] && a[3] <= r[3], "{w} {apps}: {a:?} in {r:?}");
                    }
                    assert!(!overlap(*m, *t) && !overlap(*t, *p), "{w}: row {i}");
                    if let Some((m2, _, _)) = rows.get(i + 1) {
                        assert!(!overlap(*m, *m2));
                    }
                }
            }
        }
        // Strip (single-row) card: one app row centred.
        assert_eq!(app_rows([0., 60., 260., 116.], 3).len(), 1);
    }
    #[test]
    fn toggle_tiles_split_the_card() {
        let r = [18., 60., 352., 136.];
        let t = toggle_tiles(r);
        assert!(!overlap(t[0], t[1]) && !overlap(t[1], t[2]));
        assert!(t[0][0] >= r[0] && t[2][2] <= r[2] + 0.01);
        assert!(t[0][2] - t[0][0] >= 90.);
    }
}
