//! Combine Windows event records and recent readings into a timeline,
//! possible causes and practical troubleshooting steps.

use crate::events::SysEvent;
use crate::state::{Heartbeat, Sample};
use chrono::{DateTime, Duration, TimeZone, Utc};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Sev {
    Info,
    Warn,
    Crit,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum CrashKind {
    /// Kernel-Power 41 with no stop code or recorded button press.
    PowerLoss,
    /// Long power button press, often following a freeze.
    PowerButton,
    /// Blue screen with a stop code.
    Bsod(u32),
}

#[derive(Clone, Debug)]
pub struct Incident {
    /// Restart time from Kernel-Power 41.
    pub boot_time: DateTime<Utc>,
    /// Estimated shutdown time from EventLog 6008, when available.
    pub crash_time: Option<DateTime<Utc>>,
    pub record_id: u64,
    pub kind: CrashKind,
    pub sleep_in_progress: bool,
    pub bugcheck_text: Option<String>,
    pub dump_file: Option<String>,
    /// Hardware warnings preceding the incident.
    pub related: Vec<SysEvent>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Cause {
    #[serde(skip)]
    pub key: &'static str,
    pub title: String,
    pub why: String,
    pub score: i32,
    pub fixes: Vec<String>,
}

impl Cause {
    pub fn likelihood(&self) -> &'static str {
        if self.score >= 60 {
            "high"
        } else if self.score >= 35 {
            "medium"
        } else {
            "low"
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Analysis {
    pub headline: String,
    pub explanation: String,
    pub facts: Vec<String>,
    pub causes: Vec<Cause>,
}

// Shared troubleshooting suggestions

pub const F_TEMPS: &str = "Check CPU, GPU and hotspot temperatures under load with HWiNFO. Check fans and remove dust from filters.";
pub const F_PASTE: &str = "Check cooler mounting and thermal paste on older computers.";
pub const F_PSU: &str =
    "Check the power supply rating, age and PCIe cabling against GPU requirements.";
pub const F_POWERLIMIT: &str = "Temporarily lower the GPU power limit to 75–80% in MSI Afterburner and check if shutdowns recur.";
pub const F_OCCT: &str = "Monitor temperatures during a short OCCT Power test. Stop if readings exceed component limits.";
pub const F_CABLES: &str = "With power disconnected, check motherboard, CPU and GPU power connectors for looseness or damage.";
pub const F_WALL: &str =
    "Check the power cord, wall outlet and power strip. Consider a UPS for frequent outages.";
pub const F_XMP: &str =
    "Temporarily restore stock clock speeds and voltages, including XMP, EXPO and PBO.";
pub const F_BIOS: &str = "Check the motherboard manufacturer’s site for BIOS and chipset updates.";
pub const F_DDU: &str = "Reinstall the graphics driver from the GPU manufacturer.";
pub const F_MEMTEST: &str =
    "Test memory with Windows Memory Diagnostic (mdsched.exe) or two full MemTest86 passes.";
pub const F_SFC: &str = "Run DISM /Online /Cleanup-Image /RestoreHealth and sfc /scannow from an administrator terminal.";
pub const F_UPDATES: &str = "Install Windows, chipset, graphics and network driver updates.";
pub const F_DISK: &str =
    "Check drive health and firmware, then run chkdsk C: /scan as administrator.";
pub const F_MINIDUMP: &str =
    "Inspect memory dumps under C:\\Windows\\Minidump with a dump analyzer for implicated drivers.";
pub const F_SOFTWARE: &str = "Review recently installed software with its own drivers, including antivirus, anti-cheat, RGB, VPN and tuning tools.";
pub const F_FASTSTART: &str = "Turn off Fast Startup in Power Options in Control Panel.";

fn cause(key: &'static str, title: &str, why: &str, score: i32, fixes: &[&str]) -> Cause {
    Cause {
        key,
        title: title.to_string(),
        why: why.to_string(),
        score,
        fixes: fixes.iter().map(|s| s.to_string()).collect(),
    }
}

// Stop codes

pub fn bugcheck_name(code: u32) -> &'static str {
    match code {
        0x0A => "IRQL_NOT_LESS_OR_EQUAL",
        0x19 => "BAD_POOL_HEADER",
        0x1A => "MEMORY_MANAGEMENT",
        0x1E => "KMODE_EXCEPTION_NOT_HANDLED",
        0x24 => "NTFS_FILE_SYSTEM",
        0x3B => "SYSTEM_SERVICE_EXCEPTION",
        0x50 => "PAGE_FAULT_IN_NONPAGED_AREA",
        0x7A => "KERNEL_DATA_INPAGE_ERROR",
        0x7E => "SYSTEM_THREAD_EXCEPTION_NOT_HANDLED",
        0x7F => "UNEXPECTED_KERNEL_MODE_TRAP",
        0x9F => "DRIVER_POWER_STATE_FAILURE",
        0xA0 => "INTERNAL_POWER_ERROR",
        0xC2 => "BAD_POOL_CALLER",
        0xD1 => "DRIVER_IRQL_NOT_LESS_OR_EQUAL",
        0xEF => "CRITICAL_PROCESS_DIED",
        0xF4 => "CRITICAL_OBJECT_TERMINATION",
        0x101 => "CLOCK_WATCHDOG_TIMEOUT",
        0x10E => "VIDEO_MEMORY_MANAGEMENT_INTERNAL",
        0x113 => "VIDEO_DXGKRNL_FATAL_ERROR",
        0x116 => "VIDEO_TDR_FAILURE",
        0x117 => "VIDEO_TDR_TIMEOUT_DETECTED",
        0x119 => "VIDEO_SCHEDULER_INTERNAL_ERROR",
        0x124 => "WHEA_UNCORRECTABLE_ERROR",
        0x133 => "DPC_WATCHDOG_VIOLATION",
        0x139 => "KERNEL_SECURITY_CHECK_FAILURE",
        0x13A => "KERNEL_MODE_HEAP_CORRUPTION",
        0x154 => "UNEXPECTED_STORE_EXCEPTION",
        0x1E0 | 0x1A0 => "TTM / power management",
        _ => "Unknown stop code",
    }
}

fn bugcheck_analysis(code: u32) -> (String, Vec<Cause>) {
    match code {
        0x124 | 0x101 | 0x7F => (
            "The processor reported a hardware fault or stopped responding. Check hardware stability and firmware settings.".into(),
            vec![
                cause("oc", "Unstable overclock, XMP or undervolt", "CPU and RAM voltage or clock settings may be unstable.", 60, &[F_XMP, F_BIOS]),
                cause("heat", "CPU overheating", "Excessive temperatures can trigger calculation errors.", 40, &[F_TEMPS, F_PASTE]),
                cause("psu", "Power supply or voltage instability", "Voltage can drop under load.", 35, &[F_PSU, F_OCCT]),
                cause("ram", "Faulty memory or processor", "A physical component fault is also possible.", 30, &[F_MEMTEST]),
            ],
        ),
        0x116 | 0x117 | 0x119 | 0x10E | 0x113 => (
            "Windows could not recover the graphics adapter or its driver after a timeout.".into(),
            vec![
                cause("gpu_driver", "Graphics driver", "The driver installation may be damaged or conflicting.", 60, &[F_DDU]),
                cause("oc", "Unstable GPU clocks", "Factory or manual overclocks can fail in specific games.", 40, &["Restore default GPU settings in MSI Afterburner.", F_XMP]),
                cause("heat", "GPU overheating", "High memory or hotspot temperatures can cause hangs.", 30, &[F_TEMPS]),
                cause("psu", "GPU power delivery", "Check PSU capacity and PCIe cables.", 30, &[F_PSU, F_CABLES]),
            ],
        ),
        0x1A | 0x50 => (
            "Windows found corrupted data in memory.".into(),
            vec![
                cause("ram", "Unstable or faulty RAM", "Check memory and XMP or EXPO profiles.", 55, &[F_MEMTEST, F_XMP]),
                cause("driver", "Faulty driver", "A driver may have written to the wrong address.", 40, &[F_MINIDUMP, F_UPDATES, F_SOFTWARE]),
                cause("sysfiles", "Damaged system files", "Windows files may be damaged.", 20, &[F_SFC]),
            ],
        ),
        0x0A | 0xD1 | 0x1E | 0x7E | 0x3B | 0x139 | 0x13A | 0xC2 | 0x19 => (
            "A kernel driver performed an invalid operation.".into(),
            vec![
                cause("driver", "Faulty or outdated driver", "Check network, graphics, audio and anti-cheat drivers.", 60, &[F_MINIDUMP, F_UPDATES, F_DDU]),
                cause("software", "Software with kernel drivers", "Antivirus, anti-cheat, RGB and VPN software may install kernel drivers.", 35, &[F_SOFTWARE]),
                cause("ram", "Unstable RAM", "A memory fault can cause similar symptoms.", 30, &[F_MEMTEST, F_XMP]),
                cause("sysfiles", "Damaged system files", "", 20, &[F_SFC]),
            ],
        ),
        0x7A | 0x24 | 0x154 | 0xF4 | 0xEF => (
            "Windows could not read critical disk data or a required process stopped.".into(),
            vec![
                cause("disk", "Drive or connection issue", "Check bad sectors, SSD firmware and SATA connections.", 55, &[F_DISK, "For SATA drives, try a different cable and port."]),
                cause("sysfiles", "Damaged system files", "", 40, &[F_SFC]),
                cause("ram", "Memory", "", 20, &[F_MEMTEST]),
            ],
        ),
        0x133 | 0x9F | 0xA0 => (
            "A driver blocked the system or failed during a power transition.".into(),
            vec![
                cause("driver", "Storage driver or SSD firmware", "DPC_WATCHDOG_VIOLATION can point to storage drivers or SSD firmware.", 55, &[F_DISK, F_BIOS, F_MINIDUMP]),
                cause("sleep", "Sleep or wake driver issue", "", 35, &[F_FASTSTART, F_UPDATES]),
                cause("software", "Software with kernel drivers", "", 25, &[F_SOFTWARE]),
            ],
        ),
        _ => (
            "Windows stopped after a critical error.".into(),
            vec![
                cause("driver", "Driver", "A driver could have triggered the stop error.", 45, &[F_MINIDUMP, F_UPDATES, F_DDU]),
                cause("ram", "Memory or overclock", "", 30, &[F_MEMTEST, F_XMP]),
                cause("sysfiles", "System files", "", 25, &[F_SFC]),
            ],
        ),
    }
}

// Hardware events

pub struct HwInfo {
    pub category: &'static str,
    pub sev: Sev,
    pub text: &'static str,
}

pub fn hw_event_info(ev: &SysEvent) -> Option<HwInfo> {
    let p = ev.provider.to_ascii_lowercase();
    let (category, sev, text) = if p.contains("whea-logger") {
        match ev.id {
            18 | 20 => (
                "sprzet",
                Sev::Crit,
                "Critical hardware error (CPU, memory or bus)",
            ),
            17 | 19 => ("sprzet", Sev::Warn, "Corrected CPU or PCIe error"),
            47 => ("sprzet", Sev::Warn, "Corrected memory error"),
            46 => ("sprzet", Sev::Warn, "Windows reported a hardware error"),
            _ => return None,
        }
    } else if p == "display" && ev.id == 4101 {
        (
            "gpu",
            Sev::Warn,
            "Display driver stopped responding and recovered",
        )
    } else if p == "nvlddmkm" && matches!(ev.id, 13 | 14 | 153) {
        ("gpu", Sev::Warn, "NVIDIA driver error")
    } else if p == "disk" && matches!(ev.id, 7 | 11 | 51 | 153) {
        (
            "dysk",
            if ev.id == 7 { Sev::Crit } else { Sev::Warn },
            match ev.id {
                7 => "Bad block detected",
                11 => "Storage controller error",
                51 => "Paging file write failed",
                _ => "Disk operation retried",
            },
        )
    } else if matches!(
        p.as_str(),
        "stornvme" | "storahci" | "iastora" | "iastorac" | "iastorv"
    ) && ev.id == 129
    {
        ("dysk", Sev::Warn, "Drive stopped responding and was reset")
    } else if p.contains("ntfs") && ev.id == 55 {
        ("dysk", Sev::Warn, "File system corruption")
    } else if p.contains("kernel-processor-power") && ev.id == 37 {
        (
            "temperatura",
            Sev::Warn,
            "Firmware throttled the CPU, possibly due to temperature or power limits",
        )
    } else if p.contains("resource-exhaustion-detector") && ev.id == 2004 {
        ("ram", Sev::Warn, "Low virtual memory (RAM and paging file)")
    } else if p == "volmgr" && matches!(ev.id, 161 | 162) {
        ("zrzut", Sev::Info, "Failed to write the crash dump")
    } else {
        return None;
    };
    Some(HwInfo {
        category,
        sev,
        text,
    })
}

pub fn category_label(c: &str) -> &'static str {
    match c {
        "sprzet" => "Hardware errors (WHEA)",
        "gpu" => "GPU or driver",
        "dysk" => "Storage",
        "temperatura" => "CPU throttling",
        "ram" => "Low memory",
        "zrzut" => "Memory dump",
        _ => "Other",
    }
}

// Incident detection

/// The binary field of EventLog 6008 contains two SYSTEMTIME structures,
/// one local and one UTC, representing the last known running time.
fn parse_6008_crash_time(ev: &SysEvent) -> Option<DateTime<Utc>> {
    let hex = ev.binary.as_deref()?;
    let b: Vec<u8> = (0..hex.len() / 2)
        .filter_map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok())
        .collect();
    if b.len() < 32 {
        return None;
    }
    let w = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]) as u32;
    let (y, mo, d, h, mi, s) = (w(16), w(18), w(22), w(24), w(26), w(28));
    if !(2000..2200).contains(&y) {
        return None;
    }
    Utc.with_ymd_and_hms(y as i32, mo, d, h, mi, s).single()
}

