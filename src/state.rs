//! Configuration, rolling telemetry and previously reported incidents.

use chrono::{DateTime, Utc};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Default history holds ten minutes at five-second intervals.
pub const MAX_SAMPLES: usize = 120;
pub const MAX_WARNINGS: usize = 100;

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let d = base.join("PCProtector");
    let _ = fs::create_dir_all(&d);
    d
}

pub fn reports_dir() -> PathBuf {
    let d = data_dir().join("Reports");
    let _ = fs::create_dir_all(&d);
    d
}

pub fn heartbeat_path() -> PathBuf {
    data_dir().join("heartbeat.json")
}
pub fn seen_path() -> PathBuf {
    data_dir().join("incidents.json")
}
pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}
pub fn log_path() -> PathBuf {
    data_dir().join("pc-protector.log")
}

pub fn load_json<T: DeserializeOwned>(p: &Path) -> Option<T> {
    let s = fs::read_to_string(p).ok()?;
    serde_json::from_str(&s).ok()
}

/// Write a temporary file before replacing the destination.
/// Durable writes flush pending data to disk to help preserve
/// the final samples across an unexpected shutdown.
pub fn save_json<T: Serialize>(p: &Path, v: &T, durable: bool) -> std::io::Result<()> {
    let tmp = p.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        let data = serde_json::to_vec(v)?;
        f.write_all(&data)?;
        if durable {
            f.sync_all()?;
        }
    }
    fs::rename(&tmp, p)
}

// Telemetry

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GpuSample {
    pub name: String,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub util_pct: Option<f32>,
    pub mem_used_mb: Option<f32>,
    pub mem_total_mb: Option<f32>,
    pub clock_mhz: Option<f32>,
}

