use super::{location::Point, model::{DayForecast, WeatherIcon, WeatherReport}};
use crate::model::wide;
use serde::Deserialize;
use std::{ffi::c_void, mem::zeroed, ptr::{null, null_mut}, time::Duration};
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Networking::WinHttp::*,
    System::{
        SystemInformation::GetSystemTimeAsFileTime,
        Time::{
            EnumDynamicTimeZoneInformation, SystemTimeToFileTime,
            SystemTimeToTzSpecificLocalTimeEx, DYNAMIC_TIME_ZONE_INFORMATION,
        },
    },
};

pub(super) struct Handle(pub *mut c_void);
impl Handle {
    pub fn new(handle: *mut c_void) -> Result<Self, ()> {
        (!handle.is_null()).then_some(Self(handle)).ok_or(())
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0); }
    }
}

/// Identifies the app to MET Norway and OpenStreetMap, as both services require.
pub(super) const USER_AGENT: &str = concat!(
    "LuminaDesktopWidgets/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/hoangmanhtruong-dev/lumina-desktop-widgets)"
);

pub(super) struct Response {
    pub report: Option<WeatherReport>,
    pub retry_after: Duration,
    pub modified: Option<String>,
}

fn as_ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

fn expiration(value: Option<String>) -> Duration {
    let mut system_time: SYSTEMTIME = unsafe { zeroed() };
    let mut file_time: FILETIME = unsafe { zeroed() };
    let mut now: FILETIME = unsafe { zeroed() };
    if let Some(value) = value {
        unsafe {
            GetSystemTimeAsFileTime(&mut now);
            if WinHttpTimeToSystemTime(wide(value).as_ptr(), &mut system_time) != 0
                && SystemTimeToFileTime(&system_time, &mut file_time) != 0
            {
                let seconds = as_ticks(file_time).saturating_sub(as_ticks(now)) / 10_000_000;
                return Duration::from_secs(seconds.max(60 * 60));
            }
        }
    }
    Duration::from_secs(60 * 60)
}

unsafe fn header(request: &Handle, query: u32) -> Option<String> {
    let mut buffer = [0u16; 128];
    let mut bytes = (buffer.len() * 2) as u32;
    if WinHttpQueryHeaders(request.0, query, null(), buffer.as_mut_ptr().cast(), &mut bytes, null_mut()) == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..bytes as usize / 2]).trim_end_matches('\0').to_owned())
}

pub(super) fn fetch(point: Point, modified: Option<&str>) -> Result<Response, ()> {
    unsafe {
        let agent = wide(USER_AGENT);
        let session = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 7000);
        let compression = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
        if WinHttpSetOption(session.0, WINHTTP_OPTION_DECOMPRESSION, (&compression as *const u32).cast(), 4) == 0 {
            return Err(());
        }
        let connection = Handle::new(WinHttpConnect(session.0, wide("api.met.no").as_ptr(), 443, 0))?;
        let path = wide(format!("/weatherapi/locationforecast/2.0/compact?lat={:.2}&lon={:.2}", point.lat as f64 / 100., point.lon as f64 / 100.));
        let request = Handle::new(WinHttpOpenRequest(connection.0, wide("GET").as_ptr(), path.as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE))?;
        let redirect = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        if WinHttpSetOption(request.0, WINHTTP_OPTION_REDIRECT_POLICY, (&redirect as *const u32).cast(), 4) == 0 {
            return Err(());
        }
        let mut headers = "Accept: application/json\r\n".to_owned();
        if let Some(modified) = modified.filter(|value| value.is_ascii() && !value.bytes().any(|b| b.is_ascii_control())) {
            headers.push_str(&format!("If-Modified-Since: {modified}\r\n"));
        }
        if WinHttpSendRequest(request.0, wide(headers).as_ptr(), u32::MAX, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err(());
        }
        let mut status = 0u32;
        let mut size = 4;
        if WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), (&mut status as *mut u32).cast(), &mut size, null_mut()) == 0 {
            return Err(());
        }
        let retry_after = expiration(header(&request, WINHTTP_QUERY_EXPIRES));
        let changed = header(&request, WINHTTP_QUERY_LAST_MODIFIED);
        if status == 304 {
            return Ok(Response { report: None, retry_after, modified: changed });
        }
        if status != 200 {
            return Err(());
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut bytes = 0;
            if WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut bytes) == 0 {
                return Err(());
            }
            if bytes == 0 {
                break;
            }
            if body.len() + bytes as usize > 512 * 1024 {
                return Err(());
            }
            body.extend_from_slice(&chunk[..bytes as usize]);
        }
        Ok(Response { report: Some(parse(&body, point)?), retry_after, modified: changed })
    }
}

#[derive(Deserialize)]
struct Forecast { properties: Properties }
#[derive(Deserialize)]
struct Properties { timeseries: Vec<Sample> }
#[derive(Deserialize)]
struct Sample { time: String, data: Data }
#[derive(Deserialize)]
struct Data {
    instant: InstantData,
    next_1_hours: Option<Period>,
    next_6_hours: Option<Period>,
}
#[derive(Deserialize)]
struct InstantData { details: Details }
#[derive(Deserialize)]
struct Details {
    air_temperature: f32,
    relative_humidity: f32,
    wind_speed: f32,
}
#[derive(Deserialize)]
struct Period { summary: Summary }
#[derive(Deserialize)]
struct Summary { symbol_code: String }

