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
    v.series[0] = vec![1.0, 2.0, 3.0];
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
    v.sample_time = Some(Utc::now());
    v.ram = Some((42.0, 6.7, 16.0));
    v.cpu = Some(18.0);
    v.gpu = Some(52.0);
    v.gpu_name = Some("GeForce RTX 3060".into());
    for (i, val) in [42.0, 18.0, 52.0].into_iter().enumerate() {
        v.meters[i].to = val;
        v.meters[i].changed = Instant::now() - METER_MOTION;
        v.series[i] = (0..48)
            .map(|t| val + (t as f32 * (0.32 + i as f32)).sin() * 4.0 + ((t * 13 + 1) % 9) as f32)
            .collect();
    }
    std::fs::create_dir_all("target").unwrap();
    for (page, name) in [
        (Page::Overview, "overview"),
        (Page::Settings, "settings"),
        (Page::Presets, "profiles"),
        (Page::Cleanup, "cleanup"),
        (Page::Settings, "monitoring"),
        (Page::Settings, "alerts"),
    ] {
        v.navigate(page);
        v.entered = Instant::now() - Duration::from_secs(2);
        v.settings_tab = match name {
            "monitoring" => MonitorTab,
            "alerts" => AlertsTab,
            _ => GeneralTab,
        };
        unsafe {
            let (w, h) = (MIN_WIDTH, MIN_HEIGHT);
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
            if page == Page::Overview {
                for i in 0..3 {
                    v.previous_series[i] = std::iter::once(20.0)
                        .chain(v.series[i].iter().take(SERIES_LEN - 1).copied())
                        .collect();
                }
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