impl GpuSample {
    pub fn power_ratio(&self) -> Option<f32> {
        match (self.power_w, self.power_limit_w) {
            (Some(p), Some(l)) if l > 1.0 => Some(p / l),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProcInfo {
    pub name: String,
    pub count: u32,
    pub cpu_pct: f32,
    pub ram_mb: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sample {
    pub t: DateTime<Utc>,
    pub cpu_pct: f32,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub cpu_temp_c: Option<f32>,
    pub gpu: Option<GpuSample>,
    pub on_battery: Option<bool>,
    pub battery_pct: Option<u8>,
    pub top_cpu: Vec<ProcInfo>,
    pub top_ram: Vec<ProcInfo>,
}

impl Sample {
    pub fn ram_pct(&self) -> f32 {
        if self.ram_total_mb == 0 {
            0.0
        } else {
            self.ram_used_mb as f32 * 100.0 / self.ram_total_mb as f32
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Warning {
    pub t: DateTime<Utc>,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Heartbeat {
    pub version: String,
    pub session_start: DateTime<Utc>,
    pub last_update: DateTime<Utc>,
    #[serde(default)]
    pub clean_exit: bool,
    #[serde(default)]
    pub samples: VecDeque<Sample>,
    #[serde(default)]
    pub warnings: VecDeque<Warning>,
    /// In-memory history size, calculated from the active settings.
    #[serde(skip, default = "default_capacity")]
    pub capacity: usize,
}

fn default_capacity() -> usize {
    MAX_SAMPLES
}

/// Limit writes by keeping only recent readings on disk.
pub const DISK_SAMPLES: usize = 300;
/// Retain full process lists for the newest samples.
const DISK_DETAILED: usize = 12;

impl Heartbeat {
    pub fn new() -> Self {
        let now = Utc::now();
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            session_start: now,
            last_update: now,
            clean_exit: false,
            samples: VecDeque::new(),
            warnings: VecDeque::new(),
            capacity: MAX_SAMPLES,
        }
    }

    pub fn push_sample(&mut self, s: Sample) {
        self.last_update = s.t;
        self.samples.push_back(s);
        while self.samples.len() > self.capacity.max(1) {
            self.samples.pop_front();
        }
    }

    /// Compact the history for disk storage.
    pub fn for_disk(&self) -> Heartbeat {
        let skip = self.samples.len().saturating_sub(DISK_SAMPLES);
        let detailed_from = self.samples.len().saturating_sub(DISK_DETAILED);
        Heartbeat {
            version: self.version.clone(),
            session_start: self.session_start,
            last_update: self.last_update,
            clean_exit: self.clean_exit,
            samples: self
                .samples
                .iter()
                .enumerate()
                .skip(skip)
                .map(|(i, s)| {
                    if i >= detailed_from {
                        return s.clone();
                    }
                    // Older samples need only the leading CPU process. Avoid allocating
                    // full process lists and cloning names just to discard them.
                    Sample {
                        t: s.t,
                        cpu_pct: s.cpu_pct,
                        ram_used_mb: s.ram_used_mb,
                        ram_total_mb: s.ram_total_mb,
                        cpu_temp_c: s.cpu_temp_c,
                        gpu: s.gpu.clone(),
                        on_battery: s.on_battery,
                        battery_pct: s.battery_pct,
                        top_cpu: s.top_cpu.first().cloned().into_iter().collect(),
                        top_ram: Vec::new(),
                    }
                })
                .collect(),
            warnings: self.warnings.clone(),
            capacity: self.capacity,
        }
    }

    pub fn push_warning(&mut self, text: String) {
        self.warnings.push_back(Warning {
            t: Utc::now(),
            text,
        });
        while self.warnings.len() > MAX_WARNINGS {
            self.warnings.pop_front();
        }
    }

    pub fn last(&self) -> Option<&Sample> {
        self.samples.back()
    }
}

pub fn load_heartbeat() -> Option<Heartbeat> {
    load_json(&heartbeat_path())
}

// Reported incidents

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IncidentSummary {
    pub id: u64,
    pub when: DateTime<Utc>,
    pub title: String,
    // Older versions saved only formatted text. Keep it for offline exports.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub details: String,
    #[serde(default)]
    pub kind: Option<crate::diagnose::CrashKind>,
    #[serde(default)]
    pub restart_only: bool,
    #[serde(default)]
    pub hardware_events: usize,
    #[serde(default)]
    pub analysis: Option<crate::diagnose::Analysis>,
    #[serde(default)]
    pub reading: Option<Sample>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Seen {
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub initialized: bool,
    /// Kernel-Power 41 event record IDs already handled.
    #[serde(default)]
    pub records: Vec<u64>,
    #[serde(default)]
    pub last_report: Option<PathBuf>,
    #[serde(default)]
    pub last_incident: Option<IncidentSummary>,
    #[serde(default)]
    pub snapshots: Vec<IncidentSummary>,
}

impl Seen {
    pub fn load() -> Self {
        let mut seen: Seen = load_json(&seen_path()).unwrap_or_default();
        let cutoff = Utc::now() - chrono::Duration::days(30);
        seen.snapshots.retain(|s| s.when >= cutoff);
        if seen.language != "en" {
            // Previous releases cached localized text. Rebuild it from events on demand.
            seen.last_incident = None;
            seen.snapshots.clear();
            seen.language = "en".into();
        }
        seen
    }
    pub fn save(&mut self) {
        if self.records.len() > 1000 {
            let cut = self.records.len() - 1000;
            self.records.drain(..cut);
        }
        let _ = save_json(&seen_path(), self, false);
    }
}

// Preferences

/// Only the settings controlled by a preset are restored. Startup, battery,
/// animations and opening crash reports remain global user choices.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomProfile {
    interval_secs: u64,
    history_minutes: u32,
    hw_check_secs: u64,
    auto_clean_ram: bool,
    auto_clean_threshold: f32,
    gpu_temp_warn: f32,
    ram_warn: f32,
    cpu_temp_warn: f32,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Seconds between samples.
    pub interval_secs: u64,
    /// Allow optimization under sustained memory pressure.
    pub auto_clean_ram: bool,
    pub auto_clean_threshold: f32,
    /// Warning thresholds.
    pub gpu_temp_warn: f32,
    pub cpu_temp_warn: f32,
    pub ram_warn: f32,
    pub battery_warn: u8,
    /// Current profile ID or custom.
    pub preset: String,
    /// Minutes of readings kept in memory.
    pub history_minutes: u32,
    /// Seconds between hardware log checks.
    pub hw_check_secs: u64,
    pub open_crash_details: bool,
    pub animations: bool,
    pub custom: Option<CustomProfile>,
    pub cleanup: crate::cleanup::Options,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            interval_secs: 5,
            auto_clean_ram: true,
            auto_clean_threshold: 90.0,
            gpu_temp_warn: 85.0,
            cpu_temp_warn: 92.0,
            ram_warn: 92.0,
            battery_warn: 10,
            preset: "balanced".into(),
            history_minutes: 10,
            hw_check_secs: 60,
            open_crash_details: true,
            animations: true,
            custom: None,
            cleanup: Default::default(),
        }
    }
}

impl Config {
    pub fn remember_custom(&mut self) {
        if self.preset == "custom" {
            self.custom = Some(CustomProfile {
                interval_secs: self.interval_secs,
                history_minutes: self.history_minutes,
                hw_check_secs: self.hw_check_secs,
                auto_clean_ram: self.auto_clean_ram,
                auto_clean_threshold: self.auto_clean_threshold,
                gpu_temp_warn: self.gpu_temp_warn,
                ram_warn: self.ram_warn,
                cpu_temp_warn: self.cpu_temp_warn,
            });
        }
    }

    pub fn restore_custom(&mut self) {
        if let Some(p) = &self.custom {
            self.interval_secs = p.interval_secs;
            self.history_minutes = p.history_minutes;
            self.hw_check_secs = p.hw_check_secs;
            self.auto_clean_ram = p.auto_clean_ram;
            self.auto_clean_threshold = p.auto_clean_threshold;
            self.gpu_temp_warn = p.gpu_temp_warn;
            self.ram_warn = p.ram_warn;
            self.cpu_temp_warn = p.cpu_temp_warn;
            self.preset = "custom".into();
        }
    }

    /// Bound the number of readings for the selected interval.
    pub fn sample_capacity(&self) -> usize {
        let secs = self.history_minutes.clamp(1, 120) as u64 * 60;
        (secs / self.interval_secs.max(1)).clamp(30, 3600) as usize
    }

    pub fn load() -> Self {
        let mut c = match load_json::<Config>(&config_path()) {
            Some(c) => c,
            None if config_path().exists() => return Config::default(),
            None => Config::default(),
        };
        if let Some(preset) = crate::presets::current(&c) {
            c.preset = preset.id().to_owned();
        }
        c.cleanup.normalize();
        let _ = c.save();
        c
    }

    pub fn update(
        &mut self,
        custom_profile: bool,
        change: impl FnOnce(&mut Config),
    ) -> std::io::Result<()> {
        let mut draft = self.clone();
        change(&mut draft);
        if custom_profile {
            draft.preset = "custom".into();
            draft.remember_custom();
        }
        draft.save()?;
        *self = draft;
        Ok(())
    }
    pub fn save(&self) -> std::io::Result<()> {
        save_json(&config_path(), self, false)
    }
}
