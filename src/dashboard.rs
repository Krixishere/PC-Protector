//! Native Win32 dashboard sharing the tray monitor.

mod gfx;
mod motion;
mod specs;
mod view;

use crate::cleanup::{self, Outcome, Preview};
use crate::state::{reports_dir, Config, Heartbeat, IncidentSummary, Seen};
use crate::winutil::{open_path, run_elevated, wide};
use crate::{appicon, autostart, presets, ram, report, startup};
use std::cell::{Cell, RefCell};
use std::io;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use view::ScanState;
use view::{Button, Page, View, BUTTONS, MIN_HEIGHT, MIN_WIDTH, START_HEIGHT, START_WIDTH};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, IsWindowEnabled, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "PCProtector.Panel";
const SHOW_PANEL: u32 = WM_APP + 1;
const WINDOW_STYLE: u32 = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
const MOTION_TIMER: usize = 1;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

fn setting_choices(button: Button, c: &Config) -> (&'static [u64], &'static str, u64) {
    match button {
        Button::Interval => (&[2, 3, 5, 10, 15, 20], " s", c.interval_secs),
        Button::Retention => (&[10, 15, 20, 30, 60], " min", c.history_minutes.into()),
        Button::EventCheck => (&[20, 30, 60, 120, 300], " s", c.hw_check_secs),
        Button::Threshold => (&[80, 85, 90, 92, 95], "%", c.auto_clean_threshold as u64),
        Button::RamAlert => (&[80, 85, 88, 90, 92, 94, 95], "%", c.ram_warn as u64),
        Button::GpuAlert => (&[70, 75, 80, 83, 85, 87, 90], " °C", c.gpu_temp_warn as u64),
        Button::CpuAlert => (
            &[70, 75, 80, 85, 90, 92, 94, 95],
            " °C",
            c.cpu_temp_warn as u64,
        ),
        Button::BatteryAlert => (&[5, 10, 15, 20, 25, 30], "%", c.battery_warn.into()),
        _ => unreachable!(),
    }
}

// Release the configuration lock before entering the native menu loop.
fn value_menu(
    owner: HWND,
    anchor: HWND,
    values: &[u64],
    unit: &str,
    current: u64,
) -> io::Result<Option<u64>> {
    unsafe {
        let mut area = std::mem::zeroed();
        if GetWindowRect(anchor, &mut area) == 0 {
            return Err(io::Error::last_os_error());
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return Err(io::Error::last_os_error());
        }
        for (index, &value) in values.iter().enumerate() {
            let flags = MF_STRING
                | if value == current {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            if AppendMenuW(
                menu,
                flags,
                index + 1,
                wide(&if unit == "schedule" {
                    cleanup::PERIODS[index].into()
                } else {
                    format!("{value}{unit}")
                })
                .as_ptr(),
            ) == 0
            {
                let error = io::Error::last_os_error();
                DestroyMenu(menu);
                return Err(error);
            }
        }
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_NONOTIFY,
            area.right,
            area.bottom,
            0,
            owner,
            null(),
        );
        DestroyMenu(menu);
        Ok(values.get((selected as usize).wrapping_sub(1)).copied())
    }
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static CLICK: Cell<Option<Button>> = const { Cell::new(None) };
    static RESIZE: Cell<bool> = const { Cell::new(false) };
    /// Index of the hovered button in BUTTONS.
    static HOVER: Cell<Option<usize>> = const { Cell::new(None) };
    /// Original procedure for subclassed buttons.
    static BUTTON_PROC: Cell<isize> = const { Cell::new(0) };
}

/// Build a native icon with per-pixel alpha.
pub unsafe fn make_hicon(size: u32, badge: appicon::Badge) -> HICON {
    let rgba = appicon::render(size, badge);
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = size as i32;
    info.bmiHeader.biHeight = -(size as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut core::ffi::c_void = null_mut();
    let color = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if color.is_null() || bits.is_null() {
        return null_mut();
    }
    let dst = std::slice::from_raw_parts_mut(bits as *mut u8, rgba.len());
    for (d, s) in dst.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
    }
    let mask = CreateBitmap(size as i32, size as i32, 1, 1, null());
    let icon_info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: color,
    };
    let icon = CreateIconIndirect(&icon_info);
    DeleteObject(color);
    DeleteObject(mask);
    icon
}

