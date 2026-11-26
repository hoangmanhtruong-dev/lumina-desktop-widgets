//! High-DPI 2x anti-aliased SVG icon & vector graphic renderer with per-thread LRU cache.
//! Eliminates jagged GDI+ stick-figure lines and inconsistent emojis across Desktop Mode.
use crate::render::Image;
use std::cell::RefCell;

thread_local! {
    static SVG_CACHE: RefCell<Vec<(String, u32, u32, Image)>> = const { RefCell::new(Vec::new()) };
}

fn hex(color: u32) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        color & 255,
        (color >> 8) & 255,
        (color >> 16) & 255
    )
}

/// Renders an arbitrary SVG document to a premultiplied `Image` at `(w, h)` physical pixels.
pub fn render_svg(svg: &str, w: u32, h: u32) -> Option<Image> {
    let w = w.max(1);
    let h = h.max(1);
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    let size = tree.size();
    let sx = w as f32 / size.width().max(1.0);
    let sy = h as f32 / size.height().max(1.0);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );
    Image::from_rgba(w, h, pixmap.data().to_vec())
}

/// Renders and caches an SVG icon keyed by `(key, px, color)`.
pub fn draw_icon(
    key: &str,
    px: u32,
    color: u32,
    build_svg: impl FnOnce(&str) -> String,
    draw: impl Fn(&Image),
) {
    let px = px.max(8);
    let found = SVG_CACHE.with(|c| {
        let c = c.borrow();
        if let Some(entry) = c.iter().find(|e| e.0 == key && e.1 == px && e.2 == color) {
            draw(&entry.3);
            true
        } else {
            false
        }
    });
    if found {
        return;
    }
    let col = hex(color);
    let svg = build_svg(&col);
    let Some(img) = render_svg(&svg, px, px) else {
        return;
    };
    draw(&img);
    SVG_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 128 {
            c.remove(0);
        }
        c.push((key.to_owned(), px, color, img));
    });
}

// --- Menu Bar & Dynamic Island crisp SVG builders ---

pub fn svg_lumina_logo(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
        <path d="M12 2.8 L20.4 19.2 Q21 20.4 19.6 20.4 L4.4 20.4 Q3 20.4 3.6 19.2 Z" fill="none" stroke="{col}" stroke-width="2.1" stroke-linejoin="round"/>
        <circle cx="12" cy="14.5" r="2.7" fill="#7c9cff"/>
        </svg>"##
    )
}

pub fn svg_wifi(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">
        <path d="M2.5 8.8a13.5 13.5 0 0 1 19 0"/>
        <path d="M6 12.6a8.8 8.8 0 0 1 12 0"/>
        <path d="M9.5 16.2a4.2 4.2 0 0 1 5 0"/>
        <circle cx="12" cy="19.5" r="1.3" fill="{col}" stroke="none"/>
        </svg>"##
    )
}

pub fn svg_search(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2.1" stroke-linecap="round">
        <circle cx="10.8" cy="10.8" r="6.6"/>
        <path d="M15.8 15.8 L20.5 20.5"/>
        </svg>"##
    )
}

pub fn svg_control_center(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
        <rect x="2.5" y="4.5" width="19" height="6.2" rx="3.1" stroke="{col}" stroke-width="1.7"/>
        <circle cx="18.3" cy="7.6" r="2.1" fill="{col}"/>
        <rect x="2.5" y="13.3" width="19" height="6.2" rx="3.1" stroke="{col}" stroke-width="1.7"/>
        <circle cx="5.7" cy="16.4" r="2.1" fill="{col}"/>
        </svg>"##
    )
}

pub fn svg_media_prev(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{col}">
        <rect x="4.5" y="5.5" width="2.4" height="13" rx="1.2"/>
        <path d="M18.8 6.4c0-.8-.9-1.3-1.6-.9l-8.5 5.6c-.6.4-.6 1.4 0 1.8l8.5 5.6c.7.4 1.6-.1 1.6-.9V6.4z"/>
        </svg>"##
    )
}