pub fn find_incidents(events: &[SysEvent]) -> Vec<Incident> {
    let mut out = Vec::new();
    for ev in events.iter().filter(|e| e.is("kernel-power", 41)) {
        let t = ev.time;
        let mut code: u32 = ev
            .get("BugcheckCode")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0) as u32;

        // BugCheck 1001 after restart can identify a memory dump.
        let bc = events.iter().find(|e| {
            e.id == 1001
                && (e.provider.contains("WER-SystemErrorReporting") || e.provider == "BugCheck")
                && e.time >= t - Duration::minutes(5)
                && e.time <= t + Duration::minutes(30)
        });
        let mut bugcheck_text = None;
        let mut dump_file = None;
        if let Some(bc) = bc {
            if let Some(p1) = bc
                .get("param1")
                .or_else(|| bc.data.first().map(|(_, v)| v.as_str()))
            {
                bugcheck_text = Some(p1.to_string());
                if code == 0 {
                    let h = p1.trim().trim_start_matches("0x");
                    let h: String = h.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
                    code = u32::from_str_radix(&h, 16).unwrap_or(0);
                }
            }
            dump_file = bc.get("param2").map(String::from).filter(|s| !s.is_empty());
        }

        let power_button = ev.get("PowerButtonTimestamp").map_or(false, |v| v != "0")
            || ev.get("LongPowerButtonPressDetected") == Some("true");
        let sleep = ev
            .get("SleepInProgress")
            .map_or(false, |v| v != "0" && v != "false");

        let kind = if code != 0 {
            CrashKind::Bsod(code)
        } else if power_button {
            CrashKind::PowerButton
        } else {
            CrashKind::PowerLoss
        };

        let crash_time = events
            .iter()
            .filter(|e| e.id == 6008 && e.provider == "EventLog")
            .filter(|e| (e.time - t).num_minutes().abs() <= 10)
            .find_map(parse_6008_crash_time)
            .filter(|ct| *ct <= t);

        let from = crash_time.unwrap_or(t) - Duration::hours(2);
        let related: Vec<SysEvent> = events
            .iter()
            .filter(|e| e.time >= from && e.time <= t + Duration::minutes(5))
            .filter(|e| hw_event_info(e).is_some())
            .cloned()
            .collect();

        out.push(Incident {
            boot_time: t,
            crash_time,
            record_id: ev.record_id,
            kind,
            sleep_in_progress: sleep,
            bugcheck_text,
            dump_file,
            related,
        });
    }
    out
}