unsafe fn style_window(hwnd: HWND) {
    // Match the title bar to the sidebar where Windows supports it.
    let dark: i32 = 1;
    DwmSetWindowAttribute(hwnd, 20, (&dark as *const i32).cast(), 4);
    let caption: u32 = view::SIDEBAR_BG;
    DwmSetWindowAttribute(hwnd, 35, (&caption as *const u32).cast(), 4);
    let big = make_hicon(
        GetSystemMetrics(SM_CXICON).max(32) as u32,
        appicon::Badge::None,
    );
    let small = make_hicon(
        GetSystemMetrics(SM_CXSMICON).max(16) as u32,
        appicon::Badge::None,
    );
    if !big.is_null() {
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
    }
    if !small.is_null() {
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
    }
}

unsafe extern "system" fn button_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let index = (GetDlgCtrlID(hwnd) as usize).wrapping_sub(1);
    match message {
        WM_MOUSEMOVE => {
            if HOVER.with(Cell::get) != Some(index) {
                let previous = HOVER.with(|h| h.replace(Some(index)));
                if let Some(prev) = previous {
                    let parent = GetParent(hwnd);
                    let other = GetDlgItem(parent, prev as i32 + 1);
                    if !other.is_null() {
                        motion::hover(other, prev, false);
                    }
                }
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut track);
                motion::hover(hwnd, index, true);
            }
        }
        WM_MOUSELEAVE_MSG => {
            if HOVER.with(Cell::get) == Some(index) {
                HOVER.with(|h| h.set(None));
                motion::hover(hwnd, index, false);
            }
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            return 1;
        }
        WM_ERASEBKGND => return 1,
        _ => {}
    }
    let original = BUTTON_PROC.with(Cell::get);
    let original: WNDPROC = std::mem::transmute(original);
    CallWindowProcW(original, hwnd, message, wparam, lparam)
}

enum Job {
    Notice(String),
    Scanned(Preview),
    Canceled,
    Removed(Outcome),
    Report(std::path::PathBuf),
    Saved(std::path::PathBuf),
    Specs(Vec<specs::Spec>),
    Incidents(Vec<IncidentSummary>),
}

pub struct Dashboard {
    hwnd: HWND,
    buttons: [HWND; BUTTONS.len()],
    job: Option<Receiver<Result<Job, String>>>,
    preview: Option<Preview>,
    auto_remove_after_scan: bool,
    next_check: Instant,
    first_check: bool,
    refresh_incidents: bool,
    autostart_checked: Instant,
}

pub fn enable_dpi() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

