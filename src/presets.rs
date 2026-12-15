//! Monitoring profiles and optional Windows power plans.

use crate::state::Config;
use crate::winutil::{hidden_cmd, log};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    Game,
    Balanced,
    Quiet,
    Hunter,
}

pub const ALL: [Preset; 4] = [
    Preset::Game,
    Preset::Balanced,
    Preset::Quiet,
    Preset::Hunter,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PowerPlan {
    High,
    Balanced,
    Saver,
}

impl PowerPlan {
    fn alias(self) -> &'static str {
        match self {
            PowerPlan::High => "SCHEME_MIN",
            PowerPlan::Balanced => "SCHEME_BALANCED",
            PowerPlan::Saver => "SCHEME_MAX",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PowerPlan::High => "High performance",
            PowerPlan::Balanced => "Balanced",
            PowerPlan::Saver => "Power saver",
        }
    }
}

impl Preset {
    pub fn id(self) -> &'static str {
        match self {
            Preset::Game => "gaming",
            Preset::Balanced => "balanced",
            Preset::Quiet => "quiet",
            Preset::Hunter => "crash-watch",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "gra" => Some(Self::Game),
            "zrownowazony" => Some(Self::Balanced),
            "cichy" => Some(Self::Quiet),
            "lowca" => Some(Self::Hunter),
            _ => ALL.into_iter().find(|p| p.id() == id),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Preset::Game => "Gaming",
            Preset::Balanced => "Balanced",
            Preset::Quiet => "Quiet",
            Preset::Hunter => "Crash Watch",
        }
    }

    pub fn tagline(self) -> &'static str {
        match self {
            Preset::Game => "Fast readings during demanding games.",
            Preset::Balanced => "Everyday monitoring and alerts.",
            Preset::Quiet => "Less frequent sampling to save power.",
            Preset::Hunter => "Detailed readings before a crash.",
        }
    }

    pub fn power_plan(self) -> Option<PowerPlan> {
        match self {
            Preset::Game => Some(PowerPlan::High),
            Preset::Balanced => Some(PowerPlan::Balanced),
            Preset::Quiet => Some(PowerPlan::Saver),
            Preset::Hunter => None,
        }
    }

    /// Short description lines for the profile card.
    pub fn details(self) -> [String; 3] {
        let mut c = Config::default();
        self.apply_to(&mut c);
        let ram = if c.auto_clean_ram {
            format!("Auto RAM at {:.0}%", c.auto_clean_threshold)
        } else {
            "Manual RAM cleanup".into()
        };
        let plan = self
            .power_plan()
            .map_or("Keep the current power plan".to_string(), |p| {
                format!("Power plan · {}", p.label())
            });
        [
            format!(
                "Every {} s · {} min of history",
                c.interval_secs, c.history_minutes
            ),
            format!("{ram} · GPU alert at {:.0} °C", c.gpu_temp_warn),
            plan,
        ]
    }

    pub fn apply_to(self, c: &mut Config) {
        c.remember_custom();
        let (interval, history, hw, auto, threshold, gpu, ram, cpu) = match self {
            Preset::Game => (2, 10, 60, true, 85.0, 83.0, 90.0, 92.0),
            Preset::Balanced => (5, 10, 60, true, 90.0, 85.0, 92.0, 92.0),
            Preset::Quiet => (10, 15, 120, false, 92.0, 87.0, 94.0, 94.0),
            Preset::Hunter => (3, 20, 20, false, 90.0, 80.0, 88.0, 90.0),
        };
        c.preset = self.id().into();
        c.interval_secs = interval;
        c.history_minutes = history;
        c.hw_check_secs = hw;
        c.auto_clean_ram = auto;
        c.auto_clean_threshold = threshold;
        c.gpu_temp_warn = gpu;
        c.ram_warn = ram;
        c.cpu_temp_warn = cpu;
    }
}

pub fn current(c: &Config) -> Option<Preset> {
    Preset::from_id(&c.preset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_preserves_custom_values_and_loads_new_defaults() {
        let c: Config = serde_json::from_str(
            r#"{"preset":"zrownowazony","interval_secs":10,"auto_clean_ram":false,"first_run_done":true}"#
        ).unwrap();
        assert_eq!(current(&c), Some(Preset::Balanced));
        assert_eq!(c.interval_secs, 10);
        assert!(!c.auto_clean_ram);
        assert!(c.open_crash_details && c.animations);
        assert_eq!(c.battery_warn, 10);
    }

    #[test]
    fn custom_survives_switching_and_a_restart() {
        let mut c = Config {
            preset: "custom".into(),
            interval_secs: 15,
            auto_clean_threshold: 94.,
            ..Config::default()
        };
        Preset::Quiet.apply_to(&mut c);
        Preset::Hunter.apply_to(&mut c);
        c.animations = false;
        let mut restored: Config =
            serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        restored.restore_custom();
        assert_eq!(restored.interval_secs, 15);
        assert_eq!(restored.auto_clean_threshold, 94.);
        assert!(!restored.animations);
        assert_eq!(current(&restored), None);
    }

    #[test]
    fn profiles_keep_personal_preferences() {
        for (old, p) in ["gra", "zrownowazony", "cichy", "lowca"]
            .into_iter()
            .zip(ALL)
        {
            assert_eq!(Preset::from_id(old), Some(p));
            let mut c = Config {
                animations: false,
                open_crash_details: false,
                battery_warn: 20,
                ..Config::default()
            };
            p.apply_to(&mut c);
            assert_eq!(current(&c), Some(p));
            assert!(!c.animations && !c.open_crash_details);
            assert_eq!(c.battery_warn, 20);
            assert_eq!(
                c.sample_capacity() as u64 * c.interval_secs,
                c.history_minutes as u64 * 60
            );
        }
    }
}

fn set_power_plan(plan: PowerPlan) -> Result<(), String> {
    let out = hidden_cmd("powercfg")
        .args(["/setactive", plan.alias()])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

/// Save the profile and report whether the power plan changed.
pub fn apply(preset: Preset, cfg: &std::sync::Mutex<Config>) -> Result<String, String> {
    {
        let mut c = cfg.lock().unwrap();
        let backup = c.clone();
        preset.apply_to(&mut c);
        if let Err(e) = c.save() {
            *c = backup;
            return Err(format!("Could not save profile. {e}"));
        }
    }
    let mut msg = format!("{} profile applied.", preset.name());
    if let Some(plan) = preset.power_plan() {
        match set_power_plan(plan) {
            Ok(()) => msg.push_str(&format!(" Power plan set to {}.", plan.label())),
            Err(e) => {
                log(&format!("powercfg {}: {e}", plan.alias()));
                msg.push_str(&format!(
                    " The {} power plan is unavailable. Windows kept the current plan.",
                    plan.label()
                ));
            }
        }
    }
    log(&msg);
    Ok(msg)
}
