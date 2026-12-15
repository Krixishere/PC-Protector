//! Win32 utilities for dialogs, shell actions, singleton instances and logging.

use std::ffi::OsStr;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, MessageBoxW, MB_SETFOREGROUND, MB_TOPMOST,
    SW_SHOWNORMAL,
};

/// Suppress console windows for background commands.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn hidden_cmd(program: &str) -> Command {
    // Launch the Windows tools from System32, including when a portable
    // executable is opened next to other downloaded files.
    let system = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    let mut path = system.join("System32").join(format!("{program}.exe"));
    if program == "nvidia-smi" && !path.is_file() {
        if let Some(root) = std::env::var_os("ProgramFiles") {
            path = std::path::PathBuf::from(root).join(r"NVIDIA Corporation\NVSMI\nvidia-smi.exe");
        }
    }
    let mut c = Command::new(path);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

pub fn message_box(text: &str, title: &str, flags: u32) -> i32 {
    let t = wide(text);
    let c = wide(title);
    unsafe {
        MessageBoxW(
            null_mut(),
            t.as_ptr(),
            c.as_ptr(),
            flags | MB_SETFOREGROUND | MB_TOPMOST,
        )
    }
}

pub fn open_path(p: &Path) {
    shell_execute("open", &p.to_string_lossy(), None);
}

/// Request elevation through the Windows UAC prompt.
pub fn run_elevated(args: &str) -> bool {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return false,
    };
    shell_execute("runas", &exe.to_string_lossy(), Some(args))
}

fn shell_execute(verb: &str, file: &str, params: Option<&str>) -> bool {
    let v = wide(verb);
    let f = wide(file);
    let p = params.map(wide);
    let r = unsafe {
        ShellExecuteW(
            null_mut(),
            v.as_ptr(),
            f.as_ptr(),
            p.as_ref().map(|x| x.as_ptr()).unwrap_or(null()),
            null(),
            SW_SHOWNORMAL,
        )
    };
    (r as isize) > 32
}

/// Return false if another instance is running.
pub fn single_instance(name: &str) -> bool {
    let n = wide(name);
    unsafe {
        let h = CreateMutexW(null(), 0, n.as_ptr());
        if h.is_null() {
            return true;
        }
        // Keep the mutex alive until process exit.
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// Exclude the foreground process from memory cleanup.
pub fn foreground_pid() -> u32 {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_null() {
            return 0;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        pid
    }
}

/// Return the power source and charge level when a battery exists.
pub fn power_status() -> (Option<bool>, Option<u8>) {
    unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut s) == 0 {
            return (None, None);
        }
        // 128 means absent, 255 means unknown.
        if s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 {
            return (None, None);
        }
        let on_batt = match s.ACLineStatus {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        };
        let pct = if s.BatteryLifePercent <= 100 {
            Some(s.BatteryLifePercent)
        } else {
            None
        };
        (on_batt, pct)
    }
}

/// Attach to the parent console for command-line operations.
pub fn attach_console() {
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

pub fn log(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(crate::state::log_path())
    {
        let _ = writeln!(
            f,
            "[{}] {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            msg
        );
    }
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        log(&format!("PANIC: {info}"));
    }));
}
