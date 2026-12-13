//! Manage process working sets in the current Windows session.

use crate::winutil::{foreground_pid, wide};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::thread;
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LUID,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, TokenElevation,
    LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetShellWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};

const MIB: u64 = 1_048_576;
const MIN_WORKING_SET: u64 = 128 * MIB;
const MAX_BACKGROUND_CPU: f32 = 1.0; // Percentage of one logical CPU.
const MAX_OPTIMIZED_PROCESSES: u32 = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Optimize,
    Clean,
    Full,
}

pub struct CleanResult {
    mode: Mode,
    before_avail_mb: Option<u64>,
    after_avail_mb: Option<u64>,
    trimmed: u32,
    standby_purged: bool,
    notes: Vec<String>,
}

impl CleanResult {
    pub fn summary(&self) -> String {
        let memory = match (self.before_avail_mb, self.after_avail_mb) {
            (Some(before), Some(after)) => {
                let change = after as i64 - before as i64;
                format!("Available RAM changed from {before} to {after} MB ({change:+} MB).")
            }
            _ => "Available RAM could not be measured.".into(),
        };
        format!("Processes trimmed · {}. {memory}", self.trimmed)
    }

    pub fn message(&self) -> String {
        let title = match self.mode {
            Mode::Optimize => "Memory optimization complete.",
            Mode::Clean | Mode::Full => "Memory cleanup complete.",
        };
        let mut m = format!("{title}\n\n{}", self.summary());
        if self.standby_purged {
            m.push_str("\nThe standby cache was cleared.");
        }
        for n in &self.notes {
            m.push('\n');
            m.push_str(n);
        }
        m
    }
}

fn available_mb() -> Option<u64> {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut m) != 0).then_some(m.ullAvailPhys / MIB)
    }
}

pub fn is_admin() -> bool {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev: TOKEN_ELEVATION = zeroed();
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elev as *mut _ as *mut c_void,
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

fn enable_privilege(name: &str) -> bool {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        ) == 0
        {
            return false;
        }
        let mut luid: LUID = zeroed();
        let n = wide(name);
        if LookupPrivilegeValueW(null(), n.as_ptr(), &mut luid) == 0 {
            CloseHandle(token);
            return false;
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let ok = AdjustTokenPrivileges(token, 0, &tp, 0, null_mut(), null_mut()) != 0
            && GetLastError() == 0;
        CloseHandle(token);
        ok
    }
}

struct CleanupLock(HANDLE);

impl Drop for CleanupLock {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

impl CleanupLock {
    fn acquire() -> io::Result<Self> {
        let name = wide(r"Local\StraznikPC_CzyszczenieRAM");
        unsafe {
            let handle = CreateMutexW(null(), 0, name.as_ptr());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let busy = GetLastError() == ERROR_ALREADY_EXISTS;
            let lock = Self(handle);
            if busy {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "A memory cleanup is already in progress.",
                ));
            }
            Ok(lock)
        }
    }
}

fn protected_processes(sys: &System, own_pid: Pid) -> io::Result<HashSet<Pid>> {
    unsafe extern "system" fn collect_window(window: HWND, data: LPARAM) -> i32 {
        let pids = unsafe { &mut *(data as *mut HashSet<Pid>) };
        unsafe {
            if IsWindowVisible(window) != 0 && IsIconic(window) == 0 {
                let mut pid = 0;
                GetWindowThreadProcessId(window, &mut pid);
                if pid != 0 {
                    pids.insert(Pid::from_u32(pid));
                }
            }
        }
        1
    }

    let mut pids = HashSet::new();
    let mut shell = 0;
    unsafe {
        if EnumWindows(
            Some(collect_window),
            (&mut pids as *mut HashSet<Pid>) as LPARAM,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let window = GetShellWindow();
        if !window.is_null() {
            GetWindowThreadProcessId(window, &mut shell);
        }
    }
    let shell = Pid::from_u32(shell);
    pids.extend([shell, own_pid, Pid::from_u32(foreground_pid())]);

    // Protect helper processes of visible applications, except
    // for applications launched by the Windows shell.
    let mut children = HashMap::<Pid, Vec<Pid>>::new();
    for process in sys.processes().values() {
        if let Some(parent) = process.parent().and_then(|pid| sys.process(pid)) {
            if parent.start_time() <= process.start_time() {
                children
                    .entry(parent.pid())
                    .or_default()
                    .push(process.pid());
            }
        }
    }
    let mut pending: Vec<_> = pids.iter().copied().filter(|&pid| pid != shell).collect();
    while let Some(pid) = pending.pop() {
        if let Some(children) = children.get(&pid) {
            for &child in children {
                if pids.insert(child) {
                    pending.push(child);
                }
            }
        }
    }
    Ok(pids)
}

fn trim_working_set(pid: u32) -> bool {
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
            0,
            pid,
        );
        if handle.is_null() {
            return false;
        }
        let trimmed = pid != foreground_pid() && K32EmptyWorkingSet(handle) != 0;
        CloseHandle(handle);
        trimmed
    }
}

