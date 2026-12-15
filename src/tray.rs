//! System tray menu and Windows message loop.

use crate::appicon::{self, Badge};
use crate::state::{reports_dir, Config, Heartbeat, IncidentSummary, Seen};
use crate::winutil::{log, message_box, open_path, run_elevated};
use crate::{autostart, dashboard::Dashboard, presets, ram};
use chrono::{Duration as ChronoDuration, Utc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MB_ICONERROR,
    MB_ICONINFORMATION, MSG, PM_REMOVE, QS_ALLINPUT, WM_QUIT,
};

/// Badge the shield to flag warnings and crashes.
fn make_icon(badge: Badge) -> Icon {
    const S: u32 = 32;
    Icon::from_rgba(appicon::render(S, badge), S, S).expect("tray icon")
}

fn tooltip(hb: &Heartbeat) -> String {
    let Some(s) = hb.last() else {
        return "PC Protector · Starting…".into();
    };
    let mut t = format!(
        "PC Protector\nCPU {:.0}% · RAM {:.0}%",
        s.cpu_pct,
        s.ram_pct()
    );
    if let Some(g) = &s.gpu {
        if let Some(temp) = g.temp_c {
            t.push_str(&format!(" · GPU {temp:.0}°C"));
        }
        if let Some(p) = g.power_w {
            t.push_str(&format!(" {p:.0}W"));
        }
    }
    t.chars().take(120).collect()
}

pub struct TrayState {
    pub crash_flag: Arc<AtomicBool>,
    pub autostart_enabled: Arc<AtomicBool>,
    pub new_incident: Arc<Mutex<Option<IncidentSummary>>>,
}

