//! Names the "Use my location" position, e.g. "Mỹ Đình 1 – Hà Nội", by asking
//! OpenStreetMap's Nominatim reverse geocoder for the rounded coordinates
//! (the same ~1 km precision sent to MET Norway). One request per position
//! change; results live only in memory for the session.
//! Data © OpenStreetMap contributors, ODbL — attributed on the widget.
use super::{
    location::Point,
    provider::{Handle, USER_AGENT},
};
use crate::model::wide;
use serde::Deserialize;
use std::{
    collections::HashMap,
    ptr::{null, null_mut},
};
use windows_sys::Win32::Networking::WinHttp::*;

/// Longest name shown on the widget.
const MAX_CHARS: usize = 40;

/// Looks up a short place name for `point` in Vietnamese or English.
/// Runs on a worker thread: it blocks for up to a few seconds.
pub(super) fn lookup(point: Point, vietnamese: bool) -> Result<String, ()> {
    let body = unsafe { request(point, vietnamese)? };
    name_from(&body).ok_or(())
}

unsafe fn request(point: Point, vietnamese: bool) -> Result<Vec<u8>, ()> {
    let session = Handle::new(WinHttpOpen(
        wide(USER_AGENT).as_ptr(),
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        null(),
        null(),
        0,
    ))?;
    WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 7000);
    let connection = Handle::new(WinHttpConnect(
        session.0,
        wide("nominatim.openstreetmap.org").as_ptr(),
        443,
        0,
    ))?;
    let path = wide(format!(
        "/reverse?format=jsonv2&addressdetails=1&zoom=14&lat={:.2}&lon={:.2}&accept-language={}",
        point.lat as f64 / 100.,
        point.lon as f64 / 100.,
        if vietnamese { "vi" } else { "en" },
    ));
    let request = Handle::new(WinHttpOpenRequest(
        connection.0,
        wide("GET").as_ptr(),
        path.as_ptr(),
        null(),
        null(),
        null(),
        WINHTTP_FLAG_SECURE,
    ))?;
    let redirect = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
    if WinHttpSetOption(request.0, WINHTTP_OPTION_REDIRECT_POLICY, (&redirect as *const u32).cast(), 4) == 0 {
        return Err(());
    }
    let headers = wide("Accept: application/json\r\n");
    if WinHttpSendRequest(request.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0
        || WinHttpReceiveResponse(request.0, null_mut()) == 0
    {
        return Err(());
    }
    let mut status = 0u32;
    let mut size = 4;
    if WinHttpQueryHeaders(
        request.0,
        WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
        null(),
        (&mut status as *mut u32).cast(),
        &mut size,
        null_mut(),
    ) == 0
        || status != 200
    {
        return Err(());
    }
    let mut body = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let mut bytes = 0;
        if WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut bytes) == 0 {
            return Err(());
        }
        if bytes == 0 {
            break;
        }
        if body.len() + bytes as usize > 64 * 1024 {
            return Err(());
        }
        body.extend_from_slice(&chunk[..bytes as usize]);
    }
    Ok(body)
}

#[derive(Deserialize)]
struct Reverse {
    #[serde(default)]
    address: HashMap<String, String>,
}

/// "<neighbourhood> – <city>" from a Nominatim `jsonv2` reverse response.
fn name_from(body: &[u8]) -> Option<String> {
    let reply: Reverse = serde_json::from_slice(body).ok()?;
    let pick = |keys: &[&str]| {
        keys.iter()
            .filter_map(|key| reply.address.get(*key))
            .map(|value| clean(value))
            .find(|value| !value.is_empty())
    };
    let local = pick(&["quarter", "suburb", "neighbourhood", "village", "hamlet", "town", "city_district"]);
    // UK boroughs come back as city = "City of Westminster"; once cleaned it
    // equals the neighbourhood and only "Westminster" is shown.
    let area = pick(&["city", "town", "state", "province", "county"]);
    let name = match (local, area) {
        (Some(local), Some(area)) if local != area => format!("{local} – {area}"),
        (Some(name), _) | (None, Some(name)) => name,
        (None, None) => return None,
    };
    Some(if name.chars().count() > MAX_CHARS {
        let short: String = name.chars().take(MAX_CHARS - 1).collect();
        format!("{}…", short.trim_end())
    } else {
        name
    })
}

/// Drops administrative words so names read like people say them
/// ("Phường Mỹ Đình 1" → "Mỹ Đình 1", "Thành phố Hà Nội" → "Hà Nội").
fn clean(value: &str) -> String {
    const PREFIXES: [&str; 11] = [
        "Phường ", "Xã ", "Thị trấn ", "Thị xã ", "Quận ", "Huyện ", "Thành phố ", "Tỉnh ", "Đặc khu ",
        "City of ", "Greater ",
    ];
    const SUFFIXES: [&str; 4] = [" Ward", " Commune", " District", " Province"];
    let mut value = value.trim();
    for prefix in PREFIXES {
        if let Some(rest) = value.strip_prefix(prefix) {
            value = rest;
            break;
        }
    }
    for suffix in SUFFIXES {
        if let Some(rest) = value.strip_suffix(suffix) {
            value = rest;
            break;
        }
    }
    value.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nominatim_addresses_become_short_names() {
        let vi = r#"{"address":{"quarter":"Phường Mỹ Đình 1","suburb":"Quận Nam Từ Liêm","city":"Thành phố Hà Nội","country_code":"vn"}}"#.as_bytes();
        assert_eq!(name_from(vi).as_deref(), Some("Mỹ Đình 1 – Hà Nội"));
        let en = r#"{"address":{"suburb":"Westminster","city":"London","country_code":"gb"}}"#.as_bytes();
        assert_eq!(name_from(en).as_deref(), Some("Westminster – London"));
        let borough = r#"{"address":{"quarter":"Westminster","suburb":"Millbank","city":"City of Westminster","state":"England"}}"#.as_bytes();
        assert_eq!(name_from(borough).as_deref(), Some("Westminster"));
        let rural = r#"{"address":{"village":"Xã Tân Lập","state":"Tỉnh Hà Giang"}}"#.as_bytes();
        assert_eq!(name_from(rural).as_deref(), Some("Tân Lập – Hà Giang"));
        let only_city = r#"{"address":{"city":"Thành phố Đà Nẵng"}}"#.as_bytes();
        assert_eq!(name_from(only_city).as_deref(), Some("Đà Nẵng"));
        assert_eq!(name_from(br#"{"error":"Unable to geocode"}"#), None);
        assert_eq!(name_from(b"not json"), None);
        let long = r#"{"address":{"suburb":"A very long neighbourhood name indeed","city":"Another long city"}}"#.as_bytes();
        assert!(name_from(long).unwrap().chars().count() <= MAX_CHARS);
    }
    #[test]
    #[ignore = "contacts OpenStreetMap Nominatim using public landmark coordinates"]
    fn live_names_for_vietnam_and_uk() {
        // My Dinh National Stadium, Hanoi; Trafalgar Square, London.
        let my_dinh = Point::new(21.02, 105.76).unwrap();
        let name = lookup(my_dinh, true).unwrap();
        eprintln!("Nominatim vi: {name}");
        assert!(name.contains("Hà Nội"));
        std::thread::sleep(std::time::Duration::from_millis(1100)); // usage policy: ≤ 1 request/s
        let london = Point::new(51.51, -0.13).unwrap();
        let name = lookup(london, false).unwrap();
        eprintln!("Nominatim en: {name}");
        assert!(name.contains("Westminster"));
    }
}