/// SystemMemoryListInformation is an undocumented Windows interface.
fn memory_list_command(cmd: i32) -> Result<(), i32> {
    type NtSetSystemInformationFn = unsafe extern "system" fn(i32, *mut c_void, u32) -> i32;
    const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
    unsafe {
        let ntdll = wide("ntdll.dll");
        let module = GetModuleHandleW(ntdll.as_ptr());
        if module.is_null() {
            return Err(-1);
        }
        let Some(proc_addr) = GetProcAddress(module, b"NtSetSystemInformation\0".as_ptr()) else {
            return Err(-1);
        };
        let f: NtSetSystemInformationFn = std::mem::transmute(proc_addr);
        let mut c = cmd;
        let status = f(
            SYSTEM_MEMORY_LIST_INFORMATION,
            &mut c as *mut i32 as *mut c_void,
            size_of::<i32>() as u32,
        );
        if status >= 0 {
            Ok(())
        } else {
            Err(status)
        }
    }
}

pub fn clean(mode: Mode, monitored: Option<&System>) -> io::Result<CleanResult> {
    let _lock = CleanupLock::acquire()?;
    let mut snapshot;
    let sys = if let Some(sys) = monitored {
        sys
    } else {
        snapshot = System::new();
        let refresh = ProcessRefreshKind::nothing().with_memory();
        if mode == Mode::Optimize {
            snapshot.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh.with_cpu());
            thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
            snapshot.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh.with_cpu());
        } else {
            snapshot.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
        }
        &snapshot
    };

    let own_pid = Pid::from_u32(unsafe { GetCurrentProcessId() });
    let session = sys
        .process(own_pid)
        .and_then(|process| process.session_id())
        .ok_or_else(|| io::Error::other("Could not identify your Windows session."))?;
    let protected = protected_processes(sys, own_pid)?;
    let mut candidates: Vec<_> = sys
        .processes()
        .values()
        .filter(|process| {
            process.pid().as_u32() > 4
                && !protected.contains(&process.pid())
                && (mode != Mode::Optimize
                    || (process.memory() >= MIN_WORKING_SET
                        && process.cpu_usage() <= MAX_BACKGROUND_CPU))
                && process.session_id() == Some(session)
        })
        .collect();
    if mode == Mode::Optimize {
        candidates.sort_unstable_by_key(|process| std::cmp::Reverse(process.memory()));
    }

    let before_avail_mb = available_mb();
    let mut trimmed = 0;
    for process in candidates {
        if trim_working_set(process.pid().as_u32()) {
            trimmed += 1;
            if mode == Mode::Optimize && trimmed == MAX_OPTIMIZED_PROCESSES {
                break;
            }
        }
    }

    let mut notes = Vec::new();
    let mut standby_purged = false;
    if mode == Mode::Full && !is_admin() {
        notes.push("Clearing the standby cache requires administrator access.".into());
    } else if mode == Mode::Full {
        enable_privilege("SeProfileSingleProcessPrivilege");
        // 3 = MemoryFlushModifiedList, 4 = MemoryPurgeStandbyList
        if let Err(s) = memory_list_command(3) {
            notes.push(format!(
                "Could not flush modified pages (0x{:08X}).",
                s as u32
            ));
        }
        match memory_list_command(4) {
            Ok(()) => standby_purged = true,
            Err(s) => notes.push(format!(
                "Could not clear the standby cache (0x{:08X}).",
                s as u32
            )),
        }
    }

    if trimmed > 0 || mode == Mode::Full {
        thread::sleep(Duration::from_millis(700));
    }
    Ok(CleanResult {
        mode,
        before_avail_mb,
        after_avail_mb: available_mb(),
        trimmed,
        standby_purged,
        notes,
    })
}