fn icon(data: &Data) -> WeatherIcon {
    let code = data.next_1_hours.as_ref().or(data.next_6_hours.as_ref())
        .map_or("", |p| p.summary.symbol_code.as_str());
    if code.contains("thunder") { WeatherIcon::Thunder }
    else if code.contains("snow") || code.contains("sleet") { WeatherIcon::Snow }
    else if code.contains("rain") { WeatherIcon::Rain }
    else if code.starts_with("clearsky") { WeatherIcon::Sun }
    else if code.starts_with("fair") || code.starts_with("partlycloudy") { WeatherIcon::SunCloud }
    else { WeatherIcon::Cloud }
}

fn zone(point: Point) -> Option<DYNAMIC_TIME_ZONE_INFORMATION> {
    let name = if point.lon >= 10_000 { "SE Asia Standard Time" } else { "GMT Standard Time" };
    let expected = wide(name);
    let mut value: DYNAMIC_TIME_ZONE_INFORMATION = unsafe { zeroed() };
    for i in 0..512 {
        if unsafe { EnumDynamicTimeZoneInformation(i, &mut value) } != 0 {
            break;
        }
        if value.TimeZoneKeyName.starts_with(&expected) {
            return Some(value);
        }
    }
    None
}

fn forecast_date(value: &str, zone: Option<&DYNAMIC_TIME_ZONE_INFORMATION>) -> Option<String> {
    let date = value.get(..10)?;
    let Some(zone) = zone else { return Some(date.into()); };
    let number = |start, end| value.get(start..end)?.parse().ok();
    let utc = SYSTEMTIME {
        wYear: number(0, 4)?,
        wMonth: number(5, 7)?,
        wDay: number(8, 10)?,
        wHour: number(11, 13)?,
        wMinute: number(14, 16)?,
        ..unsafe { zeroed() }
    };
    let mut local: SYSTEMTIME = unsafe { zeroed() };
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(zone, &utc, &mut local) } == 0 {
        return Some(date.into());
    }
    Some(format!("{:04}-{:02}-{:02}", local.wYear, local.wMonth, local.wDay))
}

fn parse(body: &[u8], point: Point) -> Result<WeatherReport, ()> {
    let forecast: Forecast = serde_json::from_slice(body).map_err(|_| ())?;
    let samples = &forecast.properties.timeseries;
    let first = samples.first().ok_or(())?;
    let zone = zone(point);
    let mut days: Vec<DayForecast> = Vec::new();
    for sample in samples {
        let date = forecast_date(&sample.time, zone.as_ref()).ok_or(())?;
        let temp = sample.data.instant.details.air_temperature.round() as i32;
        if let Some(day) = days.last_mut().filter(|day| day.day_name == date) {
            day.temp_high = day.temp_high.max(temp);
            day.temp_low = day.temp_low.min(temp);
        } else if days.len() < 3 {
            days.push(DayForecast { day_name: date, icon: icon(&sample.data), temp_high: temp, temp_low: temp });
        } else {
            break;
        }
    }
    let details = &first.data.instant.details;
    Ok(WeatherReport {
        temp_c: details.air_temperature,
        icon: icon(&first.data),
        humidity: details.relative_humidity.round().clamp(0., 100.) as u32,
        wind_kmh: details.wind_speed * 3.6,
        forecast: days,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metric_conditions_and_daily_extremes() {
        let data = br#"{"properties":{"timeseries":[
          {"time":"2026-11-17T00:00:00Z","data":{"instant":{"details":{"air_temperature":24,"relative_humidity":63,"wind_speed":5}},"next_1_hours":{"summary":{"symbol_code":"rain"}}}},
          {"time":"2026-11-17T12:00:00Z","data":{"instant":{"details":{"air_temperature":28,"relative_humidity":62,"wind_speed":3}}}},
          {"time":"2026-11-18T12:00:00Z","data":{"instant":{"details":{"air_temperature":26,"relative_humidity":62,"wind_speed":3}}}}
        ]}}"#;
        let point = Point::new(21.03, 105.85).unwrap();
        let report = parse(data, point).unwrap();
        assert_eq!(report.icon, WeatherIcon::Rain);
        assert_eq!(report.wind_kmh, 18.);
        assert_eq!(report.forecast.len(), 2);
        assert_eq!((report.forecast[0].temp_low, report.forecast[0].temp_high), (24, 28));
        assert!(parse(b"{}", point).is_err());
    }

    #[test]
    #[ignore = "contacts MET Norway using public city coordinates"]
    fn live_forecast_for_vietnam_and_uk() {
        for (lat, lon) in [(21.03, 105.85), (51.51, -0.13)] {
            let result = fetch(Point::new(lat, lon).unwrap(), None).unwrap();
            assert_eq!(result.report.unwrap().forecast.len(), 3);
        }
    }
}