pub fn run(hb: Arc<Mutex<Heartbeat>>, cfg: Arc<Mutex<Config>>, ui: TrayState, show_panel: bool) {
    let mut panel = match Dashboard::new() {
        Ok(panel) => panel,
        Err(e) => {
            log(&format!("Could not create the dashboard. {e}"));
            message_box(
                &format!("Could not create the dashboard.\n{e}"),
                "PC Protector",
                MB_ICONERROR,
            );
            return;
        }
    };
    let menu = Menu::new();
    let i_status = MenuItem::new("Open PC Protector", true, None);
    let i_last = MenuItem::new("Latest crash", true, None);
    let i_hist = MenuItem::new("Crash history (30 days)", true, None);
    let i_optimize = MenuItem::new("Optimize RAM", true, None);
    let i_clean = MenuItem::new("Clean RAM", true, None);
    let i_clean_full = MenuItem::new("Deep clean (administrator)", true, None);
    let i_auto = CheckMenuItem::new(
        "Automatic RAM optimization",
        true,
        cfg.lock().unwrap().auto_clean_ram,
        None,
    );
    let i_autostart = CheckMenuItem::new(
        "Start with Windows",
        true,
        ui.autostart_enabled.load(Ordering::Relaxed),
        None,
    );
    let i_folder = MenuItem::new("Open reports folder", true, None);
    let i_quit = MenuItem::new("Quit PC Protector", true, None);

    let active = presets::current(&cfg.lock().unwrap());
    let profile_menu = Submenu::new("Profile", true);
    let i_presets: Vec<(presets::Preset, CheckMenuItem)> = presets::ALL
        .into_iter()
        .map(|p| {
            (
                p,
                CheckMenuItem::new(p.name(), true, active == Some(p), None),
            )
        })
        .collect();
    for (_, item) in &i_presets {
        let _ = profile_menu.append(item);
    }

    let sep = || PredefinedMenuItem::separator();
    let _ = menu.append(&i_status);
    let _ = menu.append(&profile_menu);
    let _ = menu.append(&sep());
    let _ = menu.append(&i_last);
    let _ = menu.append(&i_hist);
    let _ = menu.append(&sep());
    let _ = menu.append(&i_optimize);
    let _ = menu.append(&i_clean);
    let _ = menu.append(&i_clean_full);
    let _ = menu.append(&i_auto);
    let _ = menu.append(&sep());
    let _ = menu.append(&i_autostart);
    let _ = menu.append(&i_folder);
    let _ = menu.append(&sep());
    let _ = menu.append(&i_quit);

    let icons = [
        make_icon(Badge::None),
        make_icon(Badge::Warn),
        make_icon(Badge::Crash),
    ];
    // Allow the taskbar up to two minutes to become available during sign-in.
    let mut attempt = 0;
    let tray = loop {
        match TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip("PC Protector")
            .with_icon(icons[0].clone())
            .build()
        {
            Ok(t) => break t,
            Err(e) if attempt < 60 => {
                if attempt == 0 {
                    log(&format!("Waiting for the system tray. {e}"));
                }
                attempt += 1;
                thread::sleep(Duration::from_secs(2));
            }
            Err(e) => {
                log(&format!("Could not create the tray icon. {e}"));
                message_box(
                    &format!("Could not create the tray icon.\n{e}"),
                    "PC Protector",
                    MB_ICONERROR,
                );
                return;
            }
        }
    };
    if attempt > 0 {
        log(&format!("Created the tray icon after {attempt} retries"));
    }

    let mut current_icon = 0usize;
    let mut previous_tip = String::new();
    let mut last_ui = Instant::now() - Duration::from_secs(10);
    let mut msg: MSG = unsafe { std::mem::zeroed() };

    panel.poll(&hb, &cfg, &ui.crash_flag, &ui.autostart_enabled);
    if show_panel {
        panel.show();
    }

    'outer: loop {
        unsafe {
            MsgWaitForMultipleObjects(
                0,
                std::ptr::null(),
                0,
                panel.poll_interval_ms(),
                QS_ALLINPUT,
            );
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    break 'outer;
                }
                if !panel.dialog_message(&msg) {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        if let Some(incident) = ui.new_incident.lock().unwrap().take() {
            if cfg.lock().unwrap().open_crash_details {
                panel.show_incident(incident);
            }
        }

        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::DoubleClick { .. } = ev {
                panel.show();
            }
        }

        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            let id = ev.id();
            if id == i_status.id() {
                panel.show();
            } else if id == i_last.id() {
                match Seen::load().last_incident {
                    Some(incident) => panel.show_incident(incident),
                    None => panel.open_history(),
                }
            } else if id == i_hist.id() {
                panel.open_history();
            } else if id == i_optimize.id() {
                clean_ram(ram::Mode::Optimize);
            } else if id == i_clean.id() {
                clean_ram(ram::Mode::Clean);
            } else if id == i_clean_full.id() {
                if ram::is_admin() {
                    clean_ram(ram::Mode::Full);
                } else if !run_elevated("--deep-clean") {
                    log("Administrator request canceled");
                }
            } else if id == i_auto.id() {
                let mut c = cfg.lock().unwrap();
                let checked = i_auto.is_checked();
                if let Err(e) = c.update(true, |draft| draft.auto_clean_ram = checked) {
                    i_auto.set_checked(c.auto_clean_ram);
                    drop(c);
                    message_box(
                        &format!("Could not save your preference.\n{e}"),
                        "PC Protector",
                        MB_ICONERROR,
                    );
                }
            } else if id == i_autostart.id() {
                let want = i_autostart.is_checked();
                match autostart::set(want) {
                    Ok(()) => {
                        ui.autostart_enabled.store(want, Ordering::Relaxed);
                    }
                    Err(e) => {
                        i_autostart.set_checked(ui.autostart_enabled.load(Ordering::Relaxed));
                        message_box(
                            &format!("Could not change startup.\n{e}"),
                            "PC Protector",
                            MB_ICONERROR,
                        );
                    }
                }
            } else if id == i_folder.id() {
                open_path(&reports_dir());
            } else if id == i_quit.id() {
                break 'outer;
            } else if let Some((preset, _)) = i_presets.iter().find(|(_, item)| id == item.id()) {
                match presets::apply(*preset, &cfg) {
                    Ok(msg) => panel.notify(&msg),
                    Err(e) => {
                        message_box(&e, "PC Protector", MB_ICONERROR);
                    }
                }
            }
        }

        panel.poll(&hb, &cfg, &ui.crash_flag, &ui.autostart_enabled);
        if last_ui.elapsed() >= Duration::from_secs(2) {
            last_ui = Instant::now();
            let autostart_enabled = ui.autostart_enabled.load(Ordering::Relaxed);
            if i_autostart.is_checked() != autostart_enabled {
                i_autostart.set_checked(autostart_enabled);
            }
            let (auto_ram, active) = {
                let c = cfg.lock().unwrap();
                (c.auto_clean_ram, presets::current(&c))
            };
            if i_auto.is_checked() != auto_ram {
                i_auto.set_checked(auto_ram);
            }
            for (p, item) in &i_presets {
                if item.is_checked() != (active == Some(*p)) {
                    item.set_checked(active == Some(*p));
                }
            }
            let (tip, warn) = {
                let h = hb.lock().unwrap();
                let recent = h
                    .warnings
                    .back()
                    .map_or(false, |w| Utc::now() - w.t < ChronoDuration::minutes(10));
                (tooltip(&h), recent)
            };
            if tip != previous_tip && tray.set_tooltip(Some(tip.as_str())).is_ok() {
                previous_tip = tip;
            }
            let want = if ui.crash_flag.load(Ordering::Relaxed) {
                2
            } else if warn {
                1
            } else {
                0
            };
            if want != current_icon {
                current_icon = want;
                let _ = tray.set_icon(Some(icons[want].clone()));
            }
        }
    }
}

fn clean_ram(mode: ram::Mode) {
    thread::spawn(move || {
        let (message, icon) = match ram::clean(mode, None) {
            Ok(result) => (result.message(), MB_ICONINFORMATION),
            Err(e) => (e.to_string(), MB_ICONERROR),
        };
        message_box(&message, "PC Protector · Memory", icon);
    });
}