/// Match the monitor session to a particular incident.
pub fn heartbeat_matches(hb: &Heartbeat, inc: &Incident, events: &[SysEvent]) -> bool {
    if hb.clean_exit || hb.last_update > inc.boot_time {
        return false;
    }
    // A previous session can be days old if the monitor was disabled. Never
    // attribute its readings to a later crash just because it was not closed cleanly.
    if let Some(time) = inc.crash_time {
        if hb.last_update > time + Duration::seconds(10)
            || time - hb.last_update > Duration::minutes(2)
        {
            return false;
        }
    } else if inc.boot_time - hb.last_update > Duration::minutes(15) {
        return false;
    }
    // An intervening startup event (6005) rules out a match.
    let other_boot = events.iter().any(|e| {
        e.id == 6005
            && e.provider == "EventLog"
            && e.time > hb.last_update
            && e.time < inc.boot_time - Duration::minutes(3)
    });
    !other_boot
}

// Analysis

struct Ctx {
    last: Sample,
    max_gpu_temp: Option<f32>,
    max_gpu_ratio: Option<f32>,
    max_gpu_power: Option<f32>,
    max_gpu_util: Option<f32>,
    max_cpu: f32,
    max_ram: f32,
    max_cpu_temp: Option<f32>,
    on_battery: bool,
    gpu_name: Option<String>,
}