pub fn svg_media_next(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{col}">
        <rect x="17.1" y="5.5" width="2.4" height="13" rx="1.2"/>
        <path d="M5.2 6.4c0-.8.9-1.3 1.6-.9l8.5 5.6c.6.4.6 1.4 0 1.8l-8.5 5.6c-.7.4-1.6-.1-1.6-.9V6.4z"/>
        </svg>"##
    )
}

pub fn svg_media_play(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{col}">
        <path d="M7.5 5.4c0-.9 1-1.5 1.8-1l10.2 6.6c.7.5.7 1.5 0 2L9.3 19.6c-.8.5-1.8-.1-1.8-1V5.4z"/>
        </svg>"##
    )
}

pub fn svg_media_pause(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{col}">
        <rect x="6.5" y="5" width="4" height="14" rx="1.5"/>
        <rect x="13.5" y="5" width="4" height="14" rx="1.5"/>
        </svg>"##
    )
}

pub fn svg_music_note(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M9 18V6l11-2v12"/>
        <circle cx="6.5" cy="18" r="2.5" fill="{col}"/>
        <circle cx="17.5" cy="16" r="2.5" fill="{col}"/>
        </svg>"##
    )
}

pub fn svg_close(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2.2" stroke-linecap="round">
        <path d="M7 7 L17 17 M17 7 L7 17"/>
        </svg>"##
    )
}

pub fn svg_volume(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M11 5L6 9H3v6h3l5 4V5z" fill="{col}"/>
        <path d="M15.5 8.5a5 5 0 0 1 0 7"/>
        <path d="M18.5 6a8.5 8.5 0 0 1 0 12"/>
        </svg>"##
    )
}

pub fn svg_volume_mute(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M11 5L6 9H3v6h3l5 4V5z" fill="{col}"/>
        <path d="M16 9l5 6M21 9l-5 6"/>
        </svg>"##
    )
}

pub fn svg_paperclip(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M21.44 11.05l-8.49 8.49a5.5 5.5 0 0 1-7.78-7.78l8.49-8.49a3.5 3.5 0 0 1 4.95 4.95l-8.49 8.49a1.5 1.5 0 0 1-2.12-2.12l7.78-7.78"/>
        </svg>"##
    )
}

pub fn svg_calendar_small(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <rect x="3.5" y="5" width="17" height="15.5" rx="2.5"/>
        <path d="M8 3v4M16 3v4M3.5 10h17"/>
        </svg>"##
    )
}

pub fn svg_bell(col: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{col}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/>
        <path d="M13.73 21a2 2 0 0 1-3.46 0"/>
        </svg>"##
    )
}

pub fn svg_dock_widgets(_col: &str) -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
    <defs>
      <linearGradient id="wbg" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="#312e81"/>
        <stop offset="100%" stop-color="#1e1b4b"/>
      </linearGradient>
    </defs>
    <rect x="4" y="4" width="56" height="56" rx="14" fill="url(#wbg)" stroke="#ffffff" stroke-opacity="0.2" stroke-width="1.5"/>
    <rect x="14" y="14" width="16" height="16" rx="4.5" fill="#a78bfa"/>
    <rect x="34" y="14" width="16" height="16" rx="4.5" fill="#60a5fa"/>
    <rect x="14" y="34" width="16" height="16" rx="4.5" fill="#34d399"/>
    <rect x="34" y="34" width="16" height="16" rx="4.5" fill="#fbbf24"/>
    </svg>"##
        .into()
}

