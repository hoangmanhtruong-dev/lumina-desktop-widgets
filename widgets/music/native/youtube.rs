//! Opens YouTube in the user's own browser (Cốc Cốc or Chrome). Playback is
//! then read and controlled through that tab's Windows media session (SMTC);
//! no browser profile, extension or account is touched.
use std::path::{Path, PathBuf};

pub const URL: &str = "https://www.youtube.com/";
/// Settings values: pick automatically, or always one browser.
pub const BROWSERS: [&str; 3] = ["auto", "coccoc", "chrome"];

fn install_paths(browser: &str) -> Vec<PathBuf> {
    let segments: &[&str] = match browser {
        "coccoc" => &["CocCoc", "Browser", "Application", "browser.exe"],
        "chrome" => &["Google", "Chrome", "Application", "chrome.exe"],
        _ => return vec![],
    };
    ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "LOCALAPPDATA"]
        .iter()
        .filter_map(|var| std::env::var_os(var))
        .map(|root| segments.iter().fold(PathBuf::from(root), |p, s| p.join(s)))
        .collect()
}

/// Browser named by a media session's source ("Cốc Cốc", "Chrome"), if any.
pub fn browser_of_source(source: &str) -> Option<&'static str> {
    let lower = source.to_lowercase();
    if lower.contains("cốc cốc") || lower.contains("coccoc") {
        Some("coccoc")
    } else if lower.contains("chrome") {
        Some("chrome")
    } else {
        None
    }
}

/// The browser to open: the setting when it is installed; on auto, the one
/// already playing, then Cốc Cốc, then Chrome. `None` uses the default browser.
pub fn pick(setting: &str, playing_source: &str, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let find = |b: &str| install_paths(b).into_iter().find(|p| exists(p));
    let order: Vec<&str> = match setting {
        "coccoc" => vec!["coccoc", "chrome"],
        "chrome" => vec!["chrome", "coccoc"],
        _ => {
            let mut order = vec![];
            if let Some(b) = browser_of_source(playing_source) {
                order.push(b);
            }
            order.extend(["coccoc", "chrome"]);
            order
        }
    };
    order.into_iter().find_map(find)
}

pub fn open(setting: &str, playing_source: &str) {
    use crate::model::wide;
    use std::ptr::null;
    let exe = pick(setting, playing_source, Path::is_file);
    unsafe {
        let (file, params) = match &exe {
            Some(exe) => (wide(exe), Some(wide(URL))),
            None => (wide(URL), None),
        };
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            file.as_ptr(),
            params.as_ref().map_or(null(), |p| p.as_ptr()),
            null(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
    crate::logger::info(
        "music",
        format!("open YouTube in {}", exe.as_deref().map_or("default browser".into(), |p| p.display().to_string())),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_the_playing_browser_then_coc_coc_then_chrome() {
        let only = |name: &'static str| move |p: &Path| p.to_string_lossy().to_lowercase().contains(name);
        let both = |p: &Path| {
            let s = p.to_string_lossy().to_lowercase();
            s.contains("coccoc") || s.contains("chrome")
        };
        let is = |p: Option<PathBuf>, exe: &str| p.is_some_and(|p| p.ends_with(exe));
        // Auto: Cốc Cốc first, unless Chrome is the one playing.
        assert!(is(pick("auto", "", both), "browser.exe"));
        assert!(is(pick("auto", "Chrome", both), "chrome.exe"));
        assert!(is(pick("auto", "Cốc Cốc", both), "browser.exe"));
        // A fixed choice wins; falls back to the other when not installed.
        assert!(is(pick("chrome", "Cốc Cốc", both), "chrome.exe"));
        assert!(is(pick("coccoc", "", only("chrome")), "chrome.exe"));
        // Neither installed: the default browser.
        assert!(pick("auto", "", |_| false).is_none());
        assert_eq!(browser_of_source("Spotify"), None);
    }
}
