//! Design tokens of the settings windows (Fluent-style cards). Colors are
//! Win32 `COLORREF`s (`0x00BBGGRR`). Every literal the settings shell paints
//! with lives here, so a visual refresh changes this file, not the drawing code.

/// Resolved colours for one theme + accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub light: bool,
    pub surface: u32,
    pub card: u32,
    pub card_hover: u32,
    pub card_pressed: u32,
    pub control: u32,
    pub control_hover: u32,
    pub well: u32,
    /// Hairline colour and its alpha (card edges, window edge).
    pub stroke: u32,
    pub stroke_alpha: u8,
    /// Strong outline: unchecked toggles, slider rails.
    pub strong: u32,
    pub ink: u32,
    pub dim: u32,
    pub accent: u32,
    pub on_accent: u32,
}

const DARK_ACCENT_FALLBACK: u32 = 0xffc24c; // #4CC2FF
const LIGHT_ACCENT_FALLBACK: u32 = 0xc06700; // #0067C0
const ON_ACCENT_DARK: u32 = 0x241a0b; // #0B1A24

/// Builds the palette for a theme. `accent` is the raw Windows accent; it is
/// lightened (dark theme) or darkened (light theme) until it reads clearly on
/// the surface and keeps legible text on top of it.
pub fn palette(light: bool, accent: Option<u32>) -> Palette {
    let accent = match accent {
        Some(raw) => tune_accent(raw, light),
        None if light => LIGHT_ACCENT_FALLBACK,
        None => DARK_ACCENT_FALLBACK,
    };
    let on_accent = if crate::contrast::luminance(accent) > 0.35 {
        ON_ACCENT_DARK
    } else {
        0xffffff
    };
    if light {
        Palette {
            light,
            surface: 0xf3f3f3,
            card: 0xffffff,
            card_hover: 0xf9f9f9,
            card_pressed: 0xf3f3f3,
            control: 0xfbfbfb,
            control_hover: 0xf0f0f0,
            well: 0xe8e8e8,
            stroke: 0x000000,
            stroke_alpha: 22,
            strong: 0x7a736f,
            ink: 0x1b1b1b,
            dim: 0x635c58,
            accent,
            on_accent,
        }
    } else {
        Palette {
            light,
            surface: 0x24201e,
            card: 0x2f2a27,
            card_hover: 0x36302d,
            card_pressed: 0x2b2724,
            control: 0x3a3330,
            control_hover: 0x423b38,
            well: 0x1c1917,
            stroke: 0xffffff,
            stroke_alpha: 18,
            strong: 0x9d948e,
            ink: 0xf6f4f3,
            dim: 0xb8afa9,
            accent,
            on_accent,
        }
    }
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let x = ((a >> shift) & 255) as f32;
        let y = ((b >> shift) & 255) as f32;
        ((x + (y - x) * t).round() as u32) << shift
    };
    channel(0) | channel(8) | channel(16)
}
fn tune_accent(raw: u32, light: bool) -> u32 {
    let luminance = crate::contrast::luminance;
    let mut color = raw & 0xffffff;
    for _ in 0..10 {
        let l = luminance(color);
        if light && l > 0.16 {
            color = mix(color, 0, 0.15);
        } else if !light && l < 0.32 {
            color = mix(color, 0xffffff, 0.15);
        } else {
            break;
        }
    }
    color
}

/// Windows "app mode" (Settings › Personalization › Colors).
pub fn system_light() -> bool {
    unsafe {
        use windows_sys::Win32::System::Registry::*;
        let subkey =
            crate::model::wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let name = crate::model::wide("AppsUseLightTheme");
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut _ as *mut _,
            &mut size,
        ) == 0
            && data != 0
    }
}
/// Palette that follows the Windows theme and accent (fixed dark in tests so
/// pixel snapshots do not depend on the machine).
pub fn system_palette() -> Palette {
    if cfg!(test) {
        palette(false, None)
    } else {
        palette(system_light(), crate::accent::system_accent())
    }
}

/// Overlay alphas of the ink colour (hover/press washes, rings).
pub mod alpha {
    pub const HOVER: u8 = 14;
    pub const PRESSED: u8 = 26;
    pub const PINNED: u8 = 20;
    pub const RAIL: u8 = 140;
    pub const FOCUS: u8 = 230;
    pub const SCROLL_THUMB: u8 = 150;
    pub const INFO_FILL: u8 = 34;
    pub const INFO_STROKE: u8 = 110;
}

