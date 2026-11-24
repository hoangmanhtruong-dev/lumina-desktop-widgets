use super::{location::{LocationError, LocationRequest, Point}, model::WeatherReport, provider};
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Choose,
    Locating,
    Permission,
    LocationUnavailable,
    Unsupported,
    Loading,
    Offline,
    Ready,
}

struct Cache {
    report: Option<WeatherReport>,
    retry_at: Instant,
    modified: Option<String>,
    offline: bool,
}

#[derive(Default)]
pub(super) struct Forecast {
    pub point: Option<Point>,
    pub location: Option<LocationRequest>,
    request: Option<(Point, Receiver<Result<provider::Response, ()>>)>,
    cache: HashMap<Point, Cache>,
}

impl Forecast {
    pub fn report(&self) -> Option<&WeatherReport> {
        self.cache.get(&self.point?).and_then(|c| c.report.as_ref())
    }

    pub fn poll(&mut self, status: &mut Status) -> bool {
        let initial = *status;
        let mut changed = false;
        if let Some(result) = self.location.as_mut().and_then(LocationRequest::poll) {
            self.location = None;
            match result {
                Ok(point) => {
                    self.point = Some(point);
                    changed = true;
                }
                Err(reason) => {
                    *status = match reason {
                        LocationError::Permission => Status::Permission,
                        LocationError::Unavailable => Status::LocationUnavailable,
                        LocationError::Unsupported => Status::Unsupported,
                    };
                }
            }
        }
        let finished = self.request.as_ref().and_then(|(point, rx)| match rx.try_recv() {
            Ok(result) => Some((*point, result)),
            Err(TryRecvError::Disconnected) => Some((*point, Err(()))),
            Err(TryRecvError::Empty) => None,
        });
        if let Some((point, result)) = finished {
            self.request = None;
            let cache = self.cache.entry(point).or_insert_with(|| Cache {
                report: None,
                retry_at: Instant::now(),
                modified: None,
                offline: false,
            });
            match result {
                Ok(response) => {
                    if let Some(report) = response.report {
                        cache.report = Some(report);
                        cache.modified = response.modified;
                    }
                    cache.retry_at = Instant::now() + response.retry_after;
                    cache.offline = false;
                }
                Err(()) => {
                    cache.retry_at = Instant::now() + Duration::from_secs(15 * 60);
                    cache.offline = true;
                }
            }
            changed |= self.point == Some(point);
        }
        if let Some(point) = self.point {
            let cached = self.cache.get(&point);
            *status = match cached {
                Some(cache) if cache.offline => Status::Offline,
                Some(cache) if cache.report.is_some() => Status::Ready,
                _ => Status::Loading,
            };
            if self.request.is_none() && cached.is_none_or(|cache| Instant::now() >= cache.retry_at) {
                let modified = cached.and_then(|cache| cache.modified.clone());
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(provider::fetch(point, modified.as_deref()));
                });
                self.request = Some((point, rx));
            }
        }
        changed || initial != *status
    }
}