pub fn show_existing() -> bool {
    let class = wide(CLASS);
    for _ in 0..15 {
        let hwnd = unsafe { FindWindowW(class.as_ptr(), null()) };
        if !hwnd.is_null() {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
                AllowSetForegroundWindow(pid);
                return PostMessageW(hwnd, SHOW_PANEL, 0, 0) != 0;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

impl Dashboard {
    pub fn new() -> io::Result<Self> {
        let class = wide(CLASS);
        gfx::startup();
        unsafe {
            let instance = GetModuleHandleW(null());
            let window_class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            if RegisterClassW(&window_class) == 0 {
                return Err(io::Error::last_os_error());
            }
            let dpi = GetDpiForSystem();
            let mut rect = view::rect(
                0,
                0,
                view::px(START_WIDTH, dpi),
                view::px(START_HEIGHT, dpi),
            );
            AdjustWindowRectExForDpi(&mut rect, WINDOW_STYLE, 0, 0, dpi);
            // Keep the entire client visible on smaller displays and above the taskbar.
            let mut work = view::rect(
                0,
                0,
                GetSystemMetrics(SM_CXSCREEN),
                GetSystemMetrics(SM_CYSCREEN),
            );
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
            let width = (rect.right - rect.left).min(work.right - work.left);
            let height = (rect.bottom - rect.top).min(work.bottom - work.top);
            let hwnd = CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class.as_ptr(),
                wide("PC Protector").as_ptr(),
                WINDOW_STYLE,
                work.left + (work.right - work.left - width) / 2,
                work.top + (work.bottom - work.top - height) / 2,
                width,
                height,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut panel = Self {
                hwnd,
                buttons: [null_mut(); BUTTONS.len()],
                job: None,
                preview: None,
                auto_remove_after_scan: false,
                next_check: Instant::now(),
                first_check: true,
                refresh_incidents: false,
                autostart_checked: Instant::now() - Duration::from_secs(60),
            };
            style_window(hwnd);
            let mut initial = View::new(GetDpiForWindow(hwnd));
            initial.hunter_recommended = !Seen::load().records.is_empty();
            VIEW.with(|view| view.replace(Some(initial)));
            let button_class = wide("BUTTON");
            for (index, button) in BUTTONS.iter().enumerate() {
                panel.buttons[index] = CreateWindowExW(
                    0,
                    button_class.as_ptr(),
                    wide(button.label()).as_ptr(),
                    WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                    0,
                    0,
                    0,
                    0,
                    hwnd,
                    (index + 1) as HMENU,
                    instance,
                    null(),
                );
                if panel.buttons[index].is_null() {
                    return Err(io::Error::last_os_error());
                }
                let previous = SetWindowLongPtrW(
                    panel.buttons[index],
                    GWLP_WNDPROC,
                    button_proc as *const () as isize,
                );
                if BUTTON_PROC.with(Cell::get) == 0 {
                    BUTTON_PROC.with(|p| p.set(previous));
                }
            }
            panel.render();
            Ok(panel)
        }
    }

    pub fn show(&self) {
        show(self.hwnd);
    }

    pub fn show_incident(&mut self, incident: IncidentSummary) {
        let in_window = incident.when.with_timezone(&chrono::Local).date_naive()
            >= chrono::Local::now().date_naive() - chrono::Duration::days(29);
        edit_view(|view| {
            view.set_incidents(vec![incident]);
            view.navigate(Page::Incidents)
        });
        self.refresh_incidents = in_window;
        self.show();
    }

    pub fn open_history(&mut self) {
        edit_view(|view| view.navigate(Page::Incidents));
        self.refresh_incidents = true;
        self.show();
    }

    /// Show feedback in the dashboard footer.
    pub fn notify(&self, text: &str) {
        let text = text.to_string();
        edit_view(|view| {
            view.notice = text;
            view.error = false;
        });
    }

    pub fn dialog_message(&self, message: &MSG) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 && IsDialogMessageW(self.hwnd, message) != 0 }
    }

    pub fn poll_interval_ms(&self) -> u32 {
        if self.job.is_none()
            && unsafe { IsWindowVisible(self.hwnd) == 0 || IsIconic(self.hwnd) != 0 }
        {
            1000
        } else {
            250
        }
    }

    pub fn poll(
        &mut self,
        hb: &Mutex<Heartbeat>,
        cfg: &Mutex<Config>,
        crash: &AtomicBool,
        autostart_enabled: &AtomicBool,
    ) {
        if let Some(action) = CLICK.with(Cell::take) {
            self.action(action, hb, cfg, autostart_enabled);
        }
        if let Some(job) = &self.job {
            let result = match job.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err("The operation could not finish.".into()))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.job = None;
                let mut remove = false;
                let (notice, error) = match result {
                    Ok(Job::Notice(notice)) => (notice, false),
                    Ok(Job::Scanned(preview)) => {
                        let canceled = edit_view(
                            |v| matches!(&v.scan,ScanState::Running(p) if p.cancel.load(Ordering::Relaxed)),
                        );
                        if canceled {
                            edit_view(|v| v.scan = ScanState::Canceled);
                            ("Scan canceled. No files removed.".into(), false)
                        } else {
                            let summary = preview.summary;
                            let label = if summary.limited {
                                "Batch limit reached. Scan again after cleanup."
                            } else if summary.skipped > 0 {
                                "Some locations were unreadable. Review the partial results."
                            } else if preview.count() == 0 {
                                "No matching files."
                            } else {
                                "Scan complete. Review the results in Cleanup."
                            };
                            remove = summary.can_auto_remove(self.auto_remove_after_scan);
                            edit_view(|v| v.scan = ScanState::Done(summary, chrono::Local::now()));
                            self.preview = (preview.count() > 0).then_some(preview);
                            (label.to_owned(), false)
                        }
                    }
                    Ok(Job::Canceled) => {
                        edit_view(|v| v.scan = ScanState::Canceled);
                        ("Scan canceled. No files removed.".into(), false)
                    }
                    Ok(Job::Removed(outcome)) => {
                        let text = format!(
                            "Removed {} files ({}) · skipped {}.",
                            outcome.removed,
                            cleanup::size(outcome.bytes),
                            outcome.skipped
                        );
                        edit_view(|v| v.scan = ScanState::Removed(outcome));
                        (text, false)
                    }
                    Ok(Job::Report(path)) => {
                        open_path(&path);
                        ("Report opened in your browser.".into(), false)
                    }
                    Ok(Job::Saved(path)) => {
                        let filename = path.file_name().unwrap_or_default().to_string_lossy();
                        (format!("Saved {filename} in the reports folder."), false)
                    }
                    Ok(Job::Specs(specs)) => {
                        edit_view(|view| view.specs = Some(specs));
                        (String::new(), false)
                    }
                    Ok(Job::Incidents(incidents)) => {
                        edit_view(|v| v.set_incidents(incidents));
                        crash.store(false, Ordering::Relaxed);
                        (String::new(), false)
                    }
                    Err(error) => (error, true),
                };
                edit_view(|view| {
                    view.set_busy(false);
                    view.notice = notice;
                    view.error = error;
                    if error && matches!(view.scan, ScanState::Running(_) | ScanState::Removing) {
                        view.scan = ScanState::Failed;
                    }
                });
                self.auto_remove_after_scan = false;
                if remove {
                    self.remove_preview(true);
                }
            }
        }
        if self.job.is_none() {
            if std::mem::take(&mut self.refresh_incidents) {
                self.start("Reading the Windows event log…", || {
                    startup::incident_history().map(Job::Incidents)
                });
            } else if VIEW.with(|view| {
                let view = view.borrow();
                let view = view.as_ref().unwrap();
                view.page == Page::Specs && view.specs.is_none()
            }) {
                self.start("Reading system information…", || {
                    Ok(Job::Specs(specs::collect()))
                });
            }
        }
        self.scheduled_scan(cfg);
        let visible = unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 };
        // Refresh periodically to pick up changes made in Task Manager.
        let autostart_status = if self.autostart_checked.elapsed() >= Duration::from_secs(2) {
            self.autostart_checked = Instant::now();
            let status = autostart::status();
            autostart_enabled.store(status == autostart::Status::On, Ordering::Relaxed);
            Some(status)
        } else {
            None
        };
        let (layout, repaint, targets) = VIEW.with(|view| {
            let mut view = view.borrow_mut();
            let view = view.as_mut().unwrap();
            let hb = hb.lock().unwrap();
            let cfg = cfg.lock().unwrap();
            let crash = crash.load(Ordering::Relaxed);
            let sample = hb.last();
            let updated = sample.map(|sample| sample.t);
            let preset = presets::current(&cfg);
            let status = autostart_status.unwrap_or(view.autostart);
            let fresh = visible && view.sample_time != updated;
            let gpu = fresh && view.gpu_chart_available();
            let layout = view.crash != crash
                || view.autostart != status
                || view.config != *cfg
                || view.preset != preset;
            if fresh {
                view.set_metrics(&hb);
            }
            view.crash = crash;
            view.autostart = status;
            if view.config != *cfg {
                let update_motion = view.config.animations != cfg.animations;
                view.config.clone_from(&cfg);
                if update_motion {
                    view.refresh_motion_preference();
                }
            }
            view.preset = preset;
            let redraw_progress = visible
                && view.page == Page::Cleanup
                && view.scan.running()
                && !view.motion_allowed();
            (
                layout || (fresh && gpu != view.gpu_chart_available()),
                fresh || redraw_progress,
                if fresh {
                    view.frame_targets()
                } else {
                    (false, 0)
                },
            )
        });
        if RESIZE.with(Cell::take) || (visible && layout) {
            self.render();
        } else if repaint {
            // New readings change the canvas, not the native button geometry.
            unsafe {
                InvalidateRect(self.hwnd, null(), 0);
                if targets != (false, 0) {
                    motion::schedule(self.hwnd, targets);
                }
            }
        }
    }

    fn begin_scan(&mut self, options: cleanup::Options, scheduled: bool) {
        if self.job.is_some() || options.count() == 0 {
            return;
        }
        self.preview = None;
        self.auto_remove_after_scan = scheduled && options.auto_remove;
        let progress = std::sync::Arc::new(cleanup::Progress::default());
        let shared = progress.clone();
        edit_view(|v| v.scan = ScanState::Running(shared));
        self.start(
            if scheduled {
                "Running scheduled scan…"
            } else {
                "Scanning selected locations…"
            },
            move || match cleanup::scan(options, &progress) {
                Ok(result) => Ok(Job::Scanned(result)),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(Job::Canceled),
                Err(e) => Err(e.to_string()),
            },
        );
    }

    fn remove_preview(&mut self, automatic: bool) {
        if self.job.is_some() {
            return;
        }
        let Some(preview) = self.preview.take() else {
            return;
        };
        if !automatic {
            let question=format!("Permanently delete {} files ({}) from the selected locations?\n\nFiles that have changed or are in use will be skipped. This cannot be undone.",preview.count(),cleanup::size(preview.summary.total()));
            if !self.confirm(&question) {
                self.preview = Some(preview);
                return;
            }
        }
        edit_view(|v| v.scan = ScanState::Removing);
        self.start("Removing reviewed files…", move || {
            Ok(Job::Removed(preview.remove()))
        });
    }

    fn confirm(&self, question: &str) -> bool {
        unsafe {
            MessageBoxW(
                self.hwnd,
                wide(question).as_ptr(),
                wide("PC Protector · Cleanup").as_ptr(),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
            ) == IDYES
        }
    }

    fn scheduled_scan(&mut self, cfg: &Mutex<Config>) {
        if self.job.is_some() || self.next_check > Instant::now() {
            return;
        }
        self.next_check = Instant::now() + Duration::from_secs(30);
        let launch = std::mem::take(&mut self.first_check);
        let mut c = cfg.lock().unwrap();
        let now = chrono::Utc::now().timestamp();
        if !c.cleanup.due(now, launch) {
            return;
        }
        // Claim the period before dispatch. A disk error must not trigger repeated scans.
        if let Err(e) = c.update(false, |draft| draft.cleanup.last_scheduled = now) {
            edit_view(|v| v.set_notice(Err(e), ""));
            return;
        }
        let options = c.cleanup;
        drop(c);
        self.begin_scan(options, true);
    }

    fn cleanup_action(&mut self, b: Button, cfg: &Mutex<Config>) {
        use Button::*;
        if b == StartScan {
            if self.job.is_some() {
                edit_view(|v| {
                    if let ScanState::Running(progress) = &v.scan {
                        progress.cancel.store(true, Ordering::Relaxed);
                    }
                });
            } else {
                let options = cfg.lock().unwrap().cleanup;
                self.begin_scan(options, false);
            }
            return;
        }
        if self.job.is_some() {
            return;
        }
        if b == RemoveScan {
            self.remove_preview(false);
            return;
        }
        let before = cfg.lock().unwrap().cleanup;
        let mut options = before;
        let reset = if let Some(source) = view::LOCATIONS.iter().position(|key| *key == b) {
            options.selected[source] = !options.selected[source];
            true
        } else if matches!(b, FileAge | ScanSchedule) {
            let index = BUTTONS.iter().position(|key| *key == b).unwrap();
            let (values, unit, old) = if b == FileAge {
                (&cleanup::DAYS, " days", before.days)
            } else {
                (&[0, 1, 2, 3], "schedule", before.schedule as u64)
            };
            let value = match value_menu(self.hwnd, self.buttons[index], values, unit, old) {
                Ok(Some(n)) if n != old => n,
                Err(e) => {
                    edit_view(|v| v.set_notice(Err(e), ""));
                    return;
                }
                _ => return,
            };
            if b == FileAge {
                options.days = value;
            } else {
                options.schedule = value as usize;
                options.last_scheduled = chrono::Utc::now().timestamp();
            }
            b == FileAge
        } else if b == AutoRemove {
            if options.schedule == 0 || options.count() == 0 {
                return;
            }
            if !before.auto_remove {
                let names = cleanup::SOURCES
                    .iter()
                    .zip(options.selected)
                    .filter_map(|(&name, selected)| selected.then_some(name))
                    .collect::<Vec<_>>()
                    .join(", ");
                if !self.confirm(&format!("Enable permanent removal after scheduled scans?\n\nSchedule · {}\nLocations · {names}\nFiles older than {} days\n\nScheduled scans will delete matching files without another prompt. Manual scans still require review.",cleanup::PERIODS[options.schedule],options.days)){return;}
            }
            options.auto_remove = !before.auto_remove;
            false
        } else {
            return;
        };
        if b != AutoRemove {
            options.auto_remove = false;
        }
        if options.count() == 0 {
            options.schedule = 0;
        }
        let result = cfg.lock().unwrap().update(false, |c| c.cleanup = options);
        if reset && result.is_ok() {
            self.preview = None;
        }
        edit_view(|v| {
            if result.is_ok() {
                if reset {
                    v.scan = ScanState::Ready;
                }
                v.switch_changed(b);
            }
            v.set_notice(
                result,
                if before.auto_remove && !options.auto_remove {
                    "Automatic removal is off. Review the new settings before enabling it again."
                } else {
                    "Cleanup preferences saved."
                },
            );
        });
    }

    fn action(
        &mut self,
        button: Button,
        hb: &Mutex<Heartbeat>,
        cfg: &Mutex<Config>,
        autostart_enabled: &AtomicBool,
    ) {
        match button {
            Button::CpuLine
            | Button::RamLine
            | Button::GpuLine
            | Button::Minute
            | Button::FiveMinutes
            | Button::AllTime => {
                edit_view(|v| v.chart_action(button));
                return;
            }
            Button::TopCpu | Button::TopRam => {
                edit_view(|v| v.rank(button));
                return;
            }
            Button::Repository => {
                open_path(std::path::Path::new(env!("CARGO_PKG_REPOSITORY")));
                return;
            }
            Button::Notices => {
                let path = crate::state::data_dir().join("LICENSES.txt");
                match std::fs::write(&path, include_str!("../LICENSES.txt")) {
                    Ok(()) => open_path(&path),
                    Err(e) => edit_view(|v| v.set_notice(Err(e), "")),
                }
                return;
            }
            Button::CustomProfile => {
                let mut c = cfg.lock().unwrap();
                if presets::current(&c).is_some() && c.custom.is_some() {
                    let result = c.update(false, Config::restore_custom);
                    edit_view(|v| {
                        v.set_notice(
                            result,
                            "Custom settings restored. The Windows power plan is unchanged.",
                        )
                    });
                } else {
                    edit_view(|v| {
                        v.navigate(Page::Settings);
                        v.select_settings(Button::MonitorTab);
                    });
                }
                return;
            }
            Button::ProfileLink => {
                edit_view(|v| v.navigate(Page::Presets));
                return;
            }
            Button::HealthLink => {
                edit_view(|v| v.navigate(Page::Diagnostics));
                return;
            }
            _ => {}
        }
        if let Some(page) = button.page() {
            edit_view(|view| view.navigate(page));
            return;
        }
        if let Some(preset) = button.preset() {
            let result = presets::apply(preset, cfg);
            edit_view(|view| {
                view.error = result.is_err();
                view.notice = result.unwrap_or_else(|e| e);
                if !view.error {
                    view.preset = Some(preset);
                }
            });
            return;
        }
        if view::LOCATIONS.contains(&button)
            || matches!(
                button,
                Button::FileAge
                    | Button::AutoRemove
                    | Button::StartScan
                    | Button::RemoveScan
                    | Button::ScanSchedule
            )
        {
            self.cleanup_action(button, cfg);
            return;
        }
        match button {
            Button::Optimize | Button::CleanRam | Button::FullRam => {
                let mode = match button {
                    Button::Optimize => ram::Mode::Optimize,
                    Button::CleanRam => ram::Mode::Clean,
                    _ => ram::Mode::Full,
                };
                if mode == ram::Mode::Full && !ram::is_admin() {
                    let started = run_elevated("--deep-clean");
                    edit_view(|view| {
                        view.notice = if started {
                            "Deep clean started."
                        } else {
                            "Deep clean canceled."
                        }
                        .into();
                        view.error = false;
                    });
                } else {
                    self.start("Processing memory…", move || {
                        ram::clean(mode, None)
                            .map(|result| Job::Notice(result.summary()))
                            .map_err(|e| e.to_string())
                    });
                }
            }
            Button::Autostart => {
                let before = autostart::status();
                let enabled = before != autostart::Status::On;
                let result = autostart::set(enabled);
                let after = autostart::status();
                autostart_enabled.store(after == autostart::Status::On, Ordering::Relaxed);
                self.autostart_checked = Instant::now();
                let success = match (before, enabled) {
                    (autostart::Status::Off, true) => "PC Protector will start when you sign in.",
                    (_, true) => "Startup repaired and enabled.",
                    _ => "Startup disabled.",
                };
                edit_view(|view| {
                    if result.is_ok() {
                        view.switch_changed(button);
                    }
                    view.autostart = after;
                    view.set_notice(result, success)
                });
            }
            Button::GeneralTab | Button::MonitorTab | Button::AlertsTab => {
                edit_view(|view| view.select_settings(button));
            }
            Button::AutoRam | Button::OpenCrash | Button::Animations => {
                let result =
                    cfg.lock()
                        .unwrap()
                        .update(button == Button::AutoRam, |c| match button {
                            Button::AutoRam => c.auto_clean_ram = !c.auto_clean_ram,
                            Button::OpenCrash => c.open_crash_details = !c.open_crash_details,
                            _ => c.animations = !c.animations,
                        });
                edit_view(|view| {
                    if result.is_ok() {
                        view.switch_changed(button);
                    }
                    view.set_notice(result, "Preference saved.")
                });
            }
            Button::Interval
            | Button::Retention
            | Button::EventCheck
            | Button::Threshold
            | Button::RamAlert
            | Button::GpuAlert
            | Button::CpuAlert
            | Button::BatteryAlert => {
                let Some(index) = BUTTONS.iter().position(|&b| b == button) else {
                    return;
                };
                let (options, unit, current) = {
                    let c = cfg.lock().unwrap();
                    setting_choices(button, &c)
                };
                match value_menu(self.hwnd, self.buttons[index], options, unit, current) {
                    Ok(Some(value)) if value != current => {
                        let result =
                            cfg.lock()
                                .unwrap()
                                .update(button != Button::BatteryAlert, |c| match button {
                                    Button::Interval => c.interval_secs = value,
                                    Button::Retention => c.history_minutes = value as u32,
                                    Button::EventCheck => c.hw_check_secs = value,
                                    Button::Threshold => c.auto_clean_threshold = value as f32,
                                    Button::RamAlert => c.ram_warn = value as f32,
                                    Button::GpuAlert => c.gpu_temp_warn = value as f32,
                                    Button::CpuAlert => c.cpu_temp_warn = value as f32,
                                    Button::BatteryAlert => c.battery_warn = value as u8,
                                    _ => unreachable!(),
                                });
                        edit_view(|view| view.set_notice(result, "Preference saved."));
                    }
                    Err(e) => edit_view(|view| view.set_notice(Err(e), "")),
                    _ => {}
                }
            }
            Button::StatusReport => {
                let snapshot = hb.lock().unwrap().clone();
                self.start("Preparing report…", move || {
                    report::status_report(&snapshot)
                        .map(Job::Report)
                        .map_err(|e| e.to_string())
                });
            }
            Button::History => self.open_history(),
            Button::LastReport => match Seen::load().last_incident {
                Some(incident) => self.show_incident(incident),
                None => self.open_history(),
            },
            Button::Older | Button::Newer | Button::NextCause => {
                edit_view(|v| v.change_incident(button))
            }
            Button::IncidentReport => {
                if let Some(item) = VIEW.with(|v| v.borrow().as_ref()?.selected_incident().cloned())
                {
                    self.start("Preparing incident report…", move || {
                        report::incident_report(&item)
                            .map(Job::Report)
                            .map_err(|e| e.to_string())
                    });
                }
            }
            Button::RefreshHistory => self.refresh_incidents = true,
            Button::ExportHistory => self.start("Saving HTML report…", || {
                startup::history().map(|(path, _)| Job::Saved(path))
            }),
            Button::Back => edit_view(|view| view.navigate(Page::Diagnostics)),
            Button::Reports => open_path(&reports_dir()),
            Button::Quit => unsafe { PostQuitMessage(0) },
            _ => {}
        }
    }

    fn start(&mut self, notice: &str, task: impl FnOnce() -> Result<Job, String> + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.job = Some(receiver);
        edit_view(|view| {
            view.set_busy(true);
            view.error = false;
            view.notice = notice.into();
        });
        thread::spawn(move || {
            let _ = sender.send(task());
        });
    }

    fn render(&mut self) {
        unsafe {
            if IsWindowVisible(self.hwnd) == 0 || IsIconic(self.hwnd) != 0 {
                return;
            }
            let mut client = view::rect(0, 0, 0, 0);
            GetClientRect(self.hwnd, &mut client);
            let scale = layout_dpi(GetDpiForWindow(self.hwnd), client);
            VIEW.with(|current| {
                if let Some(view) = current.borrow_mut().as_mut() {
                    if view.dpi != scale {
                        view::release_fonts();
                        view.dpi = scale;
                    }
                }
            });
            let (buttons, motion) = VIEW.with(|view| {
                let view = view.borrow();
                let view = view.as_ref().unwrap();
                (view.buttons(client), view.frame_targets())
            });
            for (hwnd, placement) in self.buttons.iter().zip(buttons) {
                if let Some((rect, label, enabled)) = placement {
                    MoveWindow(
                        *hwnd,
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        0,
                    );
                    let mut current = [0u16; 96];
                    let length = GetWindowTextW(*hwnd, current.as_mut_ptr(), current.len() as i32);
                    let label = wide(label);
                    if current[..length as usize] != label[..label.len() - 1] {
                        SetWindowTextW(*hwnd, label.as_ptr());
                    }
                    if (IsWindowEnabled(*hwnd) != 0) != enabled {
                        EnableWindow(*hwnd, enabled as i32);
                    }
                    if GetWindowLongPtrW(*hwnd, GWL_STYLE) as u32 & WS_VISIBLE == 0 {
                        ShowWindow(*hwnd, SW_SHOWNA);
                    }
                    InvalidateRect(*hwnd, null(), 0);
                } else if GetWindowLongPtrW(*hwnd, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
                    ShowWindow(*hwnd, SW_HIDE);
                }
            }
            InvalidateRect(self.hwnd, null(), 0);
            motion::schedule(self.hwnd, motion);
        }
    }
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        unsafe {
            motion::pause(self.hwnd);
            DestroyWindow(self.hwnd);
        }
        VIEW.with(|view| view.replace(None));
    }
}

