//! Check the previous Windows session for unexpected shutdowns.

use crate::diagnose::{self, Analysis, Incident};
use crate::state::{Heartbeat, IncidentSummary, Seen};
use crate::{events, report, winutil};
use std::path::PathBuf;

pub struct CheckResult {
    pub report: Option<PathBuf>,
    pub message: String,
    pub crash: bool,
    pub incident: Option<IncidentSummary>,
}

const DAYS: u32 = 30;
const DAY_MS: u64 = 86_400_000;

/// The preview mode analyzes the latest incident without acknowledging it.
pub fn check(prev: Option<Heartbeat>, force_newest: bool) -> Option<CheckResult> {
    let mut seen = Seen::load();
    let evs = match events::query_all(DAYS as u64 * DAY_MS) {
        Ok(e) => e,
        Err(e) => {
            winutil::log(&format!("Could not read the Windows event log. {e}"));
            return None;
        }
    };
    let incidents = diagnose::find_incidents(&evs);
    winutil::log(&format!(
        "Startup found {} events and {} crashes in the past {DAYS} days",
        evs.len(),
        incidents.len()
    ));

    // Establish a baseline without showing every historical crash.
    if !seen.initialized && !force_newest {
        seen.initialized = true;
        seen.records = incidents.iter().map(|i| i.record_id).collect();
        if incidents.is_empty() {
            seen.save();
            return None;
        }
        let path = match report::history_report(&evs, &incidents, DAYS) {
            Ok(p) => p,
            Err(e) => {
                winutil::log(&format!("Could not save the report. {e}"));
                seen.save();
                return None;
            }
        };
        seen.last_report = Some(path.clone());
        seen.save();
        return Some(CheckResult {
            report: Some(path),
            message: format!(
                "PC Protector found {} unexpected shutdowns or crashes in the past {DAYS} days.",
                incidents.len()
            ),
            crash: true,
            incident: None,
        });
    }

    let new: Vec<&Incident> = if force_newest {
        incidents.last().into_iter().collect()
    } else {
        incidents
            .iter()
            .filter(|i| !seen.records.contains(&i.record_id))
            .collect()
    };
    if new.is_empty() {
        return None;
    }

    let newest_id = new.last().map(|i| i.record_id);
    let mut items = Vec::new();
    for inc in &new {
        let hb = if Some(inc.record_id) == newest_id {
            prev.clone()
                .filter(|h| diagnose::heartbeat_matches(h, inc, &evs))
        } else {
            None
        };
        let a = diagnose::analyze(inc, hb.as_ref());
        items.push(((*inc).clone(), a, hb));
    }

    let path = match report::crash_report(&items) {
        Ok(p) => Some(p),
        Err(e) => {
            winutil::log(&format!("Could not save the report. {e}"));
            None
        }
    };
    let (inc, a, hb) = items.last().unwrap();
    let summary = summarize(inc, a, hb.as_ref());
    if !force_newest {
        for inc in &new {
            if !seen.records.contains(&inc.record_id) {
                seen.records.push(inc.record_id);
            }
        }
        seen.initialized = true;
        seen.last_report = path.clone();
        // Keep only matched readings, and only for the history window.
        if let Some(old) = seen.last_incident.take().filter(|s| {
            s.reading.is_some()
                && s.when >= chrono::Utc::now() - chrono::Duration::days(DAYS.into())
        }) {
            seen.snapshots.push(old);
            if seen.snapshots.len() > 128 {
                seen.snapshots.remove(0);
            }
        }
        seen.last_incident = Some(summary.clone());
        seen.save();
    }

    let when = report::fmt_time(inc.crash_time.unwrap_or(inc.boot_time));
    let mut msg = format!("Unexpected shutdown detected ({when}).\n\n{}\n", a.headline);
    if let Some(s) = hb.as_ref().and_then(|h| h.last()) {
        msg.push_str(&format!(
            "\nLast reading before the crash ({})\n{}\n",
            report::fmt_time(s.t),
            diagnose::describe_sample(s)
        ));
    }
    if let Some(c) = a.causes.first() {
        msg.push_str(&format!("\nLeading possible cause · {}.\n", c.title));
    }
    if items.len() > 1 {
        msg.push_str(&format!("\nNew crashes · {}.\n", items.len()));
    }
    msg.push_str("\nSee Diagnostics for the full report.");
    Some(CheckResult {
        report: path,
        message: msg,
        crash: true,
        incident: Some(summary),
    })
}

/// On-demand history report from the menu or --history.
pub fn history() -> Result<(PathBuf, usize), String> {
    let evs = events::query_all(DAYS as u64 * DAY_MS)?;
    let incidents = diagnose::find_incidents(&evs);
    let p = report::history_report(&evs, &incidents, DAYS).map_err(|e| e.to_string())?;
    Ok((p, incidents.len()))
}

pub(crate) fn summarize(
    incident: &Incident,
    analysis: &Analysis,
    hb: Option<&Heartbeat>,
) -> IncidentSummary {
    IncidentSummary {
        id: incident.record_id,
        when: incident.crash_time.unwrap_or(incident.boot_time),
        title: analysis.headline.clone(),
        details: String::new(),
        kind: Some(incident.kind.clone()),
        restart_only: incident.crash_time.is_none(),
        hardware_events: incident
            .related
            .iter()
            .filter(|ev| ev.provider.to_ascii_lowercase().contains("whea"))
            .count(),
        analysis: Some(analysis.clone()),
        reading: hb.and_then(Heartbeat::last).cloned(),
    }
}

pub fn incident_history() -> Result<Vec<IncidentSummary>, String> {
    let events = events::query_all(DAYS as u64 * DAY_MS)?;
    let seen = Seen::load();
    let oldest = chrono::Local::now().date_naive() - chrono::Duration::days(29);
    let mut saved: std::collections::HashMap<_, _> = seen
        .snapshots
        .into_iter()
        .chain(seen.last_incident)
        .filter(|s| s.analysis.is_some())
        .map(|s| ((s.id, s.when), s))
        .collect();
    Ok(diagnose::find_incidents(&events)
        .iter()
        .rev()
        .filter(|inc| {
            inc.crash_time
                .unwrap_or(inc.boot_time)
                .with_timezone(&chrono::Local)
                .date_naive()
                >= oldest
        })
        .map(|incident| {
            let when = incident.crash_time.unwrap_or(incident.boot_time);
            saved
                .remove(&(incident.record_id, when))
                .unwrap_or_else(|| summarize(incident, &diagnose::analyze(incident, None), None))
        })
        .collect())
}
