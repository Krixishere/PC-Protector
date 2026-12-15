//! Collect system metrics and periodically write the heartbeat.
//! After a shutdown, the last write preserves readings leading up to it.

use crate::state::{heartbeat_path, save_json, Config, GpuSample, Heartbeat, ProcInfo, Sample};
use crate::winutil::{hidden_cmd, log, power_status};
use crate::{diagnose, events, ram};
use chrono::Utc;
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{Components, ProcessesToUpdate, System};

const RAM_PRESSURE_SAMPLES: u8 = 3;
const RAM_OPTIMIZATION_INTERVAL: Duration = Duration::from_secs(600);

// Partition in linear time, then sort only the five visible rows.
fn ranked(
    list: &mut [ProcInfo],
    compare: impl Fn(&ProcInfo, &ProcInfo) -> std::cmp::Ordering,
) -> Vec<ProcInfo> {
    let n = list.len().min(5);
    if list.len() > n {
        list.select_nth_unstable_by(n, &compare);
    }
    list[..n].sort_unstable_by(compare);
    list[..n].to_vec()
}

#[derive(Default)]
struct RamPressure {
    high_samples: u8,
    last_attempt: Option<Instant>,
}

impl RamPressure {
    fn ready(&mut self, high: bool, now: Instant) -> bool {
        self.high_samples = if high {
            (self.high_samples + 1).min(RAM_PRESSURE_SAMPLES)
        } else {
            0
        };
        self.high_samples == RAM_PRESSURE_SAMPLES
            && self
                .last_attempt
                .is_none_or(|last| now - last >= RAM_OPTIMIZATION_INTERVAL)
    }
}

pub struct Monitor {
    sys: System,
    comps: Components,
    nvidia: Option<crate::nvml::Nvidia>,
    gpu_available: bool,
    ncpu: f32,
}

impl Monitor {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        let ncpu = sys.cpus().len().max(1) as f32;
        let comps = Components::new_with_refreshed_list();
        let nvidia = crate::nvml::Nvidia::open().filter(|n| n.sample().is_some());
        let gpu_available = nvidia.is_none() && query_gpu().is_some();
        Self {
            sys,
            comps,
            nvidia,
            gpu_available,
            ncpu,
        }
    }

    pub fn sample(&mut self) -> Sample {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        self.comps.refresh(false);

        // ACPI temperature is available on some systems.
        let cpu_temp = self
            .comps
            .iter()
            .filter_map(|c| c.temperature())
            .filter(|t| *t > 5.0 && *t < 125.0)
            .fold(None, |acc: Option<f32>, t| {
                Some(acc.map_or(t, |a| a.max(t)))
            });

        // Group processes by executable name.
        let mut agg: HashMap<String, (f32, u64, u32)> = HashMap::new();
        for p in self.sys.processes().values() {
            let name = p.name().to_string_lossy().to_string();
            if name.is_empty() || name == "System Idle Process" || name == "Idle" {
                continue;
            }
            let e = agg.entry(name).or_insert((0.0, 0, 0));
            e.0 += p.cpu_usage() / self.ncpu;
            e.1 += p.memory();
            e.2 += 1;
        }
        let mut list: Vec<ProcInfo> = agg
            .into_iter()
            .map(|(name, (cpu, mem, count))| ProcInfo {
                name,
                count,
                cpu_pct: cpu,
                ram_mb: mem / 1_048_576,
            })
            .collect();
        let top_cpu = ranked(&mut list, |a, b| {
            b.cpu_pct
                .total_cmp(&a.cpu_pct)
                .then_with(|| a.name.cmp(&b.name))
        });
        let top_ram = ranked(&mut list, |a, b| {
            b.ram_mb.cmp(&a.ram_mb).then_with(|| a.name.cmp(&b.name))
        });

        let gpu = if let Some(nvidia) = &self.nvidia {
            nvidia.sample()
        } else if self.gpu_available {
            query_gpu()
        } else {
            None
        };
        let (on_battery, battery_pct) = power_status();

        let total = self.sys.total_memory();
        let avail = self.sys.available_memory();
        Sample {
            t: Utc::now(),
            cpu_pct: self.sys.global_cpu_usage(),
            ram_used_mb: total.saturating_sub(avail) / 1_048_576,
            ram_total_mb: total / 1_048_576,
            cpu_temp_c: cpu_temp,
            gpu,
            on_battery,
            battery_pct,
            top_cpu,
            top_ram,
        }
    }
}

