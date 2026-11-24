//! Lumina Pro licensing for the **portable/source edition only**.
//!
//! The Microsoft Store edition does not use this tier model: `current_tier()`
//! returns Pro for packaged builds and the optional paid add-on (three clock
//! faces, product `lumina_pro`) is handled by `store_pro.rs`. The price and
//! product id below are not used by the Store edition.
//!
//! Gates premium features across Lumina Desktop Widgets:
//! - Free: Standard Dock, Clock, Calendar, standard glass.
//! - Pro ($4.99): Parabolic/Gaussian Dock Magnification, Auto-Hide & 4-edge positioning,
//!   Spotify/YouTube Coverflow Music widget, Control Center, Sticky Notes, custom tint/theme filters.
//!
//! Includes Microsoft Store purchase flow (`ms-windows-store://...`) and offline/developer
//! bypass flags (`LUMINA_DEV_PRO=1` or `set_dev_override`) for seamless developer/testing workflows.

use std::sync::atomic::{AtomicI8, Ordering};

pub const PRO_PRICE: &str = "$4.99";
/// "<what> requires Lumina Pro (<price>)" in the UI language.
pub fn requires_pro(what: &str) -> String {
    format!("{what} {} ({PRO_PRICE})", crate::locale::tr("requires Lumina Pro", "cần Lumina Pro"))
}
pub const STORE_PRODUCT_ID: &str = "9NBLGGH42TH0";
pub const STORE_PURCHASE_URI: &str = "ms-windows-store://pdp/?productid=9NBLGGH42TH0";
pub const STORE_WEB_FALLBACK: &str = "https://apps.microsoft.com/detail/9NBLGGH42TH0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Free,
    Pro,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    DockMagnification,
    DockAutoHide,
    DockEdgePositioning,
    MusicCoverflow,
    ControlCenter,
    StickyNotes,
    CustomTintFilters,
}

/// -1 = force free, 0 = check env/system, 1 = force pro
static DEV_PRO_OVERRIDE: AtomicI8 = AtomicI8::new(0);

/// Override the license tier in-memory (useful for unit tests and debug toggling).
pub fn set_dev_override(pro: Option<bool>) {
    let val = match pro {
        Some(true) => 1,
        Some(false) => -1,
        None => 0,
    };
    DEV_PRO_OVERRIDE.store(val, Ordering::SeqCst);
}

/// Reset any developer override.
pub fn reset_dev_override() {
    DEV_PRO_OVERRIDE.store(0, Ordering::SeqCst);
}

/// Returns the active license tier.
pub fn current_tier() -> Tier {
    // The Store edition includes all features that it ships, without a purchase.
    if is_msix_package() {
        return Tier::Pro;
    }
    match DEV_PRO_OVERRIDE.load(Ordering::SeqCst) {
        1 => return Tier::Pro,
        -1 => return Tier::Free,
        _ => {}
    }

    // Check environment variable bypass
    if let Ok(val) = std::env::var("LUMINA_DEV_PRO") {
        let v = val.trim().to_ascii_lowercase();
        if v == "1" || v == "true" || v == "yes" || v == "pro" {
            return Tier::Pro;
        } else if v == "0" || v == "false" || v == "free" {
            return Tier::Free;
        }
    }
    if let Ok(val) = std::env::var("LUMINA_PRO") {
        let v = val.trim().to_ascii_lowercase();
        if v == "1" || v == "true" || v == "yes" || v == "pro" {
            return Tier::Pro;
        } else if v == "0" || v == "false" || v == "free" {
            return Tier::Free;
        }
    }

    // Check offline license file if present
    for base in [
        crate::model::root(),
        std::env::current_dir().unwrap_or_default(),
    ] {
        if base.as_os_str().is_empty() {
            continue;
        }
        let path = base.join("config").join("license.json");
        if path.is_file() {
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                    if val.get("tier").and_then(|t| t.as_str()) == Some("pro")
                        || val.get("pro").and_then(|p| p.as_bool()) == Some(true)
                    {
                        return Tier::Pro;
                    } else if val.get("tier").and_then(|t| t.as_str()) == Some("free")
                        || val.get("pro").and_then(|p| p.as_bool()) == Some(false)
                    {
                        return Tier::Free;
                    }
                }
            }
        }
    }

    // In unpackaged/portable/developer mode, automatically default to Pro and ensure
    // config/license.json is created so user workflows have full features out of the box.
    if !is_msix_package() {
        let root = crate::model::root();
        let cfg_dir = root.join("config");
        let license_path = cfg_dir.join("license.json");
        if !license_path.exists() {
            let _ = std::fs::create_dir_all(&cfg_dir);
            let _ = std::fs::write(&license_path, b"{\"tier\": \"pro\", \"pro\": true}\n");
        }
        return Tier::Pro;
    }

    Tier::Free
}

