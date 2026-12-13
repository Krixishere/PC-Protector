//! Per-user startup through the Windows Run key.
//!
//! Enabling startup from a portable copy creates a stable executable
//! in the current user's Programs directory and registers that copy.
//! StartupApproved reflects changes made in Task Manager.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY};
use winreg::{RegKey, RegValue};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "PC Protector";
pub const ARG: &str = "--autostart";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Off,
    On,
    /// Turned off through Task Manager.
    BlockedInTaskManager,
    /// The startup command points to a missing executable.
    Broken,
}

impl Status {
    pub fn describe(self) -> &'static str {
        match self {
            Status::On => "On · starts in the tray when you sign in.",
            Status::Off => "Off · open PC Protector manually.",
            Status::BlockedInTaskManager => {
                "Disabled in Task Manager. Choose Repair startup to enable it."
            }
            Status::Broken => "The registered copy is missing. Choose Repair startup.",
        }
    }
}

pub fn install_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Programs")
        .join("PC Protector")
}

pub fn installed_exe() -> PathBuf {
    install_dir().join("PC-Protector.exe")
}

fn run_command() -> Option<String> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(NAME))
        .ok()
}

fn command_path(cmd: &str) -> PathBuf {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"') {
        PathBuf::from(rest.split('"').next().unwrap_or(rest))
    } else {
        PathBuf::from(cmd.split(" --").next().unwrap_or(cmd))
    }
}

fn blocked_in_task_manager() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(APPROVED_KEY)
        .and_then(|k| k.get_raw_value(NAME))
        .map(|v| v.bytes.first().is_some_and(|b| b & 1 == 1))
        .unwrap_or(false)
}

pub fn status() -> Status {
    let Some(cmd) = run_command() else {
        return Status::Off;
    };
    if !command_path(&cmd).exists() {
        Status::Broken
    } else if blocked_in_task_manager() {
        Status::BlockedInTaskManager
    } else {
        Status::On
    }
}

pub fn is_enabled() -> bool {
    status() == Status::On
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

/// Return the stable path, copying the executable if needed.
pub fn install_copy() -> io::Result<PathBuf> {
    let me = std::env::current_exe()?;
    let target = installed_exe();
    if same_file(&me, &target) {
        return Ok(target);
    }
    fs::create_dir_all(install_dir())?;
    let differs = match (fs::read(&me), fs::read(&target)) {
        (Ok(a), Ok(b)) => a != b,
        _ => true,
    };
    if differs {
        if let Err(e) = fs::copy(&me, &target) {
            // A running copy can be locked.
            if !target.exists() {
                return Err(e);
            }
            crate::winutil::log(&format!(
                "Failed to update the copy at {}. {e}",
                target.display()
            ));
        }
    }
    Ok(target)
}

fn approve() -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(APPROVED_KEY)?;
    key.set_raw_value(
        NAME,
        &RegValue {
            vtype: REG_BINARY,
            bytes: vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        },
    )
}

pub fn set(enabled: bool) -> io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        let exe = install_copy()?;
        let command = format!("\"{}\" {ARG}", exe.display());
        if command.encode_utf16().count() > 260 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "The path is too long for Windows startup.",
            ));
        }
        let (key, _) = hkcu.create_subkey(RUN_KEY)?;
        key.set_value(NAME, &command)?;
        approve()
    } else {
        for path in [RUN_KEY, APPROVED_KEY] {
            let result = hkcu
                .open_subkey_with_flags(path, KEY_SET_VALUE)
                .and_then(|key| key.delete_value(NAME));
            if let Err(e) = result {
                if e.kind() != io::ErrorKind::NotFound {
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}