pub mod radius {
    pub const WINDOW: f32 = 14.;
    pub const CARD: f32 = 8.;
    pub const WIDGET_CARD: f32 = 10.;
    pub const CONTROL: f32 = 6.;
    pub const SEGMENTS: f32 = 8.;
    pub const TOGGLE: f32 = 10.;
    pub const FOCUS: f32 = 9.;
    pub const SCROLL_THUMB: f32 = 2.;
}

/// Font sizes in DIPs and weights.
pub mod text {
    pub const TITLE: f32 = 16.;
    pub const PAGE_TITLE: f32 = 24.;
    pub const BADGE: f32 = 10.;
    pub const SUBTITLE: f32 = 12.;
    pub const GROUP: f32 = 14.;
    pub const LABEL: f32 = 14.;
    pub const HINT: f32 = 12.;
    pub const VALUE: f32 = 13.;
    pub const CONTROL: f32 = 13.;
    pub const NOTE: f32 = 12.;
    pub const TILE: f32 = 12.;
    pub const REGULAR: u16 = 400;
    pub const SEMIBOLD: u16 = 600;
}

/// Window and row geometry in DIPs.
pub mod metrics {
    pub const DEFAULT_WIDTH: f32 = 568.;
    pub const DEFAULT_HEIGHT: f32 = 668.;
    pub const MIN_WIDTH: f32 = 420.;
    pub const MIN_HEIGHT: f32 = 360.;
    /// Height of the fixed title bar; scrolled content is clipped below it.
    pub const HEADER: f32 = 48.;
    /// Bottom inset where scrolled content is clipped.
    pub const FOOTER: f32 = 8.;
    /// Extra space below the last row.
    pub const END_PADDING: f32 = 20.;
    /// Top of the first row, below the subtitle.
    pub const CONTENT_START: f32 = 80.;
    /// Top of the first row of a paged window, below the page title + description.
    pub const PAGE_CONTENT_START: f32 = 116.;
    /// Default size of a paged (navigation) window.
    pub const PAGED_WIDTH: f32 = 880.;
    pub const PAGED_HEIGHT: f32 = 660.;
    /// Window width from which the navigation shows labels; narrower shows an icon rail.
    pub const NAV_WIDE_MIN: f32 = 720.;
    pub const NAV_WIDE: f32 = 220.;
    pub const NAV_RAIL: f32 = 56.;
    pub const NAV_ITEM_HEIGHT: f32 = 36.;
    pub const NAV_ITEM_GAP: f32 = 4.;
    /// Window edge to card edge.
    pub const ROW_INSET: f32 = 20.;
    /// Card edge to its content.
    pub const CARD_PAD: f32 = 16.;
    /// Gap between consecutive cards.
    pub const ROW_GAP: f32 = 4.;
    /// Extra space above a group heading.
    pub const SECTION_GAP: f32 = 12.;
    pub const SECTION_HEIGHT: f32 = 36.;
    pub const WIDGET_CARD_HEIGHT: f32 = 112.;
    pub const WIDGET_CARD_GAP: f32 = 10.;
    pub const CARD_TWO_COLUMNS: f32 = 520.;
    pub const CHOICES_TWO_COLUMNS: f32 = 480.;
    pub const TOGGLE_WIDTH: f32 = 40.;
    pub const TOGGLE_HEIGHT: f32 = 20.;
    pub const CHIP_HEIGHT: f32 = 34.;
    pub const CHIP_GAP: f32 = 6.;
    pub const TEMPLATE_HEIGHT: f32 = 104.;
    pub const TEMPLATE_GAP: f32 = 8.;
    pub const SEGMENT_HEIGHT: f32 = 32.;
    pub const SLIDER_MAX_WIDTH: f32 = 220.;
    pub const SLIDER_VALUE_WIDTH: f32 = 48.;
    pub const RESIZE_BORDER: i32 = 8;
    pub const CAPTION: i32 = 20;
    pub const WHEEL_STEP: f32 = 72.;
    pub const PAGE_STEP: f32 = 240.;
}

/// Motion timings in milliseconds.
pub mod motion {
    pub const TOGGLE_MS: f64 = 160.;
    pub const TOGGLE_CURVE: [f32; 4] = [0.2, 0.8, 0.2, 1.];
}
