use super::*;

#[test]
fn animations_stop_on_the_final_frame_and_target_only_changed_controls() {
    let mut v = View::new(96);
    v.motion_enabled = true;
    v.navigate(Page::Settings);
    let client = rect(0, 0, MIN_WIDTH, MIN_HEIGHT);
    let placements = v.buttons(client);
    assert!(v.in_motion());
    v.entered = Instant::now() - PAGE_TOTAL;
    assert!(!v.in_motion());
    assert_eq!(v.button_alpha(AutoRam), 255);
    assert_eq!(
        placements.map(|p| p.is_some()),
        v.buttons(client).map(|p| p.is_some())
    );
    v.switch_changed(AutoRam);
    let id = BUTTONS.iter().position(|&b| b == AutoRam).unwrap();
    assert_eq!(v.frame_targets(), (false, 1 << id));
    v.changed_switch = Some((AutoRam, Instant::now() - SWITCH_MOTION));
    assert!(!v.in_motion());
    v.select_settings(MonitorTab);
    assert!(v.frame_targets().0);
    v.changed_tab = Some(Instant::now() - PAGE_MOTION);
    assert!(!v.in_motion());
    v.navigate(Page::Overview);
    v.entered = Instant::now() - PAGE_TOTAL;
    v.meters[0].to = 50.;
    v.meters[0].changed = Instant::now();
    assert_eq!(v.frame_targets(), (true, 0));
    v.meters[0].changed = Instant::now() - METER_MOTION;
    assert!(!v.in_motion());
}

#[test]
fn settings_controls_fit_at_minimum_size_and_respect_reduced_motion() {
    for dpi in [96, 120, 144, 192] {
        let mut v = View::new(dpi);
        v.config.animations = false;
        v.refresh_motion_preference();
        v.navigate(Page::Settings);
        let client = rect(0, 0, px(MIN_WIDTH, dpi), px(MIN_HEIGHT, dpi));
        for tab in SETTINGS_TABS {
            v.select_settings(tab);
            assert!(!v.in_motion());
            let mut shown = Vec::<RECT>::new();
            for (button, placement) in BUTTONS.into_iter().zip(v.buttons(client)) {
                let expected = NAV.contains(&button)
                    || button == ProfileLink
                    || SETTINGS_TABS.contains(&button)
                    || button == Quit
                    || settings_buttons(tab).contains(&button);
                assert_eq!(placement.is_some(), expected);
                if let Some((area, label, enabled)) = placement {
                    assert!(enabled && !label.is_empty());
                    assert!(area.left >= 0 && area.right <= client.right);
                    assert!(area.top >= 0 && area.bottom <= client.bottom - px(46, dpi));
                    for other in &shown {
                        assert!(
                            area.bottom <= other.top
                                || area.top >= other.bottom
                                || area.right <= other.left
                                || area.left >= other.right
                        );
                    }
                    shown.push(area);
                }
            }
        }
    }
}

// Use the native renderer and synthetic telemetry for a repeatable, offline layout check.
#[test]
#[ignore = "writes dashboard previews to target"]
fn render_previews() {
    gfx::startup();
    let mut v = View::new(96);
    v.entered = Instant::now() - Duration::from_secs(2);
    v.motion_enabled = true;
    v.autostart = AutoStatus::On;
    v.preset = Some(Preset::Balanced);
    v.threads = 16;
    let hb = sample_history();
    v.set_metrics(&hb);
    v.motion_enabled = true;
    for m in &mut v.meters {
        m.changed = Instant::now() - METER_MOTION;
    }
    std::fs::create_dir_all("target").unwrap();
    for (page, name) in [
        (Page::Overview, "overview"),
        (Page::Overview, "compact"),
        (Page::Overview, "inspection"),
        (Page::Diagnostics, "diagnostics"),
        (Page::Settings, "settings"),
        (Page::Presets, "profiles"),
        (Page::Cleanup, "cleanup"),
        (Page::Cleanup, "scan"),
        (Page::Overview, "scaled"),
        (Page::Settings, "monitoring"),
        (Page::Settings, "alerts"),
    ] {
        v.navigate(page);
        v.dpi = if name == "scaled" { 144 } else { 96 };
        v.previews = if name == "scan" {
            [Some((216, "530 MB".into())), Some((47, "8.4 MB".into()))]
        } else {
            [None, None]
        };
        v.entered = Instant::now() - Duration::from_secs(2);
        v.settings_tab = match name {
            "monitoring" => MonitorTab,
            "alerts" => AlertsTab,
            _ => GeneralTab,
        };
        unsafe {
            let (w, h) = if name == "compact" {
                (MIN_WIDTH, MIN_HEIGHT)
            } else {
                (px(START_WIDTH, v.dpi), px(START_HEIGHT, v.dpi))
            };
            let dc = CreateCompatibleDC(null_mut());
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            let header = &mut bmi.bmiHeader;
            header.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            header.biWidth = w;
            header.biHeight = h;
            header.biPlanes = 1;
            header.biBitCount = 32;
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!bitmap.is_null());
            let old = SelectObject(dc, bitmap);
            let client = rect(0, 0, w, h);
            if name == "inspection" {
                v.chart_pointer(client, Some((702, 369)), true);
            }
            if page == Page::Overview {
                let mut timings = Vec::new();
                for frame in 0..32 {
                    let start = Instant::now();
                    for m in &mut v.meters {
                        m.changed = start - METER_MOTION * frame / 31;
                    }
                    super::super::motion::paint_window(&v, dc, client);
                    GdiFlush();
                    timings.push(start.elapsed());
                }
                timings.sort_unstable();
                println!(
                    "Native overview render at {w}x{h}, median {:?}, p95 {:?}",
                    timings[16], timings[30]
                );
            }
            super::super::motion::paint_window(&v, dc, client);
            for (index, (button, pos)) in BUTTONS.into_iter().zip(v.buttons(client)).enumerate() {
                if let Some((r, _, _)) = pos {
                    SetViewportOrgEx(dc, r.left, r.top, null_mut());
                    let mut item: DRAWITEMSTRUCT = std::mem::zeroed();
                    item.hDC = dc;
                    item.rcItem = rect(0, 0, r.right - r.left, r.bottom - r.top);
                    super::super::motion::paint_button(&v, &item, button, index);
                }
            }
            GdiFlush();
            let len = (w * h * 4) as u32;
            let mut out = b"BM".to_vec();
            for value in [
                54 + len,
                0,
                54,
                40,
                w as u32,
                h as u32,
                0x200001,
                0,
                len,
                0,
                0,
                0,
                0,
            ] {
                out.extend(value.to_le_bytes());
            }
            out.extend_from_slice(std::slice::from_raw_parts(bits.cast::<u8>(), len as usize));
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
            std::fs::write(format!("target/{name}.bmp"), out).unwrap();
        }
    }
}

