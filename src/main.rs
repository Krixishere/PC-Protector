//! PC Protector monitors performance in the background and combines
//! recent readings with Windows events after unexpected restarts.

#![windows_subsystem = "windows"]

mod appicon;
mod autostart;
mod cleanup;
mod dashboard;
mod diagnose;
mod events;
mod monitor;
mod nvml;
mod presets;
mod ram;
mod report;
mod startup;
mod state;
mod tray;
mod winutil;

use state::{heartbeat_path, save_json, Config, Heartbeat};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION};
use winutil::{log, message_box, open_path};

const TITLE: &str = "PC Protector";

const HELP: &str = "PC Protector | Windows system monitor

Usage
  PC-Protector.exe                     Open the dashboard
  PC-Protector.exe --licenses          Show bundled license notices
  PC-Protector.exe --status            Generate a system status report
  PC-Protector.exe --history           Show crash history for the last 30 days
  PC-Protector.exe --test-crash        Analyze the latest crash without marking it as seen
  PC-Protector.exe --optimize-ram      Trim memory of large, idle background processes
  PC-Protector.exe --clean-ram         Trim background working sets
  PC-Protector.exe --deep-clean        Also clear standby memory (administrator)
  PC-Protector.exe --enable-startup    Start in the tray at sign-in
  PC-Protector.exe --disable-startup   Remove the startup entry
  PC-Protector.exe --profile NAME      Apply gaming, balanced, quiet or crash-watch
  PC-Protector.exe --autostart         Start in the system tray

Add --no-open to skip opening reports and message boxes.
";

// Keep scripts written for earlier releases working.
fn normalize_arg(arg: String) -> String {
    match arg.as_str() {
        "--stan" => "--status",
        "--historia" => "--history",
        "--test-awarii" => "--test-crash",
        "--optymalizuj-ram" => "--optimize-ram",
        "--wyczysc-ram" => "--clean-ram",
        "--wyczysc-ram-pelne" => "--deep-clean",
        "--wlacz-autostart" => "--enable-startup",
        "--wylacz-autostart" => "--disable-startup",
        "--profil" => "--profile",
        "--bez-otwierania" => "--no-open",
        _ => return arg,
    }
    .into()
}

