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
                    || button == Credits
                    || SETTINGS_TABS.contains(&button)
                    || button == Quit
                    || settings_buttons(tab).contains(&button);
                assert_eq!(placement.is_some(), expected);
                if let Some((area, label, enabled)) = placement {
                    assert!(enabled && !label.is_empty());
                    assert!(area.left >= 0 && area.right <= client.right);
                    assert!(area.top >= 0 && area.bottom <= client.bottom);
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
        (Page::Incidents, "empty-history"),
        (Page::Incidents, "history"),
        (Page::Incidents, "compact-history"),
        (Page::Settings, "settings"),
        (Page::Presets, "profiles"),
        (Page::Cleanup, "cleanup"),
        (Page::Cleanup, "scanning"),
        (Page::Cleanup, "scan"),
        (Page::Cleanup, "compact-clean"),
        (Page::Credits, "credits"),
        (Page::Overview, "scaled"),
        (Page::Settings, "monitoring"),
        (Page::Settings, "alerts"),
    ] {
        v.navigate(page);
        if page == Page::Incidents {
            v.set_incidents(if name == "empty-history" {
                vec![]
            } else {
                fake_incidents()
            });
            if name == "compact-history" {
                v.change_incident(Older);
            }
            v.motion_enabled = false;
        } else {
            v.motion_enabled = true;
        }
        v.dpi = if name == "scaled" { 144 } else { 96 };
        v.set_busy(name == "scanning");
        v.config.cleanup.schedule = usize::from(name == "scanning");
        v.scan = if name == "scanning" {
            let progress = cleanup::Progress::default();
            progress
                .source
                .store(2, std::sync::atomic::Ordering::Relaxed);
            progress
                .checked
                .store(1216, std::sync::atomic::Ordering::Relaxed);
            ScanState::Running(std::sync::Arc::new(progress))
        } else if name == "scan" {
            ScanState::Done(
                cleanup::Summary {
                    counts: [123, 346, 15, 12, 65],
                    bytes: [124000000, 340000000, 48000000, 10500000, 16000000],
                    visited: [true; 5],
                    ..Default::default()
                },
                chrono::Local::now(),
            )
        } else {
            ScanState::Ready
        };
        v.entered = Instant::now() - Duration::from_secs(2);
        v.settings_tab = match name {
            "monitoring" => MonitorTab,
            "alerts" => AlertsTab,
            _ => GeneralTab,
        };
        unsafe {
            let (w, h) = if name.starts_with("compact") {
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
                v.chart_pointer(client, Some((465, 409)), true);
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
                if let Some((r, _, enabled)) = pos {
                    SetViewportOrgEx(dc, r.left, r.top, null_mut());
                    let mut item: DRAWITEMSTRUCT = std::mem::zeroed();
                    item.hDC = dc;
                    if !enabled {
                        item.itemState |= ODS_DISABLED;
                    }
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
                temp_c: Some(52. + 3. * ((t - 60.) * 0.25).sin() + 0.85 * ((t - 60.) * 0.8).sin()),
                power_w: Some(68.),
                util_pct: Some(12. + 6. * (t * 0.24).sin()),
                ..Default::default()
            }),
            on_battery: None,
            battery_pct: None,
            top_cpu: vec![],
            top_ram: [
                "Code.exe",
                "Browser.exe",
                "Design.exe",
                "Explorer.exe",
                "Music.exe",
            ]
            .into_iter()
            .zip([2645, 2187, 1350, 769, 403])
            .map(|(name, ram_mb)| crate::state::ProcInfo {
                name: name.to_string(),
                count: 1,
                cpu_pct: 1.,
                ram_mb,
            })
            .collect(),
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

#[test]
fn private_font_faces_are_selected_by_windows() {
    assert!(bundled_fonts());
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        for (size, weight, expected) in [
            (13, 400, "Inter"),
            (14, 600, "Inter SemiBold"),
            (28, 600, "Inter Display SemiBold"),
        ] {
            let f = font(96, size, weight);
            let prev = SelectObject(dc, f);
            let mut family = [0u16; 64];
            let n = GetTextFaceW(dc, 64, family.as_mut_ptr());
            SelectObject(dc, prev);
            DeleteObject(f);
            assert!(n > 0);
            let got = String::from_utf16_lossy(&family[..n as usize]);
            assert_eq!(got.trim_end_matches('\0'), expected);
        }
        DeleteDC(dc);
    }
}

#[test]
fn cleanup_actions_fit_and_require_an_explicit_scope() {
    for dpi in [84, 96, 120, 144, 192] {
        let mut v = View::new(dpi);
        v.navigate(Page::Cleanup);
        let client = rect(0, 0, px(MIN_WIDTH, dpi), px(MIN_HEIGHT, dpi));
        let button =
            |v: &View, b: Button| v.buttons(client)[BUTTONS.iter().position(|k| *k == b).unwrap()];
        assert!(!button(&v, AutoRemove).unwrap().2);
        v.config.cleanup.selected = [false; 5];
        assert!(!button(&v, StartScan).unwrap().2);
        assert!(!button(&v, ScanSchedule).unwrap().2);
        v.config.cleanup.selected = [true; 5];
        v.config.cleanup.schedule = 2;
        assert!(button(&v, AutoRemove).unwrap().2);
        for b in LOCATIONS {
            assert!(button(&v, b).unwrap().2);
        }
        v.set_busy(true);
        v.scan = ScanState::Running(Default::default());
        let (_, name, enabled) = button(&v, StartScan).unwrap();
        assert_eq!(name, "Cancel");
        assert!(enabled);
        for b in LOCATIONS
            .into_iter()
            .chain([FileAge, ScanSchedule, AutoRemove])
        {
            assert!(!button(&v, b).unwrap().2);
        }
        v.set_busy(false);
        v.scan = ScanState::Done(cleanup::Summary::default(), chrono::Local::now());
        assert!(button(&v, RemoveScan).is_none());
        if let ScanState::Done(ref mut s, _) = v.scan {
            s.counts[0] = 4;
        }
        assert!(button(&v, RemoveScan).unwrap().2);
        let mut seen = Vec::<RECT>::new();
        for (r, _, _) in v.buttons(client).into_iter().flatten() {
            assert!(
                r.left >= 0 && r.top >= 0 && r.right <= client.right && r.bottom <= client.bottom
            );
            for t in &seen {
                assert!(
                    r.bottom <= t.top
                        || r.top >= t.bottom
                        || r.left >= t.right
                        || r.right <= t.left,
                    "dpi {dpi}: {:?} and {:?}",
                    (r.left, r.top, r.right, r.bottom),
                    (t.left, t.top, t.right, t.bottom)
                );
            }
            seen.push(r);
        }
    }
}

#[test]
fn compact_history_preserves_recent_processes_and_live_data() {
    let mut hb = sample_history();
    for sample in hb.samples.iter_mut() {
        sample.top_cpu = sample.top_ram.clone();
    }
    let disk = hb.for_disk();
    assert_eq!(disk.samples.len(), hb.samples.len());
    for (i, s) in disk.samples.iter().rev().enumerate() {
        assert_eq!(s.top_cpu.len(), if i < 12 { 5 } else { 1 });
        assert_eq!(s.top_ram.len(), if i < 12 { 5 } else { 0 });
    }
    assert!(hb
        .samples
        .iter()
        .all(|s| s.top_cpu.len() == 5 && s.top_ram.len() == 5));
}

fn fake_incidents() -> Vec<crate::state::IncidentSummary> {
    use crate::diagnose::{self, CrashKind, Incident};
    let now = chrono::Local::now();
    let hb = sample_history();
    [1, 1, 6, 13, 22]
        .into_iter()
        .enumerate()
        .map(|(i, days)| {
            let date = now.date_naive() - chrono::Duration::days(days);
            let when = date
                .and_hms_opt(16 - i as u32, 42, 18)
                .unwrap()
                .and_local_timezone(chrono::Local)
                .earliest()
                .unwrap()
                .to_utc();
            let event = Incident {
                record_id: 41623 - i as u64 * 407,
                boot_time: when + chrono::Duration::minutes(1),
                crash_time: Some(when),
                kind: if i % 2 == 0 {
                    CrashKind::Bsod(0x116)
                } else {
                    CrashKind::PowerLoss
                },
                sleep_in_progress: false,
                bugcheck_text: None,
                dump_file: None,
                related: vec![],
            };
            let analysis = diagnose::analyze(&event, None);
            let mut s = crate::startup::summarize(&event, &analysis, None);
            if i == 0 {
                let mut r = hb.last().unwrap().clone();
                r.t = when - chrono::Duration::seconds(4);
                r.cpu_pct = 64.;
                r.ram_used_mb = 11360;
                r.gpu.as_mut().unwrap().temp_c = Some(74.);
                s.reading = Some(r);
            }
            s
        })
        .collect()
}

#[test]
fn timeline_cycles_events_on_one_date_and_preserves_selection_after_refresh() {
    let mut v = View::new(96);
    v.navigate(Page::Incidents);
    let mut events = fake_incidents();
    let json = serde_json::to_string(&events).unwrap();
    v.set_incidents(serde_json::from_str(&json).unwrap());
    assert!(v.selected_incident().unwrap().reading.is_some());
    let client = rect(0, 0, START_WIDTH, START_HEIGHT);
    let (left, right) = v.content(client);
    let pointer = Some((left + 18 + (right - left - 36) * 57 / 60, 218));
    assert!(v.incident_pointer(client, pointer, true));
    let second = events[1].id;
    assert_eq!(v.selected_incident().unwrap().id, second);
    assert!(v.selected_incident().unwrap().reading.is_none());
    v.change_incident(NextCause);
    v.change_incident(Newer);
    assert_eq!(v.selected_incident().unwrap().id, events[0].id);
    v.change_incident(Older);
    events.swap(0, 1);
    v.set_incidents(events);
    assert_eq!(v.selected_incident().unwrap().id, second);
    assert!(!v.incident_enabled(Newer));
    v.set_incidents(Vec::new());
    assert!(v.selected_incident().is_none());
    assert!(!v.incident_enabled(IncidentReport));
    let old: crate::state::IncidentSummary = serde_json::from_str(
        r#"{"id":7,"when":"2026-03-16T13:32:15Z","title":"Saved","details":"Older report"}"#,
    )
    .unwrap();
    assert!(old.reading.is_none());
    assert_eq!(old.details, "Older report");
}
