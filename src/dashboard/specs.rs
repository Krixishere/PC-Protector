use crate::cleanup::size;
use crate::winutil::wide;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use sysinfo::System;
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
    DISPLAY_DEVICE_MIRRORING_DRIVER,
};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

pub struct Spec {
    pub title: &'static str,
    pub value: String,
    pub detail: String,
}

pub fn collect() -> Vec<Spec> {
    let mut system = System::new();
    system.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
    system.refresh_memory();
    let cpu = system
        .cpus()
        .first()
        .map(|cpu| cpu.brand().trim())
        .filter(|name| !name.is_empty());
    let threads = system.cpus().len();
    let cpu_detail = match system.physical_core_count() {
        Some(cores) => format!("{cores} physical cores · {threads} logical processors"),
        None => format!("{threads} logical processors"),
    };

    let adapters = adapters();
    let (disk, disk_detail) = disk();
    let (board, bios) = firmware();
    vec![
        Spec {
            title: "Processor",
            value: cpu.unwrap_or("Unavailable").into(),
            detail: cpu_detail,
        },
        Spec {
            title: "Memory",
            value: size(system.total_memory()),
            detail: "Physical memory available to Windows".into(),
        },
        Spec {
            title: "Graphics",
            value: if adapters.is_empty() {
                "Unavailable".into()
            } else {
                adapters.join(" · ")
            },
            detail: "Adapters driving the current desktop".into(),
        },
        Spec {
            title: "System drive",
            value: disk,
            detail: disk_detail,
        },
        Spec {
            title: "Operating system",
            value: System::long_os_version().unwrap_or_else(|| "Windows".into()),
            detail: format!("Architecture · {}", System::cpu_arch()),
        },
        Spec {
            title: "Motherboard",
            value: board,
            detail: bios,
        },
    ]
}

fn adapters() -> Vec<String> {
    let mut names = Vec::new();
    for index in 0.. {
        let mut adapter: DISPLAY_DEVICEW = unsafe { zeroed() };
        adapter.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(null(), index, &mut adapter, 0) } == 0 {
            break;
        }
        if adapter.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0
            || adapter.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0
        {
            continue;
        }
        let end = adapter
            .DeviceString
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(adapter.DeviceString.len());
        let name = String::from_utf16_lossy(&adapter.DeviceString[..end]);
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn disk() -> (String, String) {
    let Some(drive) = std::env::var("SystemDrive").ok().filter(|s| !s.is_empty()) else {
        return ("Unavailable".into(), String::new());
    };
    let (mut free, mut total) = (0, 0);
    if unsafe {
        GetDiskFreeSpaceExW(
            wide(&format!("{drive}\\")).as_ptr(),
            &mut free,
            &mut total,
            null_mut(),
        )
    } != 0
    {
        (
            format!("{drive}  {}", size(total)),
            format!("{} available", size(free)),
        )
    } else {
        (drive, "Capacity unavailable".into())
    }
}

fn firmware() -> (String, String) {
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS")
        .ok();
    let read = |name| -> Option<String> { key.as_ref()?.get_value(name).ok() };
    let board = [read("BaseBoardManufacturer"), read("BaseBoardProduct")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    (
        if board.is_empty() {
            "Unavailable".into()
        } else {
            board
        },
        read("BIOSVersion").map_or_else(String::new, |version| format!("BIOS · {version}")),
    )
}