fn edit_view<T>(edit: impl FnOnce(&mut View) -> T) -> T {
    RESIZE.with(|flag| flag.set(true));
    VIEW.with(|view| edit(view.borrow_mut().as_mut().unwrap()))
}

fn show(hwnd: HWND) {
    unsafe {
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
}

fn layout_dpi(dpi: u32, client: RECT) -> u32 {
    let fit = (client.right * 96 / MIN_WIDTH).min(client.bottom * 96 / MIN_HEIGHT);
    dpi.max(96).min(fit.max(72) as u32)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        SHOW_PANEL => show(hwnd),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_MOUSELEAVE_MSG => {
            let mut client = view::rect(0, 0, 0, 0);
            GetClientRect(hwnd, &mut client);
            let position = if message == WM_MOUSELEAVE_MSG {
                None
            } else {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut track);
                Some((lparam as i16 as i32, (lparam >> 16) as i16 as i32))
            };
            let changed = VIEW.with(|v| {
                v.borrow_mut().as_mut().is_some_and(|v| {
                    if v.page == Page::Incidents {
                        let clicked = message == WM_LBUTTONDOWN;
                        let changed = v.incident_pointer(client, position, clicked);
                        if changed && clicked {
                            RESIZE.with(|flag| flag.set(true));
                        }
                        changed
                    } else {
                        v.chart_pointer(client, position, message == WM_LBUTTONDOWN)
                    }
                })
            });
            if changed {
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_CLOSE => {
            KillTimer(hwnd, MOTION_TIMER);
            ShowWindow(hwnd, SW_HIDE);
        }
        WM_SIZE => {
            if wparam == SIZE_MINIMIZED as usize {
                motion::pause(hwnd);
            }
            RESIZE.with(|flag| flag.set(true));
        }
        WM_SHOWWINDOW => {
            if wparam == 0 {
                motion::pause(hwnd);
            }
            RESIZE.with(|flag| flag.set(true));
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_SETTINGCHANGE => {
            VIEW.with(|view| {
                if let Some(view) = view.borrow_mut().as_mut() {
                    view.refresh_motion_preference();
                }
            });
            RESIZE.with(|flag| flag.set(true));
        }
        WM_DPICHANGED => {
            view::release_fonts();
            let dpi = wparam as u16 as u32;
            VIEW.with(|view| {
                if let Some(view) = view.borrow_mut().as_mut() {
                    view.dpi = dpi;
                }
            });
            let suggested = &*(lparam as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lparam as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let mut size = view::rect(0, 0, view::px(MIN_WIDTH, dpi), view::px(MIN_HEIGHT, dpi));
            AdjustWindowRectExForDpi(&mut size, WINDOW_STYLE, 0, 0, dpi);
            info.ptMinTrackSize.x = size.right - size.left;
            info.ptMinTrackSize.y = size.bottom - size.top;
            let mut monitor: MONITORINFO = std::mem::zeroed();
            monitor.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            ) != 0
            {
                let work = monitor.rcWork;
                info.ptMinTrackSize.x = info.ptMinTrackSize.x.min(work.right - work.left);
                info.ptMinTrackSize.y = info.ptMinTrackSize.y.min(work.bottom - work.top);
            }
        }
        WM_COMMAND if wparam >> 16 == BN_CLICKED as usize && lparam != 0 => {
            if let Some(button) = BUTTONS.get((wparam as u16 as usize).wrapping_sub(1)) {
                CLICK.with(|last| last.set(Some(*button)));
            }
        }
        WM_TIMER if wparam == MOTION_TIMER => motion::tick(hwnd),
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let mut paint: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut paint);
            let mut client = view::rect(0, 0, 0, 0);
            GetClientRect(hwnd, &mut client);
            VIEW.with(|view| {
                if let Some(view) = view.borrow().as_ref() {
                    motion::paint_window(view, hdc, client);
                }
            });
            EndPaint(hwnd, &paint);
        }
        WM_DRAWITEM => {
            let item = &*(lparam as *const DRAWITEMSTRUCT);
            let index = (item.CtlID as usize).wrapping_sub(1);
            if let Some(button) = BUTTONS.get(index) {
                VIEW.with(|view| {
                    if let Some(view) = view.borrow().as_ref() {
                        motion::paint_button(view, item, *button, index);
                    }
                });
                return 1;
            }
        }
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    0
}