fn omax(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

fn ctx(hb: &Heartbeat) -> Option<Ctx> {
    let last = hb.last()?.clone();
    let from = last.t - Duration::seconds(90);
    let mut c = Ctx {
        last: last.clone(),
        max_gpu_temp: None,
        max_gpu_ratio: None,
        max_gpu_power: None,
        max_gpu_util: None,
        max_cpu: 0.0,
        max_ram: 0.0,
        max_cpu_temp: None,
        on_battery: false,
        gpu_name: None,
    };
    for s in hb.samples.iter().filter(|s| s.t >= from) {
        c.max_cpu = c.max_cpu.max(s.cpu_pct);
        c.max_ram = c.max_ram.max(s.ram_pct());
        c.max_cpu_temp = omax(c.max_cpu_temp, s.cpu_temp_c);
        if s.on_battery == Some(true) {
            c.on_battery = true;
        }
        if let Some(g) = &s.gpu {
            c.max_gpu_temp = omax(c.max_gpu_temp, g.temp_c);
            c.max_gpu_ratio = omax(c.max_gpu_ratio, g.power_ratio());
            c.max_gpu_power = omax(c.max_gpu_power, g.power_w);
            c.max_gpu_util = omax(c.max_gpu_util, g.util_pct);
            c.gpu_name = Some(g.name.clone());
        }
    }
    Some(c)
}

pub fn describe_sample(s: &Sample) -> String {
    let mut parts = vec![
        format!("CPU {:.0}%", s.cpu_pct),
        format!(
            "RAM {:.0}% ({:.1} of {:.1} GB)",
            s.ram_pct(),
            s.ram_used_mb as f64 / 1024.0,
            s.ram_total_mb as f64 / 1024.0
        ),
    ];
    if let Some(t) = s.cpu_temp_c {
        parts.push(format!("ACPI sensor {t:.0} °C"));
    }
    if let Some(g) = &s.gpu {
        let mut gp = Vec::new();
        if let Some(t) = g.temp_c {
            gp.push(format!("{t:.0} °C"));
        }
        if let (Some(p), Some(l)) = (g.power_w, g.power_limit_w) {
            gp.push(format!("{p:.0} W of {l:.0} W"));
        }
        if let Some(u) = g.util_pct {
            gp.push(format!("{u:.0}% load"));
        }
        parts.push(format!("GPU {}", gp.join(", ")));
    }
    if s.on_battery == Some(true) {
        parts.push(format!("battery {}%", s.battery_pct.unwrap_or(0)));
    }
    parts.join(" · ")
}

fn boost(causes: &mut Vec<Cause>, key: &str, by: i32, why: &str) -> bool {
    if let Some(c) = causes.iter_mut().find(|c| c.key == key) {
        c.score += by;
        if !why.is_empty() {
            if !c.why.is_empty() {
                c.why.push(' ');
            }
            c.why.push_str(why);
        }
        true
    } else {
        false
    }
}

pub fn analyze(inc: &Incident, hb: Option<&Heartbeat>) -> Analysis {
    let c = hb.and_then(ctx);
    let fmt = crate::report::fmt_time;
    let mut facts = Vec::new();

    facts.push(format!(
        "Windows restarted at {} and logged Kernel-Power 41 after an unclean shutdown.",
        fmt(inc.boot_time)
    ));
    if let Some(ct) = inc.crash_time {
        facts.push(format!("Estimated crash time from Windows · {}.", fmt(ct)));
    }
    if let (Some(hb), Some(c)) = (hb, &c) {
        facts.push(format!(
            "PC Protector logged the final reading at {}. Monitoring began at {}.",
            fmt(c.last.t),
            fmt(hb.session_start)
        ));
        facts.push(format!("Last reading · {}.", describe_sample(&c.last)));
        if let Some(p) = c.last.top_cpu.first() {
            facts.push(format!(
                "Highest CPU usage · {} ({:.0}% CPU, {} MB RAM).",
                p.name, p.cpu_pct, p.ram_mb
            ));
        }
        let recent: Vec<String> = hb
            .warnings
            .iter()
            .filter(|w| w.t >= c.last.t - Duration::minutes(30))
            .map(|w| format!("{} – {}", fmt(w.t), w.text))
            .collect();
        if !recent.is_empty() {
            facts.push(format!(
                "Warnings in the previous 30 minutes · {}.",
                recent.join("; ")
            ));
        }
    } else {
        facts.push("Only Windows events are available for this incident.".into());
    }

    let (headline, explanation, mut causes) = match &inc.kind {
        CrashKind::PowerLoss => {
            let mut v = vec![
                cause("psu", "PSU shutdown under load", "A power spike can trigger PSU protection and cut power before Windows records a stop code.", 45, &[F_PSU, F_POWERLIMIT, F_OCCT, F_CABLES]),
                cause("heat", "Thermal shutdown", "Critical temperatures can trigger CPU, GPU or motherboard protection.", 25, &[F_TEMPS, F_PASTE]),
                cause("oc", "Unstable overclock, XMP or undervolt", "Unstable settings can reset the computer without warning.", 20, &[F_XMP, F_BIOS]),
                cause("wall", "Outlet, power strip or cable", "Check for an outage, worn strip or loose connection.", 20, &[F_WALL]),
                cause("board", "Motherboard or power button", "A faulty board or stuck button can interrupt power.", 10, &[F_CABLES, "Check whether the power button sticks or a loose screw touches the motherboard."]),
            ];
            if let Some(c) = &c {
                let util = c.max_gpu_util.unwrap_or(0.0);
                let ratio = c.max_gpu_ratio.unwrap_or(0.0);
                let high = util >= 80.0 || ratio >= 0.8 || c.max_cpu >= 70.0;
                let low = util < 30.0 && c.max_cpu < 30.0;
                if high {
                    let mut w = format!(
                        "Heavy load in the last minute · CPU up to {:.0}%",
                        c.max_cpu
                    );
                    if let Some(u) = c.max_gpu_util {
                        w.push_str(&format!(", GPU up to {u:.0}%"));
                    }
                    if let (Some(p), Some(r)) = (c.max_gpu_power, c.max_gpu_ratio) {
                        w.push_str(&format!(
                            ", GPU power up to {p:.0} W ({:.0}% of limit)",
                            r * 100.0
                        ));
                    }
                    w.push_str(". A shutdown under load can point to power delivery.");
                    boost(&mut v, "psu", 30, &w);
                } else if low {
                    boost(&mut v, "psu", -20, &format!("Load was low (CPU {:.0}%, GPU {util:.0}%), making an overload less likely.", c.max_cpu));
                    boost(
                        &mut v,
                        "wall",
                        25,
                        "Check the outlet, power strip and cable.",
                    );
                }
                match c.max_gpu_temp {
                    Some(t) if t >= 88.0 => {
                        boost(
                            &mut v,
                            "heat",
                            50,
                            &format!("GPU temperature reached {t:.0} °C just before shutdown."),
                        );
                    }
                    Some(t) if t >= 82.0 => {
                        boost(&mut v, "heat", 20, &format!("GPU temperature reached {t:.0} °C. Check CPU temperatures as well."));
                    }
                    Some(t) => {
                        boost(
                            &mut v,
                            "heat",
                            -5,
                            &format!(
                                "GPU temperature was {t:.0} °C. Check CPU temperature in HWiNFO."
                            ),
                        );
                    }
                    None => {}
                }
                if let Some(t) = c.max_cpu_temp {
                    if t >= 95.0 {
                        boost(
                            &mut v,
                            "heat",
                            40,
                            &format!("The ACPI sensor reported {t:.0} °C."),
                        );
                    }
                }
                if c.on_battery {
                    v.push(cause("battery", "Low or worn battery", "The laptop was on battery at shutdown.", 70, &["Run powercfg /batteryreport and compare full charge capacity to design capacity.", "Check the power adapter and charging port."]));
                }
                if let Some(name) = &c.gpu_name {
                    if let Some(cs) = v.iter_mut().find(|c| c.key == "psu") {
                        cs.fixes.insert(0, format!("Check the recommended power supply rating for {name} against your PSU label."));
                    }
                }
            }
            (
                "Unexpected shutdown without a stop code".to_string(),
                "Windows did not record a stop code or a long power button press. Possible causes include a power interruption, overheating, a system hang or unstable hardware settings.".to_string(),
                v,
            )
        }
        CrashKind::PowerButton => {
            let mut v = vec![
                cause(
                    "gpu_driver",
                    "Graphics driver hang",
                    "A stalled graphics driver can freeze the display during a game.",
                    40,
                    &[F_DDU, "Reset GPU tuning to defaults."],
                ),
                cause(
                    "ram",
                    "Unstable memory or XMP",
                    "Memory errors can cause freezes without a stop code.",
                    30,
                    &[F_MEMTEST, F_XMP],
                ),
                cause("heat", "Overheating", "", 20, &[F_TEMPS]),
                cause("disk", "Drive stopped responding", "", 15, &[F_DISK]),
                cause("sysfiles", "Damaged system files", "", 15, &[F_SFC]),
            ];
            if let Some(c) = &c {
                if c.max_ram >= 95.0 {
                    v.push(cause(
                        "ramfull",
                        "High RAM usage",
                        &format!("RAM usage reached {:.0}% before the freeze.", c.max_ram),
                        55,
                        &[
                            "Close unused tabs, launchers and recording apps.",
                            "Let Windows manage the paging file.",
                            "Consider adding memory.",
                        ],
                    ));
                }
                if let Some(t) = c.max_gpu_temp {
                    if t >= 85.0 {
                        boost(
                            &mut v,
                            "heat",
                            40,
                            &format!("GPU temperature reached {t:.0} °C."),
                        );
                    }
                }
            }
            (
                "Forced shutdown with the power button".to_string(),
                "Windows recorded a long power button press without a normal shutdown. The computer may have stopped responding.".to_string(),
                v,
            )
        }
        CrashKind::Bsod(code) => {
            let (desc, mut v) = bugcheck_analysis(*code);
            if let Some(c) = &c {
                if c.max_gpu_temp.unwrap_or(0.0) >= 85.0
                    && !boost(
                        &mut v,
                        "heat",
                        30,
                        "The monitor recorded high GPU temperatures.",
                    )
                {
                    v.push(cause(
                        "heat",
                        "Overheating",
                        &format!(
                            "GPU temperature reached {:.0} °C.",
                            c.max_gpu_temp.unwrap_or(0.0)
                        ),
                        45,
                        &[F_TEMPS],
                    ));
                }
                if c.max_ram >= 95.0 {
                    boost(
                        &mut v,
                        "ram",
                        10,
                        &format!("RAM usage reached {:.0}%.", c.max_ram),
                    );
                }
            }
            if let Some(t) = &inc.bugcheck_text {
                facts.push(format!("Stop code from Windows · {t}"));
            }
            if let Some(d) = &inc.dump_file {
                facts.push(format!("Windows saved a memory dump at {d}"));
            }
            (
                format!(
                    "Blue screen (BSOD) · {} (0x{:X})",
                    bugcheck_name(*code),
                    code
                ),
                format!("{desc} Windows stopped to protect your data."),
                v,
            )
        }
    };

    if inc.sleep_in_progress {
        causes.push(cause(
            "sleep",
            "Sleep or wake issue",
            "The crash happened while entering or leaving sleep.",
            60,
            &[F_FASTSTART, F_UPDATES, F_DDU],
        ));
        facts.push("The crash happened while entering or leaving sleep.".into());
    }

    // Hardware events leading up to the crash.
    let mut cats: Vec<(&'static str, usize)> = Vec::new();
    for e in &inc.related {
        if let Some(i) = hw_event_info(e) {
            match cats.iter_mut().find(|(c, _)| *c == i.category) {
                Some(x) => x.1 += 1,
                None => cats.push((i.category, 1)),
            }
        }
    }
    for (cat, n) in &cats {
        let note = format!(
            "Windows logged {} × “{}” before the crash.",
            n,
            category_label(cat)
        );
        match *cat {
            "sprzet" => {
                if !boost(&mut causes, "oc", 25, &note) {
                    causes.push(cause(
                        "oc",
                        "Hardware or overclock instability",
                        &note,
                        50,
                        &[F_XMP, F_MEMTEST, F_BIOS],
                    ));
                }
            }
            "gpu" => {
                if !boost(&mut causes, "gpu_driver", 30, &note) {
                    causes.push(cause(
                        "gpu_driver",
                        "Graphics adapter or driver",
                        &note,
                        45,
                        &[F_DDU, F_TEMPS],
                    ));
                }
            }
            "dysk" => {
                if !boost(&mut causes, "disk", 40, &note) {
                    causes.push(cause("disk", "Drive issue", &note, 45, &[F_DISK]));
                }
            }
            "temperatura" => {
                boost(&mut causes, "heat", 25, &note);
            }
            "ram" => {
                if !boost(&mut causes, "ramfull", 20, &note) {
                    causes.push(cause(
                        "ramfull",
                        "Low memory",
                        &note,
                        40,
                        &["Close unused background apps and let Windows manage the paging file."],
                    ));
                }
            }
            _ => {}
        }
    }

    for c in causes.iter_mut() {
        c.score = c.score.clamp(5, 95);
    }
    causes.sort_by(|a, b| b.score.cmp(&a.score));

    Analysis {
        headline,
        explanation,
        facts,
        causes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::parse;

    #[test]
    fn connects_kernel_power_with_the_nearby_stop_code_and_hardware_event() {
        let log = parse(
            r#"
        <Event><System><Provider Name="Microsoft-Windows-WHEA-Logger"/><EventID>18</EventID>
        <TimeCreated SystemTime="2026-03-16T13:29:55Z"/><EventRecordID>38</EventRecordID></System></Event>
        <Event><System><Provider Name="Microsoft-Windows-Kernel-Power"/><EventID>41</EventID>
        <TimeCreated SystemTime="2026-03-16T13:30:10Z"/><EventRecordID>39</EventRecordID></System>
        <EventData><Data Name="BugcheckCode">0</Data></EventData></Event>
        <Event><System><Provider Name="Microsoft-Windows-WER-SystemErrorReporting"/><EventID>1001</EventID>
        <TimeCreated SystemTime="2026-03-16T13:30:17Z"/><EventRecordID>40</EventRecordID></System>
        <EventData><Data Name="param1">0x00000124 (0,0,0,0)</Data></EventData></Event>"#,
        );
        let incidents = find_incidents(&log);
        assert_eq!(incidents.len(), 1);
        let inc = &incidents[0];
        assert_eq!(inc.kind, CrashKind::Bsod(0x124));
        assert_eq!(inc.related.len(), 1);
        assert_eq!(inc.related[0].id, 18);
        let analysis = analyze(inc, None);
        assert!(analysis.causes.iter().any(|cause| !cause.fixes.is_empty()));
        assert_eq!(find_incidents(&log[..2])[0].kind, CrashKind::PowerLoss);
        let mut heartbeat = Heartbeat::new();
        heartbeat.last_update = inc.boot_time - Duration::seconds(15);
        assert!(heartbeat_matches(&heartbeat, inc, &log));
        let mut timed = inc.clone();
        timed.crash_time = Some(inc.boot_time - Duration::seconds(12));
        assert!(heartbeat_matches(&heartbeat, &timed, &log));
        heartbeat.last_update = inc.boot_time - Duration::hours(5);
        assert!(!heartbeat_matches(&heartbeat, &timed, &log));
        assert!(!heartbeat_matches(&heartbeat, inc, &log));
        heartbeat.last_update = inc.boot_time - Duration::seconds(15);
        heartbeat.clean_exit = true;
        assert!(!heartbeat_matches(&heartbeat, inc, &log));
    }
}
