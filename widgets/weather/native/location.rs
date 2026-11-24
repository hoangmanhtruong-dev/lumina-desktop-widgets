use std::time::{Duration, Instant};
use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator, Geoposition};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_SINGLETHREADED};
use windows_future::{AsyncStatus, IAsyncOperation};

pub(super) struct Apartment;

impl Apartment {
    pub fn new() -> Option<Self> {
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED).ok().map(|()| Self) }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize(); }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct Point {
    pub lat: i32,
    pub lon: i32,
}

impl Point {
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        if !(-90. ..=90.).contains(&lat) || !(-180. ..=180.).contains(&lon) {
            return None;
        }
        Some(Self { lat: (lat * 100.).round() as i32, lon: (lon * 100.).round() as i32 })
    }
}

pub(super) const CITIES: &[(&str, &str, &str, Point)] = &[
    ("hanoi", "Hanoi", "Hà Nội", Point { lat: 2103, lon: 10585 }),
    ("hcmc", "Ho Chi Minh City", "TP. Hồ Chí Minh", Point { lat: 1082, lon: 10663 }),
    ("danang", "Da Nang", "Đà Nẵng", Point { lat: 1605, lon: 10820 }),
    ("hue", "Hue", "Huế", Point { lat: 1646, lon: 10759 }),
    ("haiphong", "Hai Phong", "Hải Phòng", Point { lat: 2084, lon: 10669 }),
    ("cantho", "Can Tho", "Cần Thơ", Point { lat: 1004, lon: 10575 }),
    ("london", "London", "London", Point { lat: 5151, lon: -13 }),
    ("manchester", "Manchester", "Manchester", Point { lat: 5348, lon: -224 }),
    ("birmingham", "Birmingham", "Birmingham", Point { lat: 5249, lon: -190 }),
    ("cardiff", "Cardiff", "Cardiff", Point { lat: 5148, lon: -318 }),
    ("edinburgh", "Edinburgh", "Edinburgh", Point { lat: 5595, lon: -319 }),
    ("belfast", "Belfast", "Belfast", Point { lat: 5460, lon: -593 }),
];

fn inside_ring(ring: &[[f64; 2]], lat: f64, lon: f64) -> bool {
    ring.windows(2).fold(false, |inside, edge| {
        let [[x0, y0], [x1, y1]] = [edge[0], edge[1]];
        inside ^ ((y0 > lat) != (y1 > lat) && lon < (x1 - x0) * (lat - y0) / (y1 - y0) + x0)
    })
}

fn covered(lat: f64, lon: f64) -> bool {
    // Simplified, public-domain Natural Earth 1:50m outlines for GBR and VNM.
    static POLYGONS: std::sync::OnceLock<Vec<Vec<Vec<[f64; 2]>>>> = std::sync::OnceLock::new();
    let polygons = POLYGONS.get_or_init(|| serde_json::from_str(include_str!("coverage.json")).unwrap());
    polygons.iter().any(|polygon| {
        polygon.first().is_some_and(|outer| inside_ring(outer, lat, lon))
            && !polygon.iter().skip(1).any(|hole| inside_ring(hole, lat, lon))
    })
}

pub(super) enum LocationError {
    Permission,
    Unavailable,
    Unsupported,
}

pub(super) enum LocationRequest {
    Access(IAsyncOperation<GeolocationAccessStatus>, Instant),
    Position(IAsyncOperation<Geoposition>),
}

impl LocationRequest {
    pub fn start() -> Result<Self, LocationError> {
        Geolocator::RequestAccessAsync()
            .map(|op| Self::Access(op, Instant::now()))
            .map_err(|error| {
                crate::logger::warn("weather", format!("Windows location request failed: {}", error.code()));
                LocationError::Permission
            })
    }

    pub fn poll(&mut self) -> Option<Result<Point, LocationError>> {
        match self {
            Self::Access(op, started) => {
                if op.Status() == Ok(AsyncStatus::Started) {
                    if started.elapsed() > Duration::from_secs(45) {
                        let _ = op.Cancel();
                        return Some(Err(LocationError::Unavailable));
                    }
                    return None;
                }
                if op.GetResults() != Ok(GeolocationAccessStatus::Allowed) {
                    return Some(Err(LocationError::Permission));
                }
                let position = Geolocator::new().and_then(|locator| {
                    locator.GetGeopositionAsyncWithAgeAndTimeout(
                        windows::Foundation::TimeSpan { Duration: 600_000_000 },
                        windows::Foundation::TimeSpan { Duration: 150_000_000 },
                    )
                });
                match position {
                    Ok(op) => *self = Self::Position(op),
                    Err(_) => return Some(Err(LocationError::Unavailable)),
                }
                None
            }
            Self::Position(op) => {
                if op.Status() == Ok(AsyncStatus::Started) {
                    return None;
                }
                Some(op.GetResults()
                    .and_then(|position| position.Coordinate()?.Point()?.Position())
                    .map_err(|_| LocationError::Unavailable)
                    .and_then(|p| {
                        if !covered(p.Latitude, p.Longitude) {
                            return Err(LocationError::Unsupported);
                        }
                        Point::new(p.Latitude, p.Longitude).ok_or(LocationError::Unavailable)
                    }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_uses_position_instead_of_language_or_a_bounding_rectangle() {
        for (_, _, _, point) in CITIES {
            assert!(covered(point.lat as f64 / 100., point.lon as f64 / 100.));
        }
        assert!(!covered(53.3498, -6.2603)); // Dublin
        assert!(!covered(11.5564, 104.9282)); // Phnom Penh
        assert!(!covered(48.8566, 2.3522)); // Paris
    }
}
