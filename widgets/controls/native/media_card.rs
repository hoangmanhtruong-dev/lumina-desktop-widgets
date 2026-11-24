//! Drawing of the Now Playing card, shared by every Control Center design.
//! The caller paints the card's material background; this paints the content
//! and returns the button regions.
use super::media::{MediaSession, Snapshot, THUMB_PX};
use crate::render::{Canvas, Image};
use std::{cell::RefCell, collections::HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MediaHit {
    Previous,
    Toggle,
    Next,
    Switch,
    /// The progress bar (click to jump).
    Seek,
    /// The artwork (brings the playing app or tab to the front).
    Open,
}
fn clock(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Colours of the hosting card.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub ink: u32,
    pub accent: u32,
    pub radius: f32,
}

/// Images created on the widget thread (GDI+ objects are thread-bound).
#[derive(Default)]
pub(super) struct Images(RefCell<HashMap<String, Image>>);
impl Images {
    fn with(&self, key: &str, make: impl FnOnce() -> Option<Image>, draw: impl FnOnce(&Image)) {
        let mut cache = self.0.borrow_mut();
        if !cache.contains_key(key) {
            if let Some(image) = make() {
                if cache.len() >= 48 {
                    cache.clear();
                }
                cache.insert(key.to_owned(), image);
            }
        }
        if let Some(image) = cache.get(key) {
            draw(image);
        }
    }
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

const PLAY: &str = r#"<path d="M7 4.5v15a1 1 0 0 0 1.5.86l12.5-7.5a1 1 0 0 0 0-1.72L8.5 3.64A1 1 0 0 0 7 4.5z" fill="currentColor"/>"#;
const PAUSE: &str = r#"<rect x="6" y="4" width="4" height="16" rx="1.2" fill="currentColor"/><rect x="14" y="4" width="4" height="16" rx="1.2" fill="currentColor"/>"#;
const PREVIOUS: &str = r#"<path d="M18 5.5v13a1 1 0 0 1-1.55.83L7.5 13.2a1.4 1.4 0 0 1 0-2.4l8.95-6.13A1 1 0 0 1 18 5.5z" fill="currentColor"/><path d="M5 5v14"/>"#;
const NEXT: &str = r#"<path d="M6 5.5v13a1 1 0 0 0 1.55.83l8.95-6.13a1.4 1.4 0 0 0 0-2.4L7.55 4.67A1 1 0 0 0 6 5.5z" fill="currentColor"/><path d="M19 5v14"/>"#;
const NOTE: &str = r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#;

fn icon(body: &str, color: u32, px: u32) -> Option<Image> {
    let color = format!("#{:02x}{:02x}{:02x}", color & 255, (color >> 8) & 255, (color >> 16) & 255);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" color="{color}">{}</svg>"#,
        body.replace("currentColor", &color)
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(px as f32 / 24., px as f32 / 24.),
        &mut pixmap.as_mut(),
    );
    Image::from_rgba(px, px, pixmap.data().to_vec())
}
fn draw_icon(cv: &Canvas, images: &Images, name: &str, body: &str, r: [f32; 4], color: u32, dpi: f32, opacity: f32) {
    let px = ((r[2] - r[0]) * dpi * 2.).ceil().max(1.) as u32;
    images.with(
        &format!("icon:{name}:{color:06x}:{px}"),
        || icon(body, color, px),
        |image| cv.image_alpha(image, r, opacity),
    );
}
fn draw_thumb(cv: &Canvas, images: &Images, session: &MediaSession, r: [f32; 4], look: Look, dpi: f32, opacity: f32) {
    if let Some(thumb) = &session.thumb {
        images.with(
            &format!("thumb:{}", thumb.key),
            || Image::from_rgba(THUMB_PX, THUMB_PX, thumb.rgba.as_ref().clone()),
            |image| cv.image_alpha(image, r, opacity),
        );
    } else {
        cv.round(r, 12., look.ink, (26. * opacity) as u8, false, false);
        let pad = (r[2] - r[0]) * 0.28;
        draw_icon(cv, images, "note", NOTE, [r[0] + pad, r[1] + pad, r[2] - pad, r[3] - pad], look.ink, dpi, 0.55 * opacity);
    }
}
fn subtitle(session: &MediaSession) -> String {
    match (session.artist.is_empty(), session.app.is_empty()) {
        (false, false) => format!("{} · {}", session.artist, session.app),
        (false, true) => session.artist.clone(),
        (true, _) => session.app.clone(),
    }
}
/// Area the equaliser at (`x`, `base`) can cover.
pub(super) fn bars_rect(x: f32, base: f32) -> [f32; 4] {
    [x - 1., base - 14., x + 14., base + 1.]
}
/// Three equaliser bars; still when motion is reduced.
pub(super) fn draw_bars(cv: &Canvas, x: f32, base: f32, color: u32, phase_ms: f64, still: bool) {
    for (i, (speed, offset)) in [(0.0062, 0.0), (0.0081, 1.7), (0.0055, 3.1)].into_iter().enumerate() {
        let level = if still {
            [0.55, 0.9, 0.4][i]
        } else {
            0.35 + 0.65 * (0.5 + 0.5 * (phase_ms * speed + offset).sin()) as f32
        };
        let h = 4. + 9. * level;
        let bx = x + i as f32 * 5.;
        cv.round([bx, base - h, bx + 3., base], 1.5, color, 235, false, false);
    }
}
fn button(
    cv: &Canvas,
    images: &Images,
    hit: MediaHit,
    r: [f32; 4],
    look: Look,
    dpi: f32,
    state: (Option<MediaHit>, Option<MediaHit>),
    enabled: bool,
    primary: bool,
    glyph: (&str, &str),
    hits: &mut Vec<(MediaHit, [f32; 4])>,
) {
    let pressed = enabled && state.1 == Some(hit);
    let hovered = enabled && state.0 == Some(hit);
    // Pressed buttons shrink to 96 %.
    let r = if pressed {
        let (cx, cy, k) = ((r[0] + r[2]) / 2., (r[1] + r[3]) / 2., 0.96);
        [cx - (cx - r[0]) * k, cy - (cy - r[1]) * k, cx + (r[2] - cx) * k, cy + (r[3] - cy) * k]
    } else {
        r
    };
    let radius = (r[2] - r[0]) / 2.;
    let fg = if primary {
        cv.round(r, radius, look.accent, if enabled { 235 } else { 110 }, false, false);
        if hovered {
            cv.round(r, radius, 0xffffff, 40, false, false);
        }
        if crate::contrast::luminance(look.accent) > 0.55 { 0x241c18 } else { 0xffffff }
    } else {
        if hovered || pressed {
            cv.round(r, radius, look.ink, if pressed { 46 } else { 26 }, false, false);
        }
        look.ink
    };
    let inset = (r[2] - r[0]) * if primary { 0.28 } else { 0.24 };
    draw_icon(
        cv,
        images,
        glyph.0,
        glyph.1,
        [r[0] + inset, r[1] + inset, r[2] - inset, r[3] - inset],
        fg,
        dpi,
        if enabled { 1. } else { 0.4 },
    );
    if enabled {
        hits.push((hit, r));
    }
}

/// Draws the card content into `r`. `previous` is the track being faded out
/// and how much of it is still visible (0–1). With `bars` set, the moving
/// equaliser is left out and its anchor (x, baseline) stored there, so the
/// caller can draw and refresh it on its own.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    cv: &Canvas,
    r: [f32; 4],
    snapshot: &Snapshot,
    previous: Option<(&MediaSession, f32)>,
    images: &Images,
    look: Look,
    state: (Option<MediaHit>, Option<MediaHit>),
    dpi: f32,
    phase_ms: f64,
    still: bool,
    mut bars_out: Option<&mut Option<(f32, f32)>>,
) -> Vec<(MediaHit, [f32; 4])> {
    let mut hits = vec![];
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    let Some(session) = snapshot.current() else {
        // Nothing playing: a quiet one-line card.
        let s = (h - 20.).clamp(16., 22.);
        let iy = (r[1] + r[3] - s) / 2.;
        draw_icon(cv, images, "note", NOTE, [r[0] + 16., iy, r[0] + 16. + s, iy + s], look.ink, dpi, 0.45);
        cv.text_alpha(
            crate::locale::tr("Nothing playing", "Không có gì đang phát"),
            [r[0] + 26. + s, r[1], r[2] - 12., r[3]],
            13.,
            false,
            look.ink,
            0,
            185,
        );
        return hits;
    };
    if let Some(thumb) = &session.thumb {
        // Tint the card towards the cover's average colour.
        cv.round(r, look.radius, thumb.average, 44, false, false);
    }
    let fade_in = previous.map_or(1., |(_, a)| 1. - a);
    let strip = h < 90.;
    let pad = if strip { 8. } else { 14. };
    let thumb_size = if strip { (h - 2. * pad).max(16.) } else { 56. };
    let thumb = [r[0] + pad, r[1] + pad, r[0] + pad + thumb_size, r[1] + pad + thumb_size];
    if let Some((old, alpha)) = previous {
        draw_thumb(cv, images, old, thumb, look, dpi, alpha);
    }
    draw_thumb(cv, images, session, thumb, look, dpi, fade_in);
    hits.push((MediaHit::Open, thumb));

    let several = snapshot.sessions.len() > 1 && !strip;
    let mut text_right = r[2] - pad;
    if several {
        let b = [r[2] - 44., r[1] + 10., r[2] - 10., r[1] + 38.];
        let hovered = state.0 == Some(MediaHit::Switch) || state.1 == Some(MediaHit::Switch);
        cv.round(b, 14., look.ink, if hovered { 40 } else { 18 }, false, false);
        cv.text_weighted(
            &format!("{}/{}", snapshot.active + 1, snapshot.sessions.len()),
            b,
            12.,
            600,
            look.ink,
            1,
        );
        hits.push((MediaHit::Switch, b));
        text_right = b[0] - 6.;
    }
    if strip {
        // Thumb · title/app · play (· next when wide enough).
        let play = [r[2] - pad - 34., (r[1] + r[3]) / 2. - 17., r[2] - pad, (r[1] + r[3]) / 2. + 17.];
        let next = [play[0] - 32., play[1] + 3., play[0] - 4., play[3] - 3.];
        let wide = w >= 220.;
        let glyph = if session.playing { ("pause", PAUSE) } else { ("play", PLAY) };
        button(cv, images, MediaHit::Toggle, play, look, dpi, state, session.can_toggle, true, glyph, &mut hits);
        if wide {
            button(cv, images, MediaHit::Next, next, look, dpi, state, session.can_next, false, ("next", NEXT), &mut hits);
        }
        let tx = thumb[2] + 10.;
        let right = if wide { next[0] } else { play[0] } - 6.;
        let two_lines = h >= 44.;
        let title_rect = if two_lines {
            [tx, r[1] + pad - 1., right, (r[1] + r[3]) / 2. + 1.]
        } else {
            [tx, r[1], right, r[3]]
        };
        cv.text_weighted(&session.title, title_rect, 13., 600, look.ink, 0);
        if two_lines {
            cv.text_alpha(&subtitle(session), [tx, (r[1] + r[3]) / 2., right, r[3] - pad + 1.], 12., false, look.ink, 0, 200);
        }
        return hits;
    }

    // Title, artist · app, equaliser.
    let tx = thumb[2] + 12.;
    let bars = session.playing;
    let title_right = text_right - if bars { 22. } else { 0. };
    let title_rect = [tx, r[1] + 16., title_right, r[1] + 38.];
    let sub_rect = [tx, r[1] + 39., text_right, r[1] + 58.];
    if let Some((old, alpha)) = previous {
        cv.text_alpha(&old.title, title_rect, 14., true, look.ink, 0, (255. * alpha) as u8);
        cv.text_alpha(&subtitle(old), sub_rect, 12., false, look.ink, 0, (205. * alpha) as u8);
    }
    cv.text_alpha(&session.title, title_rect, 14., true, look.ink, 0, (255. * fade_in) as u8);
    cv.text_alpha(&subtitle(session), sub_rect, 12., false, look.ink, 0, (205. * fade_in) as u8);
    if bars {
        match bars_out.as_deref_mut() {
            Some(out) if !still => *out = Some((title_right + 6., r[1] + 33.)),
            _ => draw_bars(cv, title_right + 6., r[1] + 33., look.accent, phase_ms, still),
        }
    }

    // Previous · play/pause · next, centred.
    let cx = (r[0] + r[2]) / 2.;
    // Below the text on tall cards; lifted on shorter ones so the progress bar keeps clear.
    let has_timeline = session.duration > 1.;
    let cy = (r[1] + 94.).min(r[3] - 26. - if has_timeline { 6. } else { 0. });
    let gap = if w < 200. { 40. } else { 50. };
    let small = |x: f32| [x - 17., cy - 17., x + 17., cy + 17.];
    button(cv, images, MediaHit::Previous, small(cx - gap), look, dpi, state, session.can_previous, false, ("previous", PREVIOUS), &mut hits);
    let glyph = if session.playing { ("pause", PAUSE) } else { ("play", PLAY) };
    button(cv, images, MediaHit::Toggle, [cx - 20., cy - 20., cx + 20., cy + 20.], look, dpi, state, session.can_toggle, true, glyph, &mut hits);
    button(cv, images, MediaHit::Next, small(cx + gap), look, dpi, state, session.can_next, false, ("next", NEXT), &mut hits);

    // Progress, when the app reports a timeline.
    if has_timeline {
        let bar = [r[0] + pad, r[3] - 10., r[2] - pad, r[3] - 6.];
        let seeking = state.0 == Some(MediaHit::Seek) && session.can_seek;
        let bar_draw = if seeking { [bar[0], bar[1] - 1., bar[2], bar[3] + 1.] } else { bar };
        cv.round(bar_draw, 3., look.ink, if seeking { 60 } else { 40 }, false, false);
        let done = (session.position() / session.duration).clamp(0., 1.) as f32;
        if done > 0. {
            cv.round([bar_draw[0], bar_draw[1], bar_draw[0] + (bar_draw[2] - bar_draw[0]) * done, bar_draw[3]], 3., look.accent, 230, false, false);
        }
        // Elapsed / total at the ends, clear of the centred buttons.
        if w >= 260. {
            let y = [r[3] - 25., r[3] - 12.];
            cv.text_alpha(&clock(session.position()), [bar[0], y[0], bar[0] + 48., y[1]], 11., false, look.ink, 0, 190);
            cv.text_alpha(&clock(session.duration), [bar[2] - 48., y[0], bar[2], y[1]], 11., false, look.ink, 2, 190);
        }
        if session.can_seek {
            hits.push((MediaHit::Seek, [bar[0], r[3] - 12., bar[2], r[3] - 1.]));
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_glyphs_render() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        for body in [PLAY, PAUSE, PREVIOUS, NEXT, NOTE] {
            assert!(icon(body, 0xffffff, 48).is_some());
        }
    }
}