pub fn svg_dock_tray_peek(_col: &str) -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
    <defs>
      <linearGradient id="tbg" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="#334155"/>
        <stop offset="100%" stop-color="#1e293b"/>
      </linearGradient>
    </defs>
    <rect x="4" y="4" width="56" height="56" rx="14" fill="url(#tbg)" stroke="#ffffff" stroke-opacity="0.22" stroke-width="1.5"/>
    <path d="M20 38L32 25L44 38" fill="none" stroke="#e2e8f0" stroke-width="4.8" stroke-linecap="round" stroke-linejoin="round"/>
    <rect x="22" y="45" width="20" height="3.2" rx="1.6" fill="#60a5fa" fill-opacity="0.85"/>
    </svg>"##
        .into()
}

pub fn svg_timer_ring(frac: f32, col: &str) -> String {
    let frac = frac.clamp(0.0, 1.0);
    let r = 22.0_f32;
    let circ = 2.0 * std::f32::consts::PI * r;
    let dash = circ * frac;
    let gap = (circ - dash).max(0.0);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 56 56">
        <circle cx="28" cy="28" r="{r}" fill="none" stroke="#ffffff24" stroke-width="4.5"/>
        <circle cx="28" cy="28" r="{r}" fill="none" stroke="{col}" stroke-width="4.5" stroke-linecap="round" stroke-dasharray="{dash:.2} {gap:.2}" transform="rotate(-90 28 28)"/>
        </svg>"##
    )
}

// --- High-detail 2x Dock built-in SVG icons ---

pub fn svg_dock_start(_col: &str) -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
    <defs>
      <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="#1e293b"/>
        <stop offset="100%" stop-color="#0f172a"/>
      </linearGradient>
      <linearGradient id="w1" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="#60d5ff"/>
        <stop offset="100%" stop-color="#2294f2"/>
      </linearGradient>
      <linearGradient id="w2" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="#38bdf8"/>
        <stop offset="100%" stop-color="#0284c7"/>
      </linearGradient>
    </defs>
    <rect x="4" y="4" width="56" height="56" rx="14" fill="url(#bg)" stroke="#ffffff" stroke-opacity="0.16" stroke-width="1.5"/>
    <rect x="15" y="15" width="15.5" height="15.5" rx="3" fill="url(#w1)"/>
    <rect x="33.5" y="15" width="15.5" height="15.5" rx="3" fill="url(#w2)"/>
    <rect x="15" y="33.5" width="15.5" height="15.5" rx="3" fill="url(#w2)"/>
    <rect x="33.5" y="33.5" width="15.5" height="15.5" rx="3" fill="#0369a1"/>
    </svg>"##
        .into()
}

pub fn svg_dock_explorer(_col: &str) -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
    <defs>
      <linearGradient id="fback" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="#f59e0b"/>
        <stop offset="100%" stop-color="#d97706"/>
      </linearGradient>
      <linearGradient id="ffront" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="#fde047"/>
        <stop offset="100%" stop-color="#f59e0b"/>
      </linearGradient>
    </defs>
    <path d="M8 18c0-3.3 2.7-6 6-6h13l5 5h18c3.3 0 6 2.7 6 6v25c0 3.3-2.7 6-6 6H14c-3.3 0-6-2.7-6-6V18z" fill="url(#fback)"/>
    <rect x="8" y="22" width="48" height="32" rx="6" fill="url(#ffront)"/>
    <rect x="18" y="47" width="28" height="3" rx="1.5" fill="#92400e" fill-opacity="0.45"/>
    </svg>"##
        .into()
}

pub fn svg_dock_downloads(_col: &str) -> String {
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
    <defs>
      <linearGradient id="dback" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="#0d9488"/>
        <stop offset="100%" stop-color="#0f766e"/>
      </linearGradient>
      <linearGradient id="dfront" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="#5eead4"/>
        <stop offset="100%" stop-color="#14b8a6"/>
      </linearGradient>
    </defs>
    <path d="M8 18c0-3.3 2.7-6 6-6h13l5 5h18c3.3 0 6 2.7 6 6v25c0 3.3-2.7 6-6 6H14c-3.3 0-6-2.7-6-6V18z" fill="url(#dback)"/>
    <rect x="8" y="22" width="48" height="32" rx="6" fill="url(#dfront)"/>
    <path d="M32 29v13m0 0l-6-6m6 6l6-6" fill="none" stroke="#083344" stroke-width="3.6" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"##
        .into()
}

