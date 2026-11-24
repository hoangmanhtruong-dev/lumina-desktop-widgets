use super::*;
use super::{
    header::{header_icon, SETTINGS_SVG},
    layout::{self, height, row_layout},
};
use crate::render::Canvas;
    fn gallery() -> Vec<Row> {
        vec![
            Row::choices(
                19,
                "Language",
                "auto",
                vec![
                    Choice::new("auto", "Follow Windows", None),
                    Choice::new("en", "English", None),
                    Choice::new("vi", "Tiếng Việt", None),
                ],
            ),
            Row::section("Widgets"),
            Row::Widget {
                id: 1000,
                settings_id: 1001,
                pin_id: 1002,
                label: "Clock".into(),
                hint: "Time and date at a glance.".into(),
                value: true,
                pinned: true,
            },
            Row::Widget {
                id: 1003,
                settings_id: 0,
                pin_id: 0,
                label: "App Dock".into(),
                hint: "The glass app launcher.".into(),
                value: false,
                pinned: false,
            },
            Row::Widget {
                id: 1006,
                settings_id: 1007,
                pin_id: 1008,
                label: "Calendar".into(),
                hint: "This month.".into(),
                value: false,
                pinned: false,
            },
            Row::section("Background"),
            Row::toggle(1, "Frosted glass", "Blend with wallpaper", true),
            Row::toggle(4, "Low power", "", false),
            Row::slider(2, "Glass tint", 18., 0., 100., "%"),
            Row::choices(6, "Palette", crate::surface::PRESETS[0].0, palette_choices()),
            Row::templates(
                3,
                "Widget template",
                "standard",
                vec![
                    Choice::new("standard", "Standard", None),
                    Choice::new("compact", "Compact", None),
                    Choice::new("dashboard", "Dashboard", None),
                ],
                crate::widget_templates::Preview::Clock,
            ),
            Row::section("Window"),
            Row::button(9, "Edit controls"),
            Row::accent_button(10, "Upgrade", 0x7c9cff),
            Row::note("All controls run natively."),
            Row::highlight_note("Update available", 0xe5881e),
        ]
    }
    #[test]
    fn settings_snapshots_stay_pixel_identical() {
        if std::env::var_os("LUMEN_SETTINGS_SNAPSHOTS").is_none() {
            return;
        }
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        unsafe {
            let glass = Rc::new(RefCell::new(Glass::new(13., 1.)));
            let host = Host::create(
                null_mut(),
                "Gallery settings",
                "Changes apply only to Gallery.",
                glass,
                gallery(),
                WM_APP + 84,
            )
            .unwrap();
            let hwnd = host.hwnd();
            let cases: [(&str, f32, f32, f32, f32, Option<Target>, Option<Target>); 6] = [
                ("gallery-1x-top", 1., 568., 668., 0., None, None),
                ("gallery-1x-scrolled", 1., 568., 668., 260., None, None),
                ("gallery-150-top", 1.5, 568., 668., 0., None, None),
                ("gallery-narrow", 1., 420., 360., 0., None, None),
                ("gallery-focus-toggle", 1., 568., 668., 380., Some(Target::Toggle(1)), None),
                ("gallery-pressed-button", 1., 568., 668., 10000., Some(Target::Button(9)), Some(Target::Button(9))),
            ];
            for (name, dpi, w, h, scroll, focus, pressed) in cases {
                {
                    let mut s = host.state.borrow_mut();
                    s.dpi = dpi;
                    s.key.clear();
                    s.content_cache = None;
                }
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    (w * dpi) as i32,
                    (h * dpi) as i32,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let mut s = host.state.borrow_mut();
                s.scroll = scroll;
                s.focus = focus;
                s.pressed = pressed;
                s.paint();
                let f = s.frame.as_ref().unwrap();
                snapshot_check(name, f.width as u32, f.height as u32, &f.snapshot());
            }
            // Hover, a mid-animation toggle overlay and the light theme.
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                568,
                668,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let mut s = host.state.borrow_mut();
            s.dpi = 1.;
            s.focus = None;
            s.pressed = None;
            s.scroll = 380.;
            s.hover = Some(Target::Toggle(4));
            s.content_cache = None;
            s.paint();
            let f = s.frame.as_ref().unwrap();
            snapshot_check("gallery-hover-toggle", f.width as u32, f.height as u32, &f.snapshot());

            s.hover = None;
            let mut tween = crate::motion::Tween::fixed(0.);
            tween.target(1., s.now(), 1e9, theme::motion::TOGGLE_CURVE);
            s.toggles.insert(4, tween);
            s.paint();
            assert!(s.overlays.iter().any(|o| o.id == 4), "animating toggle must be an overlay");
            s.toggles.clear();

            s.pal = theme::palette(true, None);
            s.key.clear();
            s.content_cache = None;
            s.scroll = 0.;
            s.paint();
            let f = s.frame.as_ref().unwrap();
            snapshot_check("gallery-light", f.width as u32, f.height as u32, &f.snapshot());
        }
    }
    fn paged() -> Vec<Page> {
        let page = |key: &str, label: &str, icon, rows| Page {
            key: key.into(),
            label: label.into(),
            description: format!("About {label}."),
            icon,
            badge: None,
            rows,
        };
        vec![
            page("widgets", "Widgets", PageIcon::Widgets, gallery()[1..5].to_vec()),
            page("look", "Appearance", PageIcon::Appearance, gallery()[5..11].to_vec()),
            Page {
                badge: Some("PRO".into()),
                ..page("pro", "Lumina Pro", PageIcon::Pro, gallery()[11..].to_vec())
            },
        ]
    }
    #[test]
    fn pages_switch_keep_edits_and_pin_the_navigation_while_scrolling() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        unsafe {
            let glass = Rc::new(RefCell::new(Glass::new(13., 1.)));
            let mut host = Host::create(null_mut(), "Paged", "", glass, vec![], WM_APP + 84).unwrap();
            host.set_pages(paged());
            let hwnd = host.hwnd();
            SetWindowPos(hwnd, null_mut(), 0, 0, 880, 520, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            assert_eq!(host.active_page().as_deref(), Some("widgets"));
            {
                let mut s = host.state.borrow_mut();
                s.dpi = 1.;
                s.paint();
                let nav_hits = s.hits.iter().filter(|h| matches!(h.target, Target::Page(_))).count();
                assert_eq!(nav_hits, 3);
                assert!(
                    s.hits.iter().all(|h| !matches!(h.target, Target::Toggle(_)) || h.rect[0] >= metrics::NAV_WIDE),
                    "content must sit right of the navigation"
                );
                let f = s.frame.as_ref().unwrap();
                snapshot_check("paged-wide", f.width as u32, f.height as u32, &f.snapshot());

                s.activate(Target::Page(1));
                assert!(s.rows.iter().any(|r| matches!(r, Row::Toggle { id: 1, .. })));
                s.activate(Target::Toggle(1)); // Frosted glass: true → false
                s.stop_animation();
                s.activate(Target::Page(0));
                s.activate(Target::Page(1));
                assert!(s
                    .rows
                    .iter()
                    .any(|r| matches!(r, Row::Toggle { id: 1, value: false, .. })));

                // Scrolling must leave the navigation pixels exactly as the backdrop has them
                // (from x = 8: the outermost columns carry the window edge mask).
                s.scroll = 120.;
                s.paint();
                let f = s.frame.as_ref().unwrap();
                let back = s.backdrop.as_ref().unwrap();
                let (frame_px, back_px) = (f.snapshot(), back.snapshot());
                let stride = f.width as usize * 4;
                let nav_px = metrics::NAV_WIDE as usize * 4;
                for y in [200usize, 300, 400] {
                    assert_eq!(
                        frame_px[y * stride + 32..y * stride + nav_px],
                        back_px[y * stride + 32..y * stride + nav_px],
                        "navigation row {y} was overwritten by content"
                    );
                }
            }
            assert_eq!(host.active_page().as_deref(), Some("look"));
            host.set_pages(paged());
            assert_eq!(host.active_page().as_deref(), Some("look"), "refresh keeps the page");
            // Narrow windows collapse the navigation to an icon rail.
            SetWindowPos(hwnd, null_mut(), 0, 0, 600, 520, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            let mut s = host.state.borrow_mut();
            s.key.clear();
            s.content_cache = None;
            s.paint();
            assert!(s
                .hits
                .iter()
                .filter(|h| matches!(h.target, Target::Page(_)))
                .all(|h| h.rect[2] <= metrics::NAV_RAIL));
            let f = s.frame.as_ref().unwrap();
            snapshot_check("paged-rail", f.width as u32, f.height as u32, &f.snapshot());
        }
    }
    #[test]
    fn settings_open_beside_the_widget_instead_of_covering_it() {
        let rect = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        let work = rect(0, 0, 1920, 1030);
        let overlaps = |o: RECT, (x, y): (i32, i32), w: i32, h: i32| {
            x < o.right && x + w > o.left && y < o.bottom && y + h > o.top
        };
        // The reported case: a clock at the left edge, behind the old centred window.
        let clock = rect(-2, 323, 256, 528);
        let at = beside(clock, 710, 835, work, 12);
        assert_eq!(at, (268, 195));
        assert!(!overlaps(clock, at, 710, 835));
        // A widget at the right edge gets its settings on the left.
        let right = rect(1600, 100, 1900, 400);
        let at = beside(right, 710, 835, work, 12);
        assert_eq!(at.0, 1600 - 12 - 710);
        assert!(!overlaps(right, at, 710, 835));
        // No room on either side: stay inside the work area.
        let wide = rect(300, 100, 1700, 400);
        let (x, y) = beside(wide, 710, 835, work, 12);
        assert!(x >= 0 && x + 710 <= 1920 && y >= 0 && y + 835 <= 1030);
    }
    #[test]
    fn empty_group_headings_are_dropped() {
        let mut rows = vec![
            Row::section("Appearance"),
            Row::toggle(1, "A", "", true),
            Row::section("Empty"),
            Row::section("Window"),
            Row::toggle(2, "B", "", false),
            Row::section("Trailing"),
        ];
        model::prune_empty_sections(&mut rows);
        let headings: Vec<_> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Section(label) => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(headings, ["Appearance", "Window"]);
        assert_eq!(rows.len(), 4);
    }
    #[test]
    fn theme_accent_stays_legible_in_both_themes() {
        for raw in [0x00d47800, 0x0000ffff, 0x00202020, 0x00f0f0f0, 0x00b469ff] {
            let dark = theme::palette(false, Some(raw));
            assert!(crate::contrast::luminance(dark.accent) >= 0.3, "{raw:06x} too dark on dark");
            let light = theme::palette(true, Some(raw));
            assert!(crate::contrast::luminance(light.accent) <= 0.18, "{raw:06x} too light on light");
        }
    }
    #[test]
    fn widget_grid_keeps_cards_and_following_sections_separate() {
        let mut rows = vec![Row::section("Widgets")];
        for id in 0..5 {
            rows.push(Row::Widget {
                id,
                settings_id: id + 100,
                pin_id: id + 200,
                label: "Widget".into(),
                hint: String::new(),
                value: true,
                pinned: false,
            });
        }
        rows.push(Row::section("General"));
        rows.push(Row::toggle(20, "Start with Windows", "", true));
        let wide = row_layout(&rows, layout::Area::full(568.));
        assert_eq!(wide[1][1], wide[2][1]);
        assert!(wide[1][2] < wide[2][0]);
        assert_eq!(wide[3][1], wide[4][1]);
        assert!(wide[5][3] < wide[6][1]);
        let narrow = row_layout(&rows, layout::Area::full(420.));
        assert!(narrow[1][3] < narrow[2][1]);
        for (rect, row) in wide.iter().zip(&rows) {
            assert!(rect[0] >= 16. && rect[2] <= 552.);
            if matches!(row, Row::Widget { .. }) {
                assert!(rect[2] - rect[0] >= 200.);
            }
        }
    }
    fn rows() -> Vec<Row> {
        vec![
            Row::section("Background"),
            Row::toggle(1, "Frosted glass", "Blend with wallpaper", true),
            Row::slider(2, "Glass tint", 18., 0., 100., "%"),
            Row::choices(
                3,
                "Theme",
                "lumen",
                vec![
                    Choice::new("lumen", "Lumina Desktop Widgets", None),
                    Choice::new("paper", "Paper", None),
                ],
            ),
            Row::section("Window"),
            Row::toggle(4, "Example toggle", "Example description", false),
        ]
    }
    #[test]
    fn template_cards_render_and_dispatch_the_selected_key() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        unsafe {
            let mut host = Host::create(
                null_mut(),
                "Templates",
                "",
                Rc::new(RefCell::new(Glass::new(13., 1.))),
                vec![Row::templates(
                    3,
                    "Clock template",
                    "flip-light",
                    vec![
                        Choice::new("flip-light", "Flip White", None),
                        Choice::new("analog", "Analog Dial", None),
                    ],
                    crate::widget_templates::Preview::Clock,
                )],
                WM_APP + 84,
            ).unwrap();
            let (_, _, before) = host.render_for_test();
            {
                let mut state = host.state.borrow_mut();
                let cards: Vec<_> = state.hits.iter().filter(|hit| {
                    matches!(hit.target, Target::Choice(3, _))
                }).collect();
                assert_eq!(cards.len(), 2);
                assert!(cards[1].rect[3] - cards[1].rect[1] > 85.);
                state.activate(Target::Choice(3, 1));
            }
            let (_, _, after) = host.render_for_test();
            assert_ne!(before, after);
            assert_eq!(host.take_changes(), vec![Change { id: 3, value: Value::Choice("analog".into()) }]);
        }
    }
    #[test]
    fn dock_metrics_and_header_use_the_outline_gear() {
        assert_eq!(height(&Row::section("Background"), 568.), metrics::SECTION_HEIGHT);
        assert!(SETTINGS_SVG.contains("cx=\"12\" cy=\"12\" r=\"3\""));
        for (_, r) in widget_header_hits(240.) {
            assert_eq!(r[2] - r[0], 32.);
            assert_eq!(r[3] - r[1], 32.);
            assert!(r[1] >= WIDGET_HEADER_TOP && r[3] <= WIDGET_HEADER_TOP + WIDGET_HEADER_HEIGHT);
        }
    }
    #[test]
    fn hidden_settings_render_scroll_dispatch_and_release_buffers_at_multiple_dpi() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = crate::render::Runtime::start().unwrap();
        unsafe {
            let glass = Rc::new(RefCell::new(Glass::new(13., 1.)));
            let revision = glass.borrow().revision();
            let mut host = Host::create(
                null_mut(),
                "Test settings",
                "Changes apply only to Test.",
                glass.clone(),
                rows(),
                WM_APP + 84,
            )
            .unwrap();
            let hwnd = host.hwnd();
            for dpi in [1., 1.25, 1.5, 2.] {
                host.state.borrow_mut().dpi = dpi;
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    (420. * dpi) as i32,
                    (360. * dpi) as i32,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let mut s = host.state.borrow_mut();
                s.scroll = 10000.;
                s.paint();
                assert!(s.scroll > 0.);
                assert!(s
                    .hits
                    .iter()
                    .all(|h| h.target == Target::Close || h.rect[1] >= metrics::HEADER && h.rect[3] <= 360. - metrics::FOOTER));
                assert!(s
                    .frame
                    .as_ref()
                    .unwrap()
                    .snapshot()
                    .chunks_exact(4)
                    .any(|p| p[3] > 200));
            }
            {
                let mut s = host.state.borrow_mut();
                s.activate(Target::Toggle(1));
                s.slide(2, 28.);
                s.slide(2, 10000.);
                s.activate(Target::Choice(3, 1));
            }
            let changes = host.take_changes();
            assert_eq!(changes.len(), 3);
            assert!(changes.contains(&Change {
                id: 1,
                value: Value::Bool(false)
            }));
            assert!(changes.contains(&Change {
                id: 2,
                value: Value::Number(100.)
            }));
            assert!(changes.contains(&Change {
                id: 3,
                value: Value::Choice("paper".into())
            }));
            assert_eq!(
                glass.borrow().revision(),
                revision,
                "UI controls must not mutate the shared wallpaper/blur source"
            );
            host.hide();
            {
                let s = host.state.borrow();
                assert!(s.frame.is_none() && s.backdrop.is_none() && s.shadow.is_none());
            }
            host.set_rows(rows());
            host.render_for_test();
            assert_eq!(host.hwnd(), hwnd);
            assert!(!host.is_visible());
        }
    }
    #[test]
    fn shared_header_cache_survives_successive_renderer_sessions() {
        let _lock = crate::native_ui_test_lock();
        for _ in 0..2 {
            let _runtime = crate::render::Runtime::start().unwrap();
            unsafe {
                let buffer = Buffer::plain(240, 56, 1.).unwrap();
                let icon = header_icon(0, 1., 0xffffff).unwrap();
                let canvas = Canvas::new(buffer.dc, 1.);
                canvas.image_alpha(&icon, [8., 8., 24., 24.], 1.);
                drop(canvas);
                assert!(buffer.snapshot().chunks_exact(4).any(|p| p[0] > 0));
            }
        }
    }