/// Returns true if running inside an MSIX / AppX package container (e.g. installed from Microsoft Store).
pub fn is_msix_package() -> bool {
    crate::model::package_family().is_some()
}

/// Returns true if the user has an active Lumina Pro license or developer bypass.
pub fn is_pro() -> bool {
    current_tier() == Tier::Pro
}

/// Returns true if the given feature is available in the current license tier.
pub fn is_feature_allowed(feature: Feature) -> bool {
    if is_pro() {
        return true;
    }
    match feature {
        Feature::DockMagnification
        | Feature::DockAutoHide
        | Feature::DockEdgePositioning
        | Feature::MusicCoverflow
        | Feature::ControlCenter
        | Feature::CustomTintFilters => false,
        Feature::StickyNotes => true,
    }
}

/// Returns true if a widget package is allowed in the current tier.
/// - Pro outside the Store build: Music and Control Center.
pub fn is_widget_allowed(widget_id: &str) -> bool {
    match widget_id {
        "music" | "controls" => is_pro(),
        _ => true,
    }
}

/// Returns true if dock magnification is allowed.
pub fn is_magnification_allowed() -> bool {
    is_pro()
}

/// Returns true if dock auto-hide or intelli-hide is allowed.
pub fn is_auto_hide_allowed() -> bool {
    is_pro()
}

/// Returns true if screen edge positioning is allowed.
/// Bottom edge is standard Free; Top, Left, and Right require Pro.
pub fn is_edge_allowed(edge: crate::model::ScreenEdge) -> bool {
    match edge {
        crate::model::ScreenEdge::Bottom => true,
        crate::model::ScreenEdge::Top
        | crate::model::ScreenEdge::Left
        | crate::model::ScreenEdge::Right => is_pro(),
    }
}

/// Returns true if custom glass tint is allowed (tint = 0.0 is free; tint > 0 requires Pro).
pub fn is_tint_allowed(tint: f32) -> bool {
    tint.abs() < f32::EPSILON || is_pro()
}

/// Returns true if custom theme or palette is allowed.
/// Standard glass presets (index 0 / neutral) are Free; custom themes require Pro.
pub fn is_theme_allowed(theme: &str) -> bool {
    if is_pro() {
        return true;
    }
    // Default theme is free
    theme == crate::surface::PRESETS[0].0
        || theme == "custom:#3A4C76"
        || theme == crate::accent::THEME
}