pub fn svg_dock_trash(non_empty: bool) -> String {
    let papers = if non_empty {
        r##"<path d="M21 20l6-5 6 4 7-3 3 4H21z" fill="#e2e8f0"/>"##
    } else {
        ""
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
    <defs>
      <linearGradient id="tbin" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="#e2e8f0"/>
        <stop offset="100%" stop-color="#94a3b8"/>
      </linearGradient>
    </defs>
    {papers}
    <rect x="13" y="16" width="38" height="5.5" rx="2.7" fill="#cbd5e1"/>
    <rect x="25" y="11" width="14" height="4.5" rx="2" fill="#94a3b8"/>
    <path d="M16 23h32l-3.2 31a4.5 4.5 0 0 1-4.5 4H23.7a4.5 4.5 0 0 1-4.5-4L16 23z" fill="url(#tbin)" stroke="#ffffff" stroke-opacity="0.35" stroke-width="1.2"/>
    <path d="M25 29l1.2 22M32 29v22M39 29l-1.2 22" stroke="#475569" stroke-opacity="0.55" stroke-width="2.4" stroke-linecap="round"/>
    </svg>"##
    )
}

// --- Smooth Anti-Aliased SVG Widgets (Battery Ring & Analog Clock Face) ---

pub fn svg_battery_ring(pct: u8, charging: bool, light: bool) -> String {
    let pct = pct.min(100);
    let r = 24.0_f32;
    let circ = 2.0 * std::f32::consts::PI * r;
    let dash = circ * (pct as f32 / 100.0);
    let gap = (circ - dash).max(0.0);
    let track_col = if light { "#00000024" } else { "#ffffff26" };
    let ring_col = if charging {
        "#22c55e"
    } else if pct <= 20 {
        "#ef4444"
    } else {
        "#4ade80"
    };
    let glyph_col = if light { "#1e293b" } else { "#f1f5f9" };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
        <circle cx="32" cy="32" r="{r}" fill="none" stroke="{track_col}" stroke-width="6"/>
        <circle cx="32" cy="32" r="{r}" fill="none" stroke="{ring_col}" stroke-width="6" stroke-linecap="round" stroke-dasharray="{dash:.2} {gap:.2}" transform="rotate(-90 32 32)"/>
        <rect x="22" y="26.5" width="17" height="11" rx="2.5" fill="none" stroke="{glyph_col}" stroke-width="1.8"/>
        <rect x="40" y="29.5" width="2.5" height="5" rx="1" fill="{glyph_col}"/>
        <rect x="24.5" y="29" width="10.5" height="6" rx="1.2" fill="{ring_col}"/>
        </svg>"##
    )
}

pub fn svg_clock_dial() -> String {
    let mut ticks = String::new();
    for i in 0..60 {
        let angle = (i as f32) * 6.0;
        let major = i % 5 == 0;
        let y1 = if major { 7.5 } else { 8.5 };
        let y2 = if major { 13.0 } else { 11.2 };
        let sw = if major { 1.9 } else { 0.9 };
        let col = if major { "#1e293b" } else { "#94a3b8" };
        ticks.push_str(&format!(
            r##"<line x1="64" y1="{y1}" x2="64" y2="{y2}" stroke="{col}" stroke-width="{sw}" stroke-linecap="round" transform="rotate({angle} 64 64)"/>"##
        ));
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">
        <circle cx="64" cy="64" r="59" fill="#f8fafc"/>
        <circle cx="64" cy="64" r="59" fill="none" stroke="#cbd5e1" stroke-width="1.2"/>
        {ticks}
        </svg>"##
    )
}
