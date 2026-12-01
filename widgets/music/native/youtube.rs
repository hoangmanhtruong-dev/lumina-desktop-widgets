//! Opens YouTube Music (or searches directly on music.youtube.com) in the
//! user's own browser (Cốc Cốc, Chrome, Edge, or default browser) asynchronously
//! so the UI thread never stalls.
use std::path::{Path, PathBuf};

pub const URL: &str = "https://music.youtube.com/";
/// Settings values: pick automatically, or always one browser.
pub const BROWSERS: [&str; 4] = ["auto", "coccoc", "chrome", "edge"];

fn install_paths(browser: &str) -> Vec<PathBuf> {
    let segments: &[&str] = match browser {
        "coccoc" => &["CocCoc", "Browser", "Application", "browser.exe"],
        "chrome" => &["Google", "Chrome", "Application", "chrome.exe"],
        "edge" => &["Microsoft", "Edge", "Application", "msedge.exe"],
        _ => return vec![],
    };
    ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "LOCALAPPDATA"]
        .iter()
        .filter_map(|var| std::env::var_os(var))
        .map(|root| segments.iter().fold(PathBuf::from(root), |p, s| p.join(s)))
        .collect()
}

/// Browser named by a media session's source ("Cốc Cốc", "Chrome", "Edge"), if any.
pub fn browser_of_source(source: &str) -> Option<&'static str> {
    let lower = source.to_lowercase();
    if lower.contains("cốc cốc") || lower.contains("coccoc") {
        Some("coccoc")
    } else if lower.contains("chrome") {
        Some("chrome")
    } else if lower.contains("edge") || lower.contains("msedge") {
        Some("edge")
    } else {
        None
    }
}

/// Builds a UTF-8 percent-encoded YouTube Music search URL.
pub fn search_url(query: &str) -> String {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return URL.to_string();
    }
    let mut encoded = String::with_capacity(trimmed.len() * 2);
    for b in trimmed.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(*b as char);
            }
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{:02X}", b)),
        }
    }
    format!("https://music.youtube.com/search?q={encoded}")
}

/// The browser to open: the setting when it is installed; on auto, the one
/// already playing, then Cốc Cốc, Chrome, Edge. `None` uses the default browser.
pub fn pick(setting: &str, playing_source: &str, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let find = |b: &str| install_paths(b).into_iter().find(|p| exists(p));
    let order: Vec<&str> = match setting {
        "coccoc" => vec!["coccoc", "chrome", "edge"],
        "chrome" => vec!["chrome", "coccoc", "edge"],
        "edge" => vec!["edge", "chrome", "coccoc"],
        _ => {
            let mut order = vec![];
            if let Some(b) = browser_of_source(playing_source) {
                order.push(b);
            }
            order.extend(["coccoc", "chrome", "edge"]);
            order
        }
    };
    order.into_iter().find_map(find)
}

fn open_url_async(setting: &str, playing_source: &str, url: String) {
    let setting = setting.to_owned();
    let playing_source = playing_source.to_owned();
    let _ = std::thread::Builder::new()
        .name("lumen-ytm-open".into())
        .spawn(move || {
            use crate::model::wide;
            use std::ptr::null;
            let exe = pick(&setting, &playing_source, Path::is_file);
            unsafe {
                let (file, params) = match &exe {
                    Some(exe) => (wide(exe), Some(wide(&url))),
                    None => (wide(&url), None),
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
                format!(
                    "open {} in {}",
                    url,
                    exe.as_deref()
                        .map_or("default browser".into(), |p| p.display().to_string())
                ),
            );
        });
}

pub fn open(setting: &str, playing_source: &str) {
    open_url_async(setting, playing_source, URL.to_string());
}

pub fn search(setting: &str, playing_source: &str, query: &str) {
    open_url_async(setting, playing_source, search_url(query));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_playing_browser_then_coc_coc_then_chrome() {
        let only = |name: &'static str| {
            move |p: &Path| p.to_string_lossy().to_lowercase().contains(name)
        };
        let both = |p: &Path| {
            let s = p.to_string_lossy().to_lowercase();
            s.contains("coccoc") || s.contains("chrome")
        };
        let is = |p: Option<PathBuf>, exe: &str| p.is_some_and(|p| p.ends_with(exe));
        assert!(is(pick("auto", "", both), "browser.exe"));
        assert!(is(pick("auto", "Chrome", both), "chrome.exe"));
        assert!(is(pick("auto", "Cốc Cốc", both), "browser.exe"));
        assert!(is(pick("chrome", "Cốc Cốc", both), "chrome.exe"));
        assert!(is(pick("coccoc", "", only("chrome")), "chrome.exe"));
        assert!(is(pick("edge", "", only("edge")), "msedge.exe"));
        assert!(pick("auto", "", |_| false).is_none());
        assert_eq!(browser_of_source("Spotify"), None);
    }

    #[test]
    fn builds_utf8_search_url_for_vietnamese_queries() {
        assert_eq!(search_url("   "), "https://music.youtube.com/");
        assert_eq!(
            search_url("Sơn Tùng MTP"),
            "https://music.youtube.com/search?q=S%C6%A1n+T%C3%B9ng+MTP"
        );
        assert_eq!(
            search_url("lo-fi beats"),
            "https://music.youtube.com/search?q=lo-fi+beats"
        );
    }
}