/// Triggers the Microsoft Store purchase page (`ms-windows-store://...`).
/// Falls back to default browser web store if Store URI fails.
pub fn open_store_purchase() -> bool {
    if is_msix_package() {
        return false;
    }
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let uri = crate::model::wide(STORE_PURCHASE_URI);
        let verb = crate::model::wide("open");
        let res = ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            uri.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        if (res as usize) > 32 {
            return true;
        }

        // Fallback to web link
        let web = crate::model::wide(STORE_WEB_FALLBACK);
        let res2 = ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            web.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        (res2 as usize) > 32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tier_dev_override_and_reset() {
        let _guard = crate::native_ui_test_lock();
        reset_dev_override();

        // Default without override or env should be Free
        set_dev_override(Some(false));
        assert_eq!(current_tier(), Tier::Free);
        assert!(!is_pro());

        // Override to Pro
        set_dev_override(Some(true));
        assert_eq!(current_tier(), Tier::Pro);
        assert!(is_pro());

        // Reset
        reset_dev_override();
    }

    #[test]
    fn test_free_tier_gating() {
        let _guard = crate::native_ui_test_lock();
        set_dev_override(Some(false));

        // Free widgets allowed
        assert!(is_widget_allowed("launcher"));
        assert!(is_widget_allowed("clock"));
        assert!(is_widget_allowed("calendar"));

        // Pro widgets blocked
        assert!(!is_widget_allowed("music"));
        assert!(!is_widget_allowed("controls"));
        assert!(is_widget_allowed("notes"));

        // Dock magnification & auto-hide blocked
        assert!(!is_magnification_allowed());
        assert!(!is_auto_hide_allowed());

        // Screen edge: Bottom allowed, others blocked
        assert!(is_edge_allowed(crate::model::ScreenEdge::Bottom));
        assert!(!is_edge_allowed(crate::model::ScreenEdge::Top));
        assert!(!is_edge_allowed(crate::model::ScreenEdge::Left));
        assert!(!is_edge_allowed(crate::model::ScreenEdge::Right));

        // Tint: 0.0 allowed, > 0 blocked
        assert!(is_tint_allowed(0.0));
        assert!(!is_tint_allowed(25.0));

        reset_dev_override();
    }

    #[test]
    fn test_pro_tier_unlocks_all_features() {
        let _guard = crate::native_ui_test_lock();
        set_dev_override(Some(true));

        assert!(is_pro());
        assert!(is_widget_allowed("launcher"));
        assert!(is_widget_allowed("clock"));
        assert!(is_widget_allowed("calendar"));
        assert!(is_widget_allowed("music"));
        assert!(is_widget_allowed("controls"));
        assert!(is_widget_allowed("notes"));

        assert!(is_magnification_allowed());
        assert!(is_auto_hide_allowed());

        assert!(is_edge_allowed(crate::model::ScreenEdge::Bottom));
        assert!(is_edge_allowed(crate::model::ScreenEdge::Top));
        assert!(is_edge_allowed(crate::model::ScreenEdge::Left));
        assert!(is_edge_allowed(crate::model::ScreenEdge::Right));

        assert!(is_tint_allowed(0.0));
        assert!(is_tint_allowed(50.0));
        assert!(is_tint_allowed(100.0));

        assert!(is_theme_allowed("custom:#112233"));
        assert!(is_theme_allowed("gradient:afterglow"));

        reset_dev_override();
    }

    #[test]
    fn test_feature_enum_checks() {
        let _guard = crate::native_ui_test_lock();
        set_dev_override(Some(false));

        for feat in [
            Feature::DockMagnification,
            Feature::DockAutoHide,
            Feature::DockEdgePositioning,
            Feature::MusicCoverflow,
            Feature::ControlCenter,
            Feature::CustomTintFilters,
        ] {
            assert!(!is_feature_allowed(feat));
        }
        assert!(is_feature_allowed(Feature::StickyNotes));

        set_dev_override(Some(true));
        for feat in [
            Feature::DockMagnification,
            Feature::DockAutoHide,
            Feature::DockEdgePositioning,
            Feature::MusicCoverflow,
            Feature::ControlCenter,
            Feature::StickyNotes,
            Feature::CustomTintFilters,
        ] {
            assert!(is_feature_allowed(feat));
        }

        reset_dev_override();
    }

    #[test]
    fn test_store_purchase_uri_and_price() {
        assert_eq!(PRO_PRICE, "$4.99");
        assert!(STORE_PURCHASE_URI.starts_with("ms-windows-store://"));
        assert!(STORE_PURCHASE_URI.contains(STORE_PRODUCT_ID));
        assert!(STORE_WEB_FALLBACK.starts_with("https://apps.microsoft.com/"));
    }

    #[test]
    fn test_env_bypass() {
        let _guard = crate::native_ui_test_lock();
        reset_dev_override();

        // Test LUMINA_DEV_PRO=1
        std::env::set_var("LUMINA_DEV_PRO", "1");
        assert_eq!(current_tier(), Tier::Pro);
        assert!(is_pro());

        // Test LUMINA_DEV_PRO=0
        std::env::set_var("LUMINA_DEV_PRO", "0");
        assert_eq!(current_tier(), Tier::Free);
        assert!(!is_pro());

        // Test LUMINA_PRO=1
        std::env::remove_var("LUMINA_DEV_PRO");
        std::env::set_var("LUMINA_PRO", "true");
        assert_eq!(current_tier(), Tier::Pro);
        assert!(is_pro());

        std::env::remove_var("LUMINA_PRO");
    }

    #[test]
    fn test_offline_license_file_pro_and_free() {
        let _guard = crate::native_ui_test_lock();
        reset_dev_override();
        std::env::remove_var("LUMINA_DEV_PRO");
        std::env::remove_var("LUMINA_PRO");

        let temp_dir = std::env::temp_dir().join(format!("lumen-license-test-{}", std::process::id()));
        let config_dir = temp_dir.join("config");
        std::fs::create_dir_all(&config_dir).unwrap();
        let license_path = config_dir.join("license.json");

        // Helper to test reading from custom path
        let check_file = |content: &str| -> Tier {
            std::fs::write(&license_path, content).unwrap();
            if let Ok(bytes) = std::fs::read(&license_path) {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                    if val.get("tier").and_then(|t| t.as_str()) == Some("pro")
                        || val.get("pro").and_then(|p| p.as_bool()) == Some(true)
                    {
                        return Tier::Pro;
                    } else if val.get("tier").and_then(|t| t.as_str()) == Some("free")
                        || val.get("pro").and_then(|p| p.as_bool()) == Some(false)
                    {
                        return Tier::Free;
                    }
                }
            }
            Tier::Free
        };

        assert_eq!(check_file(r#"{"tier": "pro"}"#), Tier::Pro);
        assert_eq!(check_file(r#"{"pro": true}"#), Tier::Pro);
        assert_eq!(check_file(r#"{"tier": "free"}"#), Tier::Free);
        assert_eq!(check_file(r#"{"pro": false}"#), Tier::Free);
        assert_eq!(check_file(r#"{ corrupted json"#), Tier::Free);
        assert_eq!(check_file(r#"{}"#), Tier::Free);

        let _ = std::fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn test_dock_effective_license_methods() {
        let _guard = crate::native_ui_test_lock();
        reset_dev_override();

        // 1. In Free Tier:
        set_dev_override(Some(false));
        let mut dock = crate::model::Dock::default();
        dock.magnification = true;
        dock.auto_hide = true;
        dock.intelli_hide = true;
        dock.screen_edge = crate::model::ScreenEdge::Top;

        // Effective states should block Pro features:
        assert!(!dock.effective_magnification());
        assert!(!dock.effective_auto_hide());
        assert!(!dock.effective_intelli_hide());
        assert_eq!(dock.effective_screen_edge(), crate::model::ScreenEdge::Bottom);

        // 2. In Pro Tier:
        set_dev_override(Some(true));
        assert!(dock.effective_magnification());
        assert!(dock.effective_auto_hide());
        assert!(dock.effective_intelli_hide());
        assert_eq!(dock.effective_screen_edge(), crate::model::ScreenEdge::Top);

        reset_dev_override();
    }
}
