use std::sync::atomic::{AtomicU8, Ordering};

static PREFERENCE: AtomicU8 = AtomicU8::new(0);

pub(crate) fn set_preference(value: &str) {
    PREFERENCE.store(match value { "en" => 1, "vi" => 2, _ => 0 }, Ordering::Relaxed);
}

pub(crate) fn vietnamese() -> bool {
    match PREFERENCE.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => unsafe {
            windows_sys::Win32::Globalization::GetUserDefaultUILanguage() & 0x03ff == 0x2a
        },
    }
}

pub(crate) fn tr<'a>(english: &'a str, vietnamese_text: &'a str) -> &'a str {
    if vietnamese() { vietnamese_text } else { english }
}
