//! Native Win32 dashboard sharing the tray monitor.

mod gfx;
mod motion;
mod specs;
mod view;

use crate::cleanup::{self, Outcome, Preview, Scope};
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
use view::{Button, Page, View, BUTTONS, MIN_HEIGHT, MIN_WIDTH, START_HEIGHT, START_WIDTH};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{SetWindowTheme, DRAWITEMSTRUCT};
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
const HISTORY_LIST: usize = 100;
const HISTORY_DETAIL: usize = 101;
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
                wide(&format!("{value}{unit}")).as_ptr(),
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
    static SELECTED: Cell<bool> = const { Cell::new(false) };
    /// Index of the hovered button in BUTTONS.
    static HOVER: Cell<Option<usize>> = const { Cell::new(None) };
    /// Original procedure for subclassed buttons.
    static BUTTON_PROC: Cell<isize> = const { Cell::new(0) };
    static CONTROL_BRUSH: Cell<HBRUSH> = const { Cell::new(null_mut()) };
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

fn control_brush() -> HBRUSH {
    CONTROL_BRUSH.with(|b| {
        if b.get().is_null() {
            b.set(unsafe { CreateSolidBrush(view::CARD) });
        }
        b.get()
    })
}

enum Job {
    Notice(String),
    Scanned(Preview),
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
    previews: [Option<Preview>; 2],
    list: HWND,
    details: HWND,
    incidents: Vec<IncidentSummary>,
    control_font: HFONT,
    font_dpi: u32,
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
                previews: [None, None],
                list: null_mut(),
                details: null_mut(),
                incidents: Vec::new(),
                control_font: null_mut(),
                font_dpi: 0,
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
            panel.list = CreateWindowExW(
                0,
                wide("LISTBOX").as_ptr(),
                null(),
                WS_CHILD
                    | WS_TABSTOP
                    | WS_VSCROLL
                    | LBS_NOTIFY as u32
                    | LBS_NOINTEGRALHEIGHT as u32,
                0,
                0,
                0,
                0,
                hwnd,
                HISTORY_LIST as HMENU,
                instance,
                null(),
            );
            panel.details = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                null(),
                WS_CHILD
                    | WS_TABSTOP
                    | WS_VSCROLL
                    | ES_MULTILINE as u32
                    | ES_READONLY as u32
                    | ES_AUTOVSCROLL as u32,
                0,
                0,
                0,
                0,
                hwnd,
                HISTORY_DETAIL as HMENU,
                instance,
                null(),
            );
            if panel.list.is_null() || panel.details.is_null() {
                return Err(io::Error::last_os_error());
            }
            // Use dark scrollbars for the history list and details.
            let dark = wide("DarkMode_Explorer");
            SetWindowTheme(panel.list, dark.as_ptr(), null());
            SetWindowTheme(panel.details, dark.as_ptr(), null());
            panel.render();
            Ok(panel)
        }
    }

    pub fn show(&self) {
        show(self.hwnd);
    }

    pub fn show_incident(&mut self, incident: IncidentSummary) {
        self.incidents.clear();
        self.populate_incidents(vec![incident]);
        edit_view(|view| view.navigate(Page::Incidents));
        self.refresh_incidents = true;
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
        if SELECTED.with(Cell::take) {
            self.select_incident();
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
                let (notice, error) = match result {
                    Ok(Job::Notice(notice)) => (notice, false),
                    Ok(Job::Scanned(preview)) => {
                        let label = if preview.count() == 0 {
                            "No files are old enough to remove.".to_owned()
                        } else {
                            format!(
                                "Ready to remove {} files · {}{}.",
                                preview.count(),
                                cleanup::size(preview.bytes),
                                if preview.limited {
                                    " · scan limit reached"
                                } else {
                                    ""
                                }
                            )
                        };
                        let index = scope_index(preview.scope);
                        self.previews[index] = Some(preview);
                        (label, false)
                    }
                    Ok(Job::Removed(outcome)) => (
                        format!(
                            "Removed {} files ({}) · skipped {}.",
                            outcome.removed,
                            cleanup::size(outcome.bytes),
                            outcome.skipped,
                        ),
                        false,
                    ),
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
                        self.populate_incidents(incidents);
                        crash.store(false, Ordering::Relaxed);
                        (String::new(), false)
                    }
                    Err(error) => (error, true),
                };
                edit_view(|view| {
                    view.set_busy(false);
                    view.notice = notice;
                    view.error = error;
                    for (label, preview) in view.previews.iter_mut().zip(&self.previews) {
                        *label = preview
                            .as_ref()
                            .map(|plan| (plan.count(), cleanup::size(plan.bytes)));
                    }
                });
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
        let changed = VIEW.with(|view| {
            let mut view = view.borrow_mut();
            let view = view.as_mut().unwrap();
            let hb = hb.lock().unwrap();
            let cfg = cfg.lock().unwrap();
            let crash = crash.load(Ordering::Relaxed);
            let sample = hb.last();
            let updated = sample.map(|sample| sample.t);
            let preset = presets::current(&cfg);
            let status = autostart_status.unwrap_or(view.autostart);
            let changed = view.sample_time != updated
                || view.crash != crash
                || view.autostart != status
                || view.config != *cfg
                || view.preset != preset;
            if view.sample_time != updated && visible {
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
            changed
        });
        if RESIZE.with(Cell::take) || (visible && changed) {
            self.render();
        }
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
        if let Some(scope) = button.scope() {
            if self.job.is_some() {
                return;
            }
            let index = scope_index(scope);
            if let Some(preview) = self.previews[index].take().filter(|plan| plan.count() > 0) {
                let prompt = format!(
                    "Permanently delete {} files totaling {}?",
                    preview.count(),
                    cleanup::size(preview.bytes)
                );
                let answer = unsafe {
                    MessageBoxW(
                        self.hwnd,
                        wide(&prompt).as_ptr(),
                        wide("PC Protector · Cleanup").as_ptr(),
                        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                    )
                };
                if answer != IDYES {
                    self.previews[index] = Some(preview);
                    return;
                }
                edit_view(|view| view.previews[index] = None);
                self.start("Deleting files…", move || {
                    Ok(Job::Removed(preview.remove()))
                });
            } else {
                self.start("Scanning files…", move || {
                    cleanup::scan(scope)
                        .map(Job::Scanned)
                        .map_err(|e| e.to_string())
                });
            }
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

    fn populate_incidents(&mut self, mut incidents: Vec<IncidentSummary>) {
        let current = unsafe { SendMessageW(self.list, LB_GETCURSEL, 0, 0) };
        let selected = self
            .incidents
            .get(current as usize)
            .map(|incident| incident.id);
        if let Some(previous) = self.incidents.get(current as usize) {
            if !incidents.iter().any(|incident| incident.id == previous.id) {
                incidents.push(previous.clone());
            }
        }
        self.incidents = incidents;
        let index = selected
            .and_then(|selected| {
                self.incidents
                    .iter()
                    .position(|incident| incident.id == selected)
            })
            .unwrap_or(0);
        unsafe {
            let visible = GetWindowLongPtrW(self.list, GWL_STYLE) as u32 & WS_VISIBLE != 0;
            if visible {
                SendMessageW(self.list, WM_SETREDRAW, 0, 0);
            }
            SendMessageW(self.list, LB_RESETCONTENT, 0, 0);
            for incident in &self.incidents {
                let row = format!("{} · {}", report::fmt_time(incident.when), incident.title);
                SendMessageW(self.list, LB_ADDSTRING, 0, wide(&row).as_ptr() as LPARAM);
            }
            SendMessageW(self.list, LB_SETCURSEL, index, 0);
            if visible {
                SendMessageW(self.list, WM_SETREDRAW, 1, 0);
            }
            InvalidateRect(self.list, null(), 1);
        }
        self.select_incident();
    }

    fn select_incident(&self) {
        let current = unsafe { SendMessageW(self.list, LB_GETCURSEL, 0, 0) };
        let detail = self.incidents.get(current as usize).map_or_else(
            || "No crashes recorded in the past 30 days.".into(),
            |incident| incident.details.replace('\n', "\r\n"),
        );
        unsafe { SetWindowTextW(self.details, wide(&detail).as_ptr()) };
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
            let (buttons, history, dpi, motion) = VIEW.with(|view| {
                let view = view.borrow();
                let view = view.as_ref().unwrap();
                (
                    view.buttons(client),
                    view.history_layout(client),
                    view.dpi,
                    view.frame_targets(),
                )
            });
            if history.is_some() && self.font_dpi != dpi {
                let font = view::font(dpi, 14, 400);
                if !font.is_null() {
                    for control in [self.list, self.details] {
                        SendMessageW(control, WM_SETFONT, font as usize, 1);
                    }
                    if !self.control_font.is_null() {
                        DeleteObject(self.control_font);
                    }
                    self.control_font = font;
                    self.font_dpi = dpi;
                }
            }
            for (index, control) in [self.list, self.details].into_iter().enumerate() {
                if let Some(areas) = history {
                    let rect = areas[index];
                    MoveWindow(
                        control,
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        1,
                    );
                    if GetWindowLongPtrW(control, GWL_STYLE) as u32 & WS_VISIBLE == 0 {
                        ShowWindow(control, SW_SHOWNA);
                    }
                } else if GetWindowLongPtrW(control, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
                    ShowWindow(control, SW_HIDE);
                }
            }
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
            if !self.control_font.is_null() {
                DeleteObject(self.control_font);
            }
        }
        VIEW.with(|view| view.replace(None));
    }
}

fn scope_index(scope: Scope) -> usize {
    match scope {
        Scope::Temp => 0,
        Scope::Browser => 1,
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
                v.borrow_mut()
                    .as_mut()
                    .is_some_and(|v| v.chart_pointer(client, position, message == WM_LBUTTONDOWN))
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
        WM_COMMAND
            if wparam as u16 as usize == HISTORY_LIST && wparam >> 16 == LBN_SELCHANGE as usize =>
        {
            SELECTED.with(|changed| changed.set(true));
        }
        WM_TIMER if wparam == MOTION_TIMER => motion::tick(hwnd),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX if matches!(GetDlgCtrlID(lparam as HWND), id if id == HISTORY_DETAIL as i32 || id == HISTORY_LIST as i32) =>
        {
            SetTextColor(wparam as HDC, view::INK);
            SetBkColor(wparam as HDC, view::CARD);
            return control_brush() as LRESULT;
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(id: u64, title: &str) -> IncidentSummary {
        IncidentSummary {
            id,
            when: chrono::Utc::now(),
            title: title.into(),
            details: format!("{title}\nEvent details."),
        }
    }

    #[test]
    fn native_history_loads_the_selected_details_and_preserves_selection_on_refresh() {
        let mut dashboard = Dashboard::new().unwrap();
        dashboard.populate_incidents(vec![summary(2, "Newer"), summary(1, "Older")]);
        unsafe { SendMessageW(dashboard.list, LB_SETCURSEL, 1, 0) };
        dashboard.select_incident();
        let details = || unsafe {
            let mut buffer = [0; 128];
            let length =
                GetWindowTextW(dashboard.details, buffer.as_mut_ptr(), buffer.len() as i32);
            String::from_utf16_lossy(&buffer[..length as usize])
        };
        assert_eq!(details(), "Older\r\nEvent details.");
        dashboard.populate_incidents(vec![summary(1, "Older"), summary(2, "Newer")]);
        assert_eq!(
            unsafe { SendMessageW(dashboard.list, LB_GETCURSEL, 0, 0) },
            0
        );
    }
}
