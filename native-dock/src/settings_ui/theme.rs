//! Design tokens of the settings windows (macOS Sequoia Liquid Frosted Glass).
//! Colors are Win32 `COLORREF`s (`0x00BBGGRR`).

/// Resolved colours for one theme + accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub light: bool,
    pub surface: u32,
    pub sidebar: u32,
    pub card: u32,
    pub card_hover: u32,
    pub card_pressed: u32,
    pub control: u32,
    pub control_hover: u32,
    pub well: u32,
    /// Hairline colour and its alpha (card edges, row dividers, window edge).
    pub stroke: u32,
    pub stroke_alpha: u8,
    /// Strong outline: unchecked tracks, slider rails.
    pub strong: u32,
    pub ink: u32,
    pub dim: u32,
    pub accent: u32,
    pub on_accent: u32,
}

const DARK_ACCENT_FALLBACK: u32 = 0xff840a; // Apple System Blue #0A84FF in 0x00BBGGRR
const LIGHT_ACCENT_FALLBACK: u32 = 0xff7a00; // Apple System Blue #007AFF in 0x00BBGGRR
const ON_ACCENT_DARK: u32 = 0x1e140a;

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
            surface: 0xfaf6f4,      // #F4F6FA crisp cool alabaster
            sidebar: 0xf2ece8,      // #E8ECF2 frosted sidebar tint
            card: 0xffffff,         // Pure white grouped glass card
            card_hover: 0xfcf9f7,
            card_pressed: 0xf4efec,
            control: 0xf5f1ee,
            control_hover: 0xebe5e1,
            well: 0xe6e0dc,
            stroke: 0x281e18,
            stroke_alpha: 20,
            strong: 0x9c9088,
            ink: 0x241c18,          // Deep crisp slate ink
            dim: 0x7c7068,
            accent,
            on_accent,
        }
    } else {
        Palette {
            light,
            surface: 0x231914,      // #141923 macOS Sequoia Deep Midnight Glass
            sidebar: 0x1c1410,      // #10141C deeper frosted sidebar rail
            card: 0x32251e,         // #1E2532 elevated translucent slate card
            card_hover: 0x3c2d25,   // #252D3C hover sheen
            card_pressed: 0x2a1f19, // #191F2A active press
            control: 0x403128,      // #283140 pill/button surface
            control_hover: 0x4d3b31,// #313B4D control hover
            well: 0x19120e,         // #0E1219 recessed segmented/template well
            stroke: 0xffffff,
            stroke_alpha: 22,
            strong: 0x8e7f74,
            ink: 0xfbf8f6,          // Crisp snow-white ink
            dim: 0xb6a89e,          // Soft cool-silver secondary label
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
            color = mix(color, 0, 0.16);
        } else if !light && l < 0.32 {
            color = mix(color, 0xffffff, 0.16);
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

pub fn system_palette() -> Palette {
    if cfg!(test) {
        palette(false, None)
    } else {
        palette(system_light(), crate::accent::system_accent())
    }
}

/// Overlay alphas of the ink colour (hover/press washes, rings).
pub mod alpha {
    pub const HOVER: u8 = 16;
    pub const PRESSED: u8 = 28;
    pub const PINNED: u8 = 24;
    pub const RAIL: u8 = 110;
    pub const FOCUS: u8 = 230;
    pub const SCROLL_THUMB: u8 = 140;
    pub const INFO_FILL: u8 = 36;
    pub const INFO_STROKE: u8 = 115;
}

pub mod radius {
    pub const WINDOW: f32 = 18.;
    pub const CARD: f32 = 14.;
    pub const WIDGET_CARD: f32 = 14.;
    pub const CONTROL: f32 = 9.;
    pub const SEGMENTS: f32 = 10.;
    pub const TOGGLE: f32 = 12.;
    pub const FOCUS: f32 = 10.;
    pub const SCROLL_THUMB: f32 = 3.;
}

/// Font sizes in DIPs and weights.
pub mod text {
    pub const TITLE: f32 = 15.;
    pub const PAGE_TITLE: f32 = 23.;
    pub const BADGE: f32 = 10.;
    pub const SUBTITLE: f32 = 12.;
    pub const GROUP: f32 = 12.5;
    pub const LABEL: f32 = 13.5;
    pub const HINT: f32 = 11.5;
    pub const VALUE: f32 = 12.5;
    pub const CONTROL: f32 = 12.5;
    pub const NOTE: f32 = 11.5;
    pub const TILE: f32 = 12.;
    pub const REGULAR: u16 = 400;
    pub const SEMIBOLD: u16 = 600;
}

/// Window and row geometry in DIPs.
pub mod metrics {
    pub const DEFAULT_WIDTH: f32 = 456.;
    pub const DEFAULT_HEIGHT: f32 = 600.;
    pub const MIN_WIDTH: f32 = 420.;
    pub const MIN_HEIGHT: f32 = 360.;
    pub const HEADER: f32 = 50.;
    pub const FOOTER: f32 = 10.;
    pub const END_PADDING: f32 = 24.;
    pub const CONTENT_START: f32 = 82.;
    pub const PAGE_CONTENT_START: f32 = 118.;
    pub const PAGED_WIDTH: f32 = 900.;
    pub const PAGED_HEIGHT: f32 = 670.;
    pub const NAV_WIDE_MIN: f32 = 720.;
    pub const NAV_WIDE: f32 = 232.;
    pub const NAV_RAIL: f32 = 60.;
    pub const NAV_ITEM_HEIGHT: f32 = 40.;
    pub const NAV_ITEM_GAP: f32 = 4.;
    pub const ROW_INSET: f32 = 22.;
    pub const CARD_PAD: f32 = 16.;
    pub const ROW_GAP: f32 = 8.;
    pub const SECTION_GAP: f32 = 14.;
    pub const SECTION_HEIGHT: f32 = 32.;
    pub const WIDGET_CARD_HEIGHT: f32 = 116.;
    pub const WIDGET_CARD_GAP: f32 = 10.;
    pub const CARD_TWO_COLUMNS: f32 = 520.;
    pub const CHOICES_TWO_COLUMNS: f32 = 480.;
    pub const TOGGLE_WIDTH: f32 = 42.;
    pub const TOGGLE_HEIGHT: f32 = 24.;
    pub const CHIP_HEIGHT: f32 = 36.;
    pub const CHIP_GAP: f32 = 8.;
    pub const TEMPLATE_HEIGHT: f32 = 112.;
    pub const TEMPLATE_GAP: f32 = 10.;
    pub const SEGMENT_HEIGHT: f32 = 32.;
    pub const SLIDER_MAX_WIDTH: f32 = 210.;
    pub const SLIDER_VALUE_WIDTH: f32 = 50.;
    pub const RESIZE_BORDER: i32 = 8;
    pub const CAPTION: i32 = 20;
    pub const WHEEL_STEP: f32 = 72.;
    pub const PAGE_STEP: f32 = 240.;
}

pub mod motion {
    pub const TOGGLE_MS: f64 = 170.;
    pub const TOGGLE_CURVE: [f32; 4] = [0.2, 0.8, 0.2, 1.];
}