/// Query NVIDIA telemetry with the driver utility.
pub fn query_gpu() -> Option<GpuSample> {
    let out = hidden_cmd("nvidia-smi")
        .args([
            "--query-gpu=name,temperature.gpu,power.draw,power.limit,utilization.gpu,memory.used,memory.total,clocks.gr",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s.lines().next()?;
    let f: Vec<&str> = line.split(',').map(|x| x.trim()).collect();
    if f.len() < 8 {
        return None;
    }
    let num = |x: &str| x.parse::<f32>().ok();
    Some(GpuSample {
        name: f[0].to_string(),
        temp_c: num(f[1]),
        power_w: num(f[2]),
        power_limit_w: num(f[3]),
        util_pct: num(f[4]),
        mem_used_mb: num(f[5]),
        mem_total_mb: num(f[6]),
        clock_mhz: num(f[7]),
    })
}

pub fn spawn(
    hb: Arc<Mutex<Heartbeat>>,
    cfg: Arc<Mutex<Config>>,
    stop: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut mon = Monitor::new();
        let mut last_warn: HashMap<String, Instant> = HashMap::new();
        let mut ram_pressure = RamPressure::default();
        let mut last_hw_check = Instant::now();
        thread::sleep(Duration::from_secs(1));

        while !stop.load(Ordering::Relaxed) {
            let started = Instant::now();
            let c = cfg.lock().unwrap().clone();
            let s = mon.sample();
            let mut warns: Vec<(String, String)> = Vec::new();

            // Evaluate warning thresholds.
            let ram = s.ram_pct();
            if ram >= c.ram_warn {
                warns.push((
                    "ram".into(),
                    format!(
                        "RAM usage reached {ram:.0}% ({} of {} MB)",
                        s.ram_used_mb, s.ram_total_mb
                    ),
                ));
            }
            if let Some(g) = &s.gpu {
                if let Some(t) = g.temp_c {
                    if t >= c.gpu_temp_warn {
                        warns.push((
                            "gpu_temp".into(),
                            format!("High GPU temperature · {t:.0} °C"),
                        ));
                    }
                }
            }
            if let Some(t) = s.cpu_temp_c {
                if t >= c.cpu_temp_warn {
                    warns.push((
                        "cpu_temp".into(),
                        format!("High ACPI sensor reading · {t:.0} °C"),
                    ));
                }
            }
            if s.on_battery == Some(true) {
                if let Some(p) = s.battery_pct {
                    if p <= c.battery_warn {
                        warns.push(("battery".into(), format!("Battery low · {p}%")));
                    }
                }
            }

            // Poll hardware events at the configured interval.
            let hw_every = c.hw_check_secs.clamp(10, 600);
            if last_hw_check.elapsed() >= Duration::from_secs(hw_every) {
                last_hw_check = Instant::now();
                if let Ok(evs) = events::query(events::HW_IDS, hw_every * 1000 + 15_000, 50) {
                    for e in evs {
                        if let Some(info) = diagnose::hw_event_info(&e) {
                            warns.push((
                                format!("hw-{}-{}", e.provider, e.id),
                                format!(
                                    "System log · {} ({} {})",
                                    info.text,
                                    e.provider_short(),
                                    e.id
                                ),
                            ));
                        }
                    }
                }
            }

            if ram_pressure.ready(c.auto_clean_ram && ram >= c.auto_clean_threshold, started)
                && !stop.load(Ordering::Relaxed)
            {
                match ram::clean(ram::Mode::Optimize, Some(&mon.sys)) {
                    Ok(result) => {
                        ram_pressure.last_attempt = Some(Instant::now());
                        log(&format!(
                            "Automatic memory optimization ({ram:.0}%). {}",
                            result.summary()
                        ));
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => {
                        ram_pressure.last_attempt = Some(Instant::now());
                        log(&format!("Automatic memory optimization failed. {e}"));
                    }
                }
            }

            let snapshot = {
                let mut h = hb.lock().unwrap();
                h.capacity = c.sample_capacity();
                h.push_sample(s);
                for (key, text) in warns {
                    let fresh = last_warn
                        .get(&key)
                        .map_or(true, |t| t.elapsed() > Duration::from_secs(600));
                    if fresh {
                        last_warn.insert(key, Instant::now());
                        log(&format!("Warning: {text}"));
                        h.push_warning(text);
                    }
                }
                h.for_disk()
            };
            if let Err(e) = save_json(&heartbeat_path(), &snapshot, true) {
                log(&format!("Could not save monitoring history. {e}"));
            }

            // Stay responsive to shutdown while waiting for the next sample.
            let interval = Duration::from_secs(c.interval_secs.max(2));
            while started.elapsed() < interval && !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(200));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ram_optimization_requires_consecutive_high_samples_and_a_cooldown() {
        let mut pressure = RamPressure::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);

        assert!(!pressure.ready(true, at(0)));
        assert!(!pressure.ready(true, at(5)));
        assert!(!pressure.ready(false, at(10)));
        assert!(!pressure.ready(true, at(15)));
        assert!(!pressure.ready(true, at(20)));
        assert!(pressure.ready(true, at(25)));

        pressure.last_attempt = Some(at(25));
        assert!(!pressure.ready(true, at(624)));
        assert!(pressure.ready(true, at(625)));
        assert!(!pressure.ready(false, at(630)));
    }
}