fn main() {
    winutil::install_panic_hook();
    let args: Vec<String> = std::env::args().skip(1).map(normalize_arg).collect();
    let no_open = args.iter().any(|a| a == "--no-open");
    let cmd = args
        .iter()
        .find(|a| a.as_str() != "--no-open")
        .map(String::as_str);

    let show = |p: &std::path::Path| {
        println!("Report saved to {}", p.display());
        if !no_open {
            open_path(p);
        }
    };

    match cmd {
        None => run_background(false),
        Some(autostart::ARG) => run_background(true),
        Some("--pomoc") | Some("--help") | Some("-h") => {
            winutil::attach_console();
            println!("{HELP}");
        }
        Some("--licenses") => {
            winutil::attach_console();
            println!("{}", include_str!("../LICENSES.txt"));
        }
        Some("--status") => {
            winutil::attach_console();
            let mut mon = monitor::Monitor::new();
            thread::sleep(std::time::Duration::from_millis(1500));
            let mut hb = Heartbeat::new();
            hb.push_sample(mon.sample());
            match report::status_report(&hb) {
                Ok(p) => show(&p),
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("--history") => {
            winutil::attach_console();
            match startup::history() {
                Ok((p, n)) => {
                    println!("Crashes found: {n}");
                    show(&p);
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("--test-crash") => {
            winutil::attach_console();
            match startup::check(state::load_heartbeat(), true) {
                Some(r) => {
                    println!("{}\n", r.message);
                    if let Some(path) = r.report {
                        show(&path);
                    }
                }
                None => println!("No crashes recorded in the past 30 days."),
            }
        }
        Some(c @ ("--optimize-ram" | "--clean-ram" | "--deep-clean")) => {
            winutil::attach_console();
            let mode = match c {
                "--optimize-ram" => ram::Mode::Optimize,
                "--deep-clean" => ram::Mode::Full,
                _ => ram::Mode::Clean,
            };
            match ram::clean(mode, None) {
                Ok(result) => {
                    let message = result.message();
                    println!("{message}");
                    if !no_open {
                        message_box(&message, "PC Protector · Memory", MB_ICONINFORMATION);
                    }
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    if !no_open {
                        message_box(&e.to_string(), "PC Protector · Memory", MB_ICONERROR);
                    }
                    std::process::exit(1);
                }
            }
        }
        Some(c @ ("--enable-startup" | "--disable-startup")) => {
            winutil::attach_console();
            let enabled = c == "--enable-startup";
            if let Err(e) = autostart::set(enabled) {
                eprintln!("Could not change startup. {e}");
                std::process::exit(1);
            }
            println!(
                "{}",
                if enabled {
                    "Startup enabled."
                } else {
                    "Startup disabled."
                }
            );
        }
        Some("--profile") => {
            winutil::attach_console();
            let name = args.iter().skip_while(|a| a.as_str() != "--profile").nth(1);
            match name.and_then(|n| presets::Preset::from_id(n)) {
                Some(p) => {
                    let cfg = Mutex::new(Config::load());
                    match presets::apply(p, &cfg) {
                        Ok(msg) => println!("{msg}"),
                        Err(e) => {
                            eprintln!("{e}");
                            std::process::exit(1);
                        }
                    }
                }
                None => {
                    eprintln!("Choose a profile from gaming, balanced, quiet or crash-watch.");
                    std::process::exit(1);
                }
            }
        }
        Some(other) => {
            winutil::attach_console();
            eprintln!("Unknown option: {other}\n\n{HELP}");
        }
    }
}

fn run_background(from_autostart: bool) {
    if !winutil::single_instance("Local\\StraznikPC_Instancja") {
        if !from_autostart && !dashboard::show_existing() {
            message_box(
                "PC Protector is already running. Look for its icon in the system tray.",
                TITLE,
                MB_ICONINFORMATION,
            );
        }
        return;
    }
    dashboard::enable_dpi();
    log(if from_autostart {
        "PC Protector started at sign-in"
    } else {
        "PC Protector started"
    });

    let cfg = Arc::new(Mutex::new(Config::load()));
    let prev = state::load_heartbeat();

    let hb = Arc::new(Mutex::new(Heartbeat::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let crash_flag = Arc::new(AtomicBool::new(false));
    let autostart_enabled = Arc::new(AtomicBool::new(autostart::is_enabled()));
    let new_incident = Arc::new(Mutex::new(None));
    let monitor_thread = monitor::spawn(hb.clone(), cfg.clone(), stop.clone());

    // Analyze the previous session without blocking tray startup.
    {
        let crash_flag = crash_flag.clone();
        let new_incident = new_incident.clone();
        thread::spawn(move || {
            if let Some(r) = startup::check(prev, false) {
                crash_flag.store(r.crash, Ordering::Relaxed);
                *new_incident.lock().unwrap() = r.incident;
                if let Some(path) = r.report {
                    log(&format!(
                        "Unexpected shutdown recorded. Report saved to {}",
                        path.display()
                    ));
                } else {
                    log("Unexpected shutdown recorded. See Diagnostics for details.");
                }
            }
        });
    }

    tray::run(
        hb.clone(),
        cfg,
        tray::TrayState {
            crash_flag,
            autostart_enabled,
            new_incident,
        },
        !from_autostart,
    );

    // Record a clean shutdown after the worker finishes.
    stop.store(true, Ordering::Relaxed);
    let _ = monitor_thread.join();
    let mut final_hb = hb.lock().unwrap().for_disk();
    final_hb.clean_exit = true;
    let _ = save_json(&heartbeat_path(), &final_hb, true);
    log("PC Protector closed");
}
