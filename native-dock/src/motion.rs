//! Time-based motion copied from the original dock's CSS/FLIP timings.
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};
pub type Point = [f32; 2];
static LOW_POWER: AtomicBool = AtomicBool::new(false);
pub fn set_low_power(enabled: bool) {
    LOW_POWER.store(enabled, Ordering::Relaxed);
}
pub fn low_power() -> bool {
    LOW_POWER.load(Ordering::Relaxed)
}
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(period: u32) -> u32;
    fn timeEndPeriod(period: u32) -> u32;
}
// Request precise pacing only while an animation is active, never while idle.
pub struct FrameClock(bool);
impl FrameClock {
    pub fn start() -> Self {
        Self(unsafe { timeBeginPeriod(1) == 0 })
    }
}
pub fn frame_interval_ms() -> u32 {
    if low_power() { 16 } else { 10 }
}
impl Drop for FrameClock {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}
pub const VSYNC_FRAME: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 19;
thread_local! {
    static PENDING_VSYNC: std::cell::RefCell<Vec<(usize, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
    static LAST_DWM_FLUSH: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}
pub unsafe fn flush_pending_vsync(frame_started: std::time::Instant) {
    let queued = PENDING_VSYNC.with(|q| {
        let mut q = q.borrow_mut();
        if q.is_empty() {
            Vec::new()
        } else {
            std::mem::take(&mut *q)
        }
    });
    if queued.is_empty() {
        return;
    }
    let present_ms = frame_started.elapsed().as_secs_f64() * 1000.;
    let flush_limit = if low_power() { 4.0 } else { 6.8 };
    if present_ms < flush_limit {
        let recently_flushed = LAST_DWM_FLUSH.with(|cell| {
            cell.get()
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(4))
        });
        if !recently_flushed {
            let _timing = crate::ui_diagnostics::span(crate::ui_diagnostics::Operation::DwmFlush, 0);
            let _ = windows_sys::Win32::Graphics::Dwm::DwmFlush();
            LAST_DWM_FLUSH.with(|cell| cell.set(Some(std::time::Instant::now())));
        }
    }
    for (hwnd, message) in queued {
        windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
            hwnd as windows_sys::Win32::Foundation::HWND,
            message,
            0,
            0,
        );
    }
}
pub unsafe fn pace_vsync(
    hwnd: windows_sys::Win32::Foundation::HWND,
    frame_started: std::time::Instant,
    frame_queued: &mut bool,
    message: u32,
) {
    if *frame_queued {
        return;
    }
    let present_ms = frame_started.elapsed().as_secs_f64() * 1000.;
    let budget_ms = if low_power() { 4.5 } else { 12. };
    if present_ms >= budget_ms {
        return;
    }
    *frame_queued = true;
    PENDING_VSYNC.with(|q| {
        let mut q = q.borrow_mut();
        let entry = (hwnd as usize, message);
        if !q.contains(&entry) {
            q.push(entry);
        }
    });
    let paint_pending = (windows_sys::Win32::UI::WindowsAndMessaging::GetQueueStatus(
        windows_sys::Win32::UI::WindowsAndMessaging::QS_PAINT,
    ) >> 16)
        & windows_sys::Win32::UI::WindowsAndMessaging::QS_PAINT
        != 0;
    if !paint_pending {
        flush_pending_vsync(frame_started);
    }
}
pub fn bezier(t: f32, curve: [f32; 4]) -> f32 {
    let t = t.clamp(0., 1.);
    let [x1, y1, x2, y2] = curve;
    let component = |s: f32, a: f32, b: f32| {
        3. * (1. - s).powi(2) * s * a + 3. * (1. - s) * s * s * b + s * s * s
    };
    let (mut low, mut high) = (0., 1.);
    for _ in 0..18 {
        let middle = (low + high) * 0.5;
        if component(middle, x1, x2) < t {
            low = middle;
        } else {
            high = middle;
        }
    }
    if t == 0. {
        0.
    } else if t == 1. {
        1.
    } else {
        component((low + high) * 0.5, y1, y2)
    }
}
pub const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.];
pub const HOVER_FADE: [f32; 4] = [0.37, 0., 0.63, 1.];
pub const LIFT: [f32; 4] = [0.2, 0.9, 0.2, 1.];
pub const MOVE: [f32; 4] = [0.22, 0.9, 0.24, 1.];
#[derive(Clone, Copy)]
pub struct Tween {
    from: f32,
    to: f32,
    start: f64,
    ms: f64,
    curve: [f32; 4],
}
impl Default for Tween {
    fn default() -> Self {
        Self::fixed(0.)
    }
}
impl Tween {
    pub fn fixed(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            start: 0.,
            ms: 0.,
            curve: EASE,
        }
    }
    pub fn target_value(&self) -> f32 {
        self.to
    }
    pub fn snap(&mut self, value: f32) {
        *self = Self::fixed(value);
    }
    pub fn sample(&self, now: f64) -> f32 {
        if self.ms == 0. {
            return self.to;
        }
        self.from
            + (self.to - self.from) * bezier(((now - self.start) / self.ms) as f32, self.curve)
    }
    pub fn target(&mut self, to: f32, now: f64, ms: f64, curve: [f32; 4]) {
        if (self.to - to).abs() < 0.0001 {
            return;
        }
        *self = Self {
            from: self.sample(now),
            to,
            start: now,
            ms,
            curve,
        };
    }
    pub fn moving(&self, now: f64) -> bool {
        (self.to - self.from).abs() > 0.0001 && now < self.start + self.ms
    }
}
pub struct SmoothScroll {
    from: f32,
    velocity: f32,
    target: f32,
    start: f64,
    pub max: f32,
}
impl Default for SmoothScroll {
    fn default() -> Self {
        Self {
            from: 0.,
            velocity: 0.,
            target: 0.,
            start: 0.,
            max: 0.,
        }
    }
}
impl SmoothScroll {
    fn state(&self, now: f64) -> (f32, f32) {
        let t = ((now - self.start) / 1000.).max(0.) as f32;
        let omega = 22.;
        let displacement = self.from - self.target;
        let c = self.velocity + omega * displacement;
        let decay = (-omega * t).exp();
        let value = self.target + (displacement + c * t) * decay;
        let velocity = (self.velocity - omega * c * t) * decay;
        if (value - self.target).abs() < 0.025 && velocity.abs() < 0.5 {
            (self.target, 0.)
        } else {
            (value, velocity)
        }
    }
    pub fn value(&self, now: f64) -> f32 {
        self.state(now).0.clamp(0., self.max)
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn snap(&mut self, value: f32) {
        self.from = value.clamp(0., self.max);
        self.target = self.from;
        self.velocity = 0.;
    }
    pub fn bounds(&mut self, max: f32, now: f64) {
        self.max = max.max(0.);
        if self.target > self.max {
            self.snap(self.value(now));
        }
    }
    pub fn to(&mut self, value: f32, now: f64) {
        let target = value.clamp(0., self.max);
        if (target - self.target).abs() < 0.001 {
            return;
        }
        let (position, velocity) = self.state(now);
        self.from = position;
        if velocity.abs() < 1. {
            self.velocity = (target - position) * 10.;
            self.start = now - 8.;
        } else {
            self.velocity = velocity;
            self.start = now;
        }
        self.target = target;
    }
    pub fn by(&mut self, delta: f32, now: f64) {
        self.to(self.target + delta, now);
    }
    pub fn moving(&self, now: f64) -> bool {
        let (p, v) = self.state(now);
        (p - self.target).abs() >= 0.025 || v.abs() >= 0.5
    }
}
pub struct Node {
    pub x: Tween,
    pub y: Tween,
    pub hover: Tween,
    pub scale: Tween,
    pub lift: Tween,
    pub alpha: Tween,
    pub pointer: Point,
}
impl Node {
    fn new(point: Point) -> Self {
        Self {
            x: Tween::fixed(point[0]),
            y: Tween::fixed(point[1]),
            hover: Tween::fixed(0.),
            scale: Tween::fixed(1.),
            lift: Tween::fixed(0.),
            alpha: Tween::fixed(1.),
            pointer: point,
        }
    }
}
#[derive(Clone, Copy)]
pub struct Visual {
    pub position: Point,
    pub hover: f32,
    pub scale: f32,
    pub lift: f32,
    pub alpha: f32,
    pub pointer: Point,
    pub launch: f32,
}
pub struct Landing {
    pub id: String,
    pub from: Point,
    pub to: Point,
    pub start: f64,
}
impl Landing {
    pub fn point(&self, now: f64) -> Point {
        let t = bezier(((now - self.start) / 260.) as f32, MOVE);
        [
            self.from[0] + (self.to[0] - self.from[0]) * t,
            self.from[1] + (self.to[1] - self.from[1]) * t,
        ]
    }
}
pub struct Motion {
    pub nodes: HashMap<String, Node>,
    pub hovered: Option<String>,
    pub pressed: Option<String>,
    pub landing: Option<Landing>,
    pub launching: Option<(String, f64, f64)>,
    pub group: HashMap<String, Tween>,
    pub timer_running: bool,
    pub clock: Option<FrameClock>,
    pub toolbar: HashMap<usize, Tween>,
    pub toolbar_rotation: HashMap<usize, Tween>,
    pub toolbar_press: HashMap<usize, Tween>,
    pub search_focus: Tween,
    pub search_clear: Tween,
    pub status_alpha: Tween,
    pub scrollbar: Tween,
    pub magnification: bool,
    pub magnification_scale: f32,
    pub magnification_radius: f32,
    pub magnification_profile: crate::model::MagnificationProfile,
    pub magnification_cursor: Option<Point>,
    pub hide_offset: Tween,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            nodes: HashMap::new(),
            hovered: None,
            pressed: None,
            landing: None,
            launching: None,
            group: HashMap::new(),
            timer_running: false,
            clock: None,
            toolbar: HashMap::new(),
            toolbar_rotation: HashMap::new(),
            toolbar_press: HashMap::new(),
            search_focus: Tween::fixed(0.),
            search_clear: Tween::fixed(0.),
            status_alpha: Tween::fixed(0.),
            scrollbar: Tween::fixed(0.),
            magnification: false,
            magnification_scale: 1.4,
            magnification_radius: 140.,
            magnification_profile: crate::model::MagnificationProfile::Parabolic,
            magnification_cursor: None,
            hide_offset: Tween::fixed(0.),
        }
    }
}
pub fn calculate_magnification_axis(
    cursor: Point,
    item_center: Point,
    cell_size: f32,
    max_scale: f32,
    radius: f32,
    gaussian: bool,
    vertical_dock: bool,
) -> (f32, f32, f32) {
    let (along, across) = if vertical_dock {
        (item_center[1] - cursor[1], item_center[0] - cursor[0])
    } else {
        (item_center[0] - cursor[0], item_center[1] - cursor[1])
    };
    let dist_along = along.abs();
    let max_across = cell_size * 1.6;
    let across_factor = if across.abs() < max_across {
        let v = across.abs() / max_across;
        (1.0 - v * v).powi(2)
    } else {
        0.0
    };

    if dist_along >= radius || across_factor <= 0.0001 {
        return (1.0, 0.0, 0.0);
    }

    let u = dist_along / radius;
    let factor = if gaussian {
        let s2 = 2.0 * 0.4 * 0.4;
        let g = (-u * u / s2).exp();
        let g_cut = (-1.0 / s2).exp();
        ((g - g_cut) / (1.0 - g_cut)).max(0.0)
    } else {
        (1.0 - u * u).powi(2)
    } * across_factor;

    let scale = 1.0 + (max_scale - 1.0) * factor;
    let lift = -(scale - 1.0) * (cell_size * 0.40);
    // Smooth C1 neighbor push peaking at u = 1/3 (the immediate neighbor) with zero derivative at boundary
    let push = if dist_along > 0.5 {
        along.signum() * (max_scale - 1.0) * cell_size * 2.8 * u * (1.0 - u).powi(2) * across_factor
    } else {
        0.0
    };

    (scale, lift, push)
}
impl Motion {
    pub fn search_clear_hover(&mut self, hovered: bool, now: f64) {
        self.search_clear
            .target(if hovered { 1. } else { 0. }, now, 180., EASE);
    }
    pub fn status_visible(&mut self, visible: bool, now: f64) {
        self.status_alpha
            .target(if visible { 1. } else { 0. }, now, 180., EASE);
    }
    pub fn toolbar_hover(&mut self, index: Option<usize>, now: f64) {
        self.toolbar_hover_count(index, 5, now);
    }
    pub fn toolbar_hover_count(&mut self, index: Option<usize>, count: usize, now: f64) {
        for i in 0..count {
            self.toolbar_rotation
                .entry(i)
                .or_insert_with(|| Tween::fixed(0.))
                .target(if index == Some(i) { 60. } else { 0. }, now, 600., LIFT);
            self.toolbar
                .entry(i)
                .or_insert_with(|| Tween::fixed(0.))
                .target(
                    if index == Some(i) { 1. } else { 0. },
                    now,
                    if index == Some(i) { 240. } else { 300. },
                    HOVER_FADE,
                );
        }
    }
    pub fn toolbar_press(&mut self, index: Option<usize>, count: usize, now: f64) {
        for i in 0..count {
            self.toolbar_press
                .entry(i)
                .or_insert_with(|| Tween::fixed(1.))
                .target(if index == Some(i) { 0.88 } else { 1. }, now, 140., LIFT);
        }
    }
    pub fn sync(&mut self, layout: &[(String, Point)], now: f64, animate: bool) {
        let had_any = !self.nodes.is_empty();
        for (id, p) in layout {
            let is_new = !self.nodes.contains_key(id);
            let node = self
                .nodes
                .entry(id.clone())
                .or_insert_with(|| {
                    let mut n = Node::new(*p);
                    if animate && had_any {
                        n.alpha = Tween::fixed(0.);
                    }
                    n
                });
            if animate {
                node.x.target(p[0], now, 260., MOVE);
                node.y.target(p[1], now, 260., MOVE);
                if is_new && had_any {
                    node.alpha.target(1., now, 180., EASE);
                } else {
                    node.alpha.target(1., now, 180., EASE);
                }
            } else {
                node.x = Tween::fixed(p[0]);
                node.y = Tween::fixed(p[1]);
                node.alpha = Tween::fixed(1.);
            }
        }
    }
    pub fn retarget(&mut self, now: f64) {
        for (id, node) in &mut self.nodes {
            let hovered = self.hovered.as_deref() == Some(id);
            let pressed = self.pressed.as_deref() == Some(id);
            node.hover.target(
                if hovered { 1. } else { 0. },
                now,
                if hovered { 90. } else { 180. },
                if hovered { LIFT } else { HOVER_FADE },
            );
            node.scale.target(
                if pressed {
                    0.97
                } else if hovered {
                    1.055
                } else {
                    1.
                },
                now,
                if pressed {
                    100.
                } else if hovered {
                    160.
                } else {
                    200.
                },
                LIFT,
            );
            node.lift.target(
                if hovered && !pressed { -1.5 } else { 0. },
                now,
                if hovered && !pressed { 160. } else { 200. },
                LIFT,
            );
        }
    }
    pub fn hover(&mut self, id: Option<String>, pointer: Point, now: f64) {
        self.hovered = id;
        if let Some(node) = self.hovered.as_ref().and_then(|id| self.nodes.get_mut(id)) {
            node.pointer = pointer;
        }
        self.retarget(now);
    }
    pub fn hover_magnified(
        &mut self,
        pointer: Option<Point>,
        layout: &[(String, Point)],
        cell_size: f32,
        now: f64,
        edge: crate::model::ScreenEdge,
    ) {
        self.magnification_cursor = pointer;
        let is_gaussian = self.magnification_profile == crate::model::MagnificationProfile::Gaussian;
        let max_scale = self.magnification_scale;
        let radius = self.magnification_radius.max(cell_size * 2.4);
        let vertical_dock = matches!(
            edge,
            crate::model::ScreenEdge::Left | crate::model::ScreenEdge::Right
        );

        for (id, base_pt) in layout {
            let Some(node) = self.nodes.get_mut(id) else {
                continue;
            };
            let pressed = self.pressed.as_deref() == Some(id.as_str());

            if let Some(cursor) = pointer {
                let item_center = [base_pt[0] + cell_size * 0.5, base_pt[1] + cell_size * 0.5];
                let (scale, lift, push) = calculate_magnification_axis(
                    cursor,
                    item_center,
                    cell_size,
                    max_scale,
                    radius,
                    is_gaussian,
                    vertical_dock,
                );
                let final_scale = if pressed { scale * 0.96 } else { scale };
                let is_hovered = (scale - 1.0) > 0.01;
                let final_lift = match edge {
                    crate::model::ScreenEdge::Bottom => lift,
                    crate::model::ScreenEdge::Top => -lift,
                    crate::model::ScreenEdge::Left => -lift,
                    crate::model::ScreenEdge::Right => lift,
                };

                node.scale.target(final_scale, now, 120., LIFT);
                node.lift.target(final_lift, now, 120., LIFT);
                if vertical_dock {
                    node.y.target(base_pt[1] + push, now, 120., MOVE);
                    node.x.target(base_pt[0], now, 120., MOVE);
                } else {
                    node.x.target(base_pt[0] + push, now, 120., MOVE);
                    node.y.target(base_pt[1], now, 120., MOVE);
                }
                node.hover.target(
                    if is_hovered { 1. } else { 0. },
                    now,
                    if is_hovered { 90. } else { 180. },
                    if is_hovered { LIFT } else { HOVER_FADE },
                );
                node.pointer = cursor;
            } else {
                node.scale.target(if pressed { 0.97 } else { 1. }, now, 180., LIFT);
                node.lift.target(0., now, 180., LIFT);
                node.x.target(base_pt[0], now, 180., MOVE);
                node.y.target(base_pt[1], now, 180., MOVE);
                node.hover.target(0., now, 180., HOVER_FADE);
            }
        }
    }
    pub fn press(&mut self, id: Option<String>, now: f64) {
        self.pressed = id;
        self.retarget(now);
    }
    pub fn group_target(&mut self, id: Option<&str>, now: f64) {
        if let Some(id) = id {
            self.group
                .entry(id.into())
                .or_insert_with(|| Tween::fixed(0.));
        }
        for (key, tween) in &mut self.group {
            tween.target(
                if id == Some(key.as_str()) { 1. } else { 0. },
                now,
                if id == Some(key.as_str()) { 240. } else { 300. },
                HOVER_FADE,
            );
        }
    }
    pub fn group_alpha(&self, id: &str, now: f64) -> f32 {
        self.group.get(id).map_or(0., |t| t.sample(now))
    }
    pub fn launch(&mut self, id: String, now: f64) {
        self.launching = Some((id, now, now + 280.));
    }
    pub fn launch_finished(&mut self, now: f64) {
        if let Some((_, _, end)) = &mut self.launching {
            *end = now + 280.;
        }
    }
    pub fn visual(&self, id: &str, fallback: Point, now: f64) -> Visual {
        let launch = self
            .launching
            .as_ref()
            .filter(|(key, _, _)| key == id)
            .map_or(0., |(_, start, end)| {
                if now < *end {
                    ((now - start) / 60.).clamp(0., 1.) as f32
                } else {
                    (1. - (now - end) / 200.).clamp(0., 1.) as f32
                }
            });
        if let Some(n) = self.nodes.get(id) {
            Visual {
                position: [n.x.sample(now), n.y.sample(now)],
                hover: n.hover.sample(now),
                scale: n.scale.sample(now),
                lift: n.lift.sample(now),
                alpha: n.alpha.sample(now),
                pointer: n.pointer,
                launch,
            }
        } else {
            Visual {
                position: fallback,
                hover: 0.,
                scale: 1.,
                lift: 0.,
                alpha: 1.,
                pointer: fallback,
                launch,
            }
        }
    }
    pub fn tick(&mut self, now: f64) -> bool {
        if self.landing.as_ref().is_some_and(|l| now >= l.start + 260.) {
            self.landing = None;
        }
        if self
            .launching
            .as_ref()
            .is_some_and(|(_, _, end)| now >= end + 200.)
        {
            self.launching = None;
        }
        self.landing.is_some()
            || self.launching.is_some()
            || self.nodes.values().any(|n| {
                [n.x, n.y, n.hover, n.scale, n.lift, n.alpha]
                    .iter()
                    .any(|t| t.moving(now))
            })
            || self.group.values().any(|t| t.moving(now))
            || self.toolbar.values().any(|t| t.moving(now))
            || self.toolbar_rotation.values().any(|t| t.moving(now))
            || self.toolbar_press.values().any(|t| t.moving(now))
            || self.search_focus.moving(now)
            || self.search_clear.moving(now)
            || self.status_alpha.moving(now)
            || self.scrollbar.moving(now)
            || self.hide_offset.moving(now)
    }
}
pub struct Drag {
    pub id: String,
    pub start: Point,
    pub pointer: Point,
    pub origin: Point,
    pub active: bool,
    pub preview: Vec<String>,
    pub target_group: Option<String>,
    pub scrolled: f64,
}
impl Drag {
    pub fn new(id: String, start: Point, origin: Point, preview: Vec<String>) -> Self {
        Self {
            id,
            start,
            pointer: start,
            origin,
            active: false,
            preview,
            target_group: None,
            scrolled: 0.,
        }
    }
    pub fn update(&mut self, p: Point) -> bool {
        self.pointer = p;
        if !self.active && (p[0] - self.start[0]).hypot(p[1] - self.start[1]) >= 4. {
            self.active = true;
        }
        self.active
    }
    pub fn point(&self) -> Point {
        [
            self.origin[0] + self.pointer[0] - self.start[0],
            self.origin[1] + self.pointer[1] - self.start[1],
        ]
    }
    pub fn reorder(&mut self, index: usize) -> bool {
        let Some(old) = self.preview.iter().position(|id| id == &self.id) else {
            return false;
        };
        let index = index.min(self.preview.len().saturating_sub(1));
        if old == index {
            return false;
        }
        let id = self.preview.remove(old);
        self.preview.insert(index, id);
        true
    }
}
pub fn nearest_slot(
    count: usize,
    columns: usize,
    cell: f32,
    row: f32,
    top: f32,
    scroll: f32,
    p: Point,
) -> Option<usize> {
    (0..count).min_by(|a, b| {
        let d = |i: usize| {
            let x = 16. + (i % columns) as f32 * cell + (cell - 6.) / 2.;
            let y = top + (i / columns) as f32 * row - scroll + (row - 4.) / 2.;
            (p[0] - x).powi(2) + (p[1] - y).powi(2)
        };
        d(*a).total_cmp(&d(*b))
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toolbar_uses_original_rotation_and_returns_to_rest() {
        let mut motion = Motion::default();
        motion.toolbar_hover(Some(2), 0.);
        assert!(motion.tick(300.));
        assert_eq!(motion.toolbar_rotation[&2].sample(600.), 60.);
        assert_eq!(motion.toolbar_rotation[&1].sample(600.), 0.);
        assert!(!motion.tick(601.));
        motion.toolbar_hover(None, 700.);
        assert_eq!(motion.toolbar_rotation[&2].sample(1300.), 0.);
        assert!(!motion.tick(1301.));
    }
    #[test]
    fn scroll_retargets_without_jumping_and_clamps() {
        let mut s = SmoothScroll::default();
        s.bounds(250., 0.);
        s.by(72., 0.);
        let first = s.value(60.);
        assert!(first > 0. && first < 72.);
        let speed = s.state(60.).1;
        s.by(72., 60.);
        assert!((speed - s.state(60.).1).abs() < 0.001);
        assert!((first - s.value(60.)).abs() < 0.0001);
        assert_eq!(144., s.value(1000.));
        s.by(500., 1000.);
        assert_eq!(250., s.value(2000.));
        s.bounds(25., 2000.);
        assert_eq!(25., s.value(2000.));
    }
    #[test]
    fn drag_targets_follow_fractional_pixel_scrolling() {
        assert_eq!(
            nearest_slot(12, 4, 90., 90., 80., 45.5, [58., 165.]),
            Some(4)
        );
        assert_eq!(nearest_slot(12, 4, 90., 90., 80., 0., [58., 165.]), Some(0));
    }
    #[test]
    fn hover_and_press_use_old_dock_values_and_then_stop() {
        let mut m = Motion::default();
        m.sync(&[("a".into(), [16., 80.])], 0., false);
        m.hover(Some("a".into()), [30., 100.], 0.);
        assert!(m.tick(150.));
        let v = m.visual("a", [0.; 2], 300.);
        assert!((v.scale - 1.055).abs() < 0.0001);
        assert!((v.lift + 1.5).abs() < 0.0001);
        assert!(!m.tick(301.));
        m.press(Some("a".into()), 400.);
        assert!((m.visual("a", [0.; 2], 700.).scale - 0.97).abs() < 0.0001);
    }
    #[test]
    fn retargeting_never_jumps() {
        let mut t = Tween::fixed(0.);
        t.target(1., 0., 200., EASE);
        let before = t.sample(70.);
        t.target(0., 70., 200., EASE);
        assert!((before - t.sample(70.)).abs() < 0.0001);
        assert_eq!(t.sample(300.), 0.);
    }
    #[test]
    fn placeholder_prevents_stationary_pointer_reordering_back() {
        let mut d = Drag::new(
            "a".into(),
            [0.; 2],
            [0.; 2],
            vec!["a".into(), "b".into(), "c".into()],
        );
        assert!(!d.update([3.9, 0.]));
        assert!(d.update([4., 0.]));
        assert!(d.reorder(2));
        assert!(!d.reorder(2));
        assert_eq!(d.preview, vec!["b", "c", "a"]);
    }
    #[test]
    fn flipped_positions_settle_after_260_ms() {
        let mut m = Motion::default();
        m.sync(&[("a".into(), [16., 80.])], 0., false);
        m.sync(&[("a".into(), [106., 80.])], 10., true);
        assert_eq!(m.visual("a", [0.; 2], 10.).position, [16., 80.]);
        assert_eq!(m.visual("a", [0.; 2], 270.).position, [106., 80.]);
        assert!(!m.tick(271.));
    }
    #[test]
    fn bezier_has_exact_endpoints() {
        assert_eq!(bezier(0., LIFT), 0.);
        assert_eq!(bezier(1., LIFT), 1.);
        assert!(bezier(0.5, LIFT) > 0.8);
    }
    #[test]
    fn low_power_scroll_and_animation_stay_at_least_60hz() {
        let _ui = crate::native_ui_test_lock();
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                set_low_power(self.0);
            }
        }
        let _reset = Reset(low_power());
        set_low_power(true);
        assert!(frame_interval_ms() <= 16);
        set_low_power(false);
        assert_eq!(frame_interval_ms(), 10);
    }
    #[test]
    fn parabolic_and_gaussian_magnification_wave_and_settle() {
        let center = [100., 50.];
        // 1. Direct hit on item center: scale must reach max_scale, push is 0, lift is negative
        let (scale, lift, push) = calculate_magnification_axis([100., 50.], center, 64., 1.4, 150., false, false);
        assert!((scale - 1.4).abs() < 0.001);
        assert!(lift < -5.0);
        assert_eq!(push, 0.0);

        // 2. Neighbor 40px away: smooth scale decay, push away from cursor
        let (n_scale, n_lift, n_push) = calculate_magnification_axis([100., 50.], [140., 50.], 64., 1.4, 150., false, false);
        assert!(n_scale > 1.0 && n_scale < 1.4);
        assert!(n_lift < 0.0);
        assert!(n_push > 0.0); // right neighbor pushed right

        // 3. Left neighbor pushed left
        let (_, _, left_push) = calculate_magnification_axis([100., 50.], [60., 50.], 64., 1.4, 150., false, false);
        assert!(left_push < 0.0);

        // 4. Outside influence radius: completely unmagnified (scale 1.0, lift 0.0, push 0.0)
        let (out_scale, out_lift, out_push) = calculate_magnification_axis([100., 50.], [300., 50.], 64., 1.4, 150., false, false);
        assert_eq!(out_scale, 1.0);
        assert_eq!(out_lift, 0.0);
        assert_eq!(out_push, 0.0);

        // 5. Gaussian curve behaves smoothly
        let (g_scale, g_lift, _) = calculate_magnification_axis([100., 50.], center, 64., 1.4, 150., true, false);
        assert!((g_scale - 1.4).abs() < 0.001);
        assert!(g_lift < -5.0);

        // 6. hover_magnified animates and returns to rest across screen edges
        let mut m = Motion::default();
        let layout = vec![("a".into(), [16., 80.]), ("b".into(), [80., 80.]), ("c".into(), [144., 80.])];
        m.sync(&layout, 0., false);
        // Bottom edge: lift is negative (moves up)
        m.hover_magnified(Some([48., 112.]), &layout, 64., 0., crate::model::ScreenEdge::Bottom);
        assert!(m.tick(60.));
        let va = m.visual("a", [0.; 2], 120.);
        assert!(va.scale > 1.1);
        assert!(va.lift < 0.0);

        // Top edge: lift is positive (moves down into canvas)
        m.hover_magnified(Some([48., 112.]), &layout, 64., 150., crate::model::ScreenEdge::Top);
        let va_top = m.visual("a", [0.; 2], 250.);
        assert!(va_top.lift > 0.0);

        // Cursor leaves dock -> all return to rest
        m.hover_magnified(None, &layout, 64., 300., crate::model::ScreenEdge::Bottom);
        assert!(m.tick(350.));
        let va_rest = m.visual("a", [0.; 2], 500.);
        assert!((va_rest.scale - 1.0).abs() < 0.001);
        assert!((va_rest.lift).abs() < 0.001);
    }
    #[test]
    fn auto_hide_offset_animates_and_settles() {
        let mut m = Motion::default();
        assert_eq!(m.hide_offset.sample(0.), 0.);
        m.hide_offset.target(1.0, 0., 220., MOVE);
        assert!(m.tick(100.));
        assert!(m.hide_offset.sample(100.) > 0.0);
        assert_eq!(m.hide_offset.sample(300.), 1.0);
        assert!(!m.tick(301.));

        m.hide_offset.target(0.0, 400., 200., LIFT);
        assert!(m.tick(450.));
        assert_eq!(m.hide_offset.sample(650.), 0.0);
        assert!(!m.tick(651.));
    }
    #[test]
    fn magnification_all_four_screen_edges_lift_and_push_away_from_bezel() {
        let mut m = Motion::default();
        let layout = vec![
            ("item1".into(), [20., 50.]),
            ("item2".into(), [20., 114.]),
            ("item3".into(), [20., 178.]),
        ];
        m.sync(&layout, 0., false);

        // Vertical dock on Left edge: cursor over item2 (y = 146). Lift must push rightward (+X)
        m.hover_magnified(Some([20., 146.]), &layout, 64., 0., crate::model::ScreenEdge::Left);
        assert!(m.tick(50.));
        let v2_left = m.visual("item2", [0.; 2], 120.);
        assert!(v2_left.lift > 0.0, "Left dock must lift to the right (+X)");
        assert!(v2_left.scale > 1.3);

        // Vertical dock on Right edge: lift must push leftward (-X)
        m.hover_magnified(Some([20., 146.]), &layout, 64., 150., crate::model::ScreenEdge::Right);
        let v2_right = m.visual("item2", [0.; 2], 250.);
        assert!(v2_right.lift < 0.0, "Right dock must lift to the left (-X)");

        // Immediate neighbor clearance: push must be substantial enough to prevent icon overlap
        // Cell size = 64, max_scale = 1.4 -> item growth = 0.4 * 64 * 0.5 = 12.8px
        let (n_scale, _, n_push) = calculate_magnification_axis([100., 50.], [140., 50.], 64., 1.4, 150., false, false);
        assert!(n_scale > 1.25);
        assert!(n_push > 6.0, "Neighbor push must be > 6px to prevent 12px overlap, got {n_push}");
    }
}