pub(super) fn sample_history() -> Heartbeat {
    use crate::state::{GpuSample, Sample};
    let mut hb = Heartbeat::new();
    let end = DateTime::parse_from_rfc3339("2026-03-16T13:32:15Z")
        .unwrap()
        .to_utc();
    let cpu = [
        14, 16, 19, 17, 15, 21, 30, 27, 42, 37, 29, 25, 24, 16, 14, 19, 22, 18, 14, 15, 19, 32, 55,
        62, 47, 38, 34, 35, 27, 20, 19, 23, 17, 15, 24, 23, 29, 38, 32, 30, 42, 37, 26, 18, 14, 13,
        16, 27, 31, 25, 19, 22, 35, 49, 43, 33, 30, 24, 22, 20, 24,
    ];
    for (i, pct) in cpu.iter().enumerate() {
        let t = i as f32;
        let ram = 46.
            + 3. * (t * 0.25).sin()
            + 0.75 * (t * 0.81).sin()
            + if i > 20 && i < 42 { 5. } else { 0. };
        hb.push_sample(Sample {
            t: end - chrono::Duration::seconds((60 - i as i64) * 5),
            cpu_pct: *pct as f32,
            ram_used_mb: (ram * 163.84) as u64,
            ram_total_mb: 16384,
            cpu_temp_c: None,
            gpu: Some(GpuSample {
                name: "NVIDIA GeForce RTX 4070".into(),
                temp_c: Some(52.),
                power_w: Some(68.),
                util_pct: Some(12. + 6. * (t * 0.24).sin()),
                ..Default::default()
            }),
            on_battery: None,
            battery_pct: None,
            top_cpu: vec![],
            top_ram: vec![],
        });
    }
    hb
}

#[test]
fn overview_actions_fit_and_switch_to_diagnosis_after_a_crash() {
    for dpi in [84, 96, 120, 144, 192] {
        let mut view = View::new(96);
        view.dpi = dpi;
        let client = rect(0, 0, px(MIN_WIDTH, dpi), px(MIN_HEIGHT, dpi));
        for crash in [true, false] {
            view.crash = crash;
            let mut shown = Vec::<RECT>::new();
            for (button, pos) in BUTTONS.into_iter().zip(view.buttons(client)) {
                if button == LastReport {
                    assert_eq!(pos.is_some(), crash);
                }
                if button == HealthLink {
                    assert_ne!(pos.is_some(), crash);
                }
                let Some((area, _, enabled)) = pos else {
                    continue;
                };
                if button == GpuLine {
                    assert!(!enabled);
                }
                assert!(area.left >= 0 && area.right <= client.right);
                assert!(area.top >= 0 && area.bottom <= client.bottom);
                for rect in &shown {
                    assert!(
                        area.bottom <= rect.top
                            || area.top >= rect.bottom
                            || area.right <= rect.left
                            || area.left >= rect.right,
                        "{} overlaps another control at {dpi} dpi",
                        button.label()
                    );
                }
                shown.push(area);
            }
        }
    }
}
