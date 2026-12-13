//! Read the Windows System event log through wevtutil.

use crate::winutil::hidden_cmd;
use chrono::{DateTime, Utc};

#[derive(Clone, Debug)]
pub struct SysEvent {
    pub time: DateTime<Utc>,
    pub provider: String,
    pub id: u32,
    pub record_id: u64,
    pub data: Vec<(String, String)>,
    pub binary: Option<String>,
}

impl SysEvent {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.data
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn provider_short(&self) -> &str {
        self.provider.trim_start_matches("Microsoft-Windows-")
    }

    pub fn is(&self, provider_contains: &str, id: u32) -> bool {
        self.id == id
            && self
                .provider
                .to_ascii_lowercase()
                .contains(&provider_contains.to_ascii_lowercase())
    }

    pub fn data_summary(&self) -> String {
        let s: Vec<String> = self
            .data
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| {
                if k.parse::<usize>().is_ok() {
                    v.clone()
                } else {
                    format!("{k}={v}")
                }
            })
            .collect();
        let mut out = s.join("; ");
        if out.chars().count() > 220 {
            out = out.chars().take(220).collect::<String>() + "…";
        }
        out
    }
}

/// Crash and restart events.
pub const CRASH_IDS: &[u32] = &[41, 6008, 1001, 6005];
/// Hardware events and warnings, filtered by provider later.
pub const HW_IDS: &[u32] = &[
    17, 18, 19, 20, 46, 47, 4101, 13, 14, 153, 7, 11, 51, 129, 55, 37, 2004, 161, 162,
];

pub fn query_all(within_ms: u64) -> Result<Vec<SysEvent>, String> {
    let ids: Vec<u32> = CRASH_IDS.iter().chain(HW_IDS.iter()).copied().collect();
    query(&ids, within_ms, 3000)
}

pub fn query(ids: &[u32], within_ms: u64, max: u32) -> Result<Vec<SysEvent>, String> {
    let mut all = Vec::new();
    // Batch queries to stay within the XPath condition limit.
    for chunk in ids.chunks(8) {
        let cond = chunk
            .iter()
            .map(|i| format!("EventID={i}"))
            .collect::<Vec<_>>()
            .join(" or ");
        let q =
            format!("*[System[({cond}) and TimeCreated[timediff(@SystemTime) <= {within_ms}]]]");
        let out = hidden_cmd("wevtutil")
            .args([
                "qe",
                "System",
                &format!("/q:{q}"),
                "/f:xml",
                &format!("/c:{max}"),
                "/rd:true",
            ])
            .output()
            .map_err(|e| format!("Could not start wevtutil. {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "wevtutil: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        all.extend(parse(&String::from_utf8_lossy(&out.stdout)));
    }
    all.sort_by_key(|e| (e.time, e.record_id));
    all.dedup_by_key(|e| e.record_id);
    Ok(all)
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

pub fn parse(xml: &str) -> Vec<SysEvent> {
    let body = xml.trim().trim_start_matches('\u{feff}');
    if body.is_empty() {
        return Vec::new();
    }
    let wrapped = format!("<Events>{body}</Events>");
    let doc = match roxmltree::Document::parse(&wrapped) {
        Ok(d) => d,
        Err(e) => {
            crate::winutil::log(&format!("Could not parse event log XML. {e}"));
            return Vec::new();
        }
    };
    let mut v = Vec::new();
    for ev in doc
        .root_element()
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "Event")
    {
        let Some(sys) = child(ev, "System") else {
            continue;
        };
        let provider = child(sys, "Provider")
            .and_then(|p| p.attribute("Name"))
            .unwrap_or("")
            .to_string();
        let id = child(sys, "EventID")
            .and_then(|n| n.text())
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
        let record_id = child(sys, "EventRecordID")
            .and_then(|n| n.text())
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
        let Some(time) = child(sys, "TimeCreated")
            .and_then(|n| n.attribute("SystemTime"))
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.with_timezone(&Utc))
        else {
            continue;
        };

        let mut data = Vec::new();
        let mut binary = None;
        if let Some(ed) = child(ev, "EventData") {
            for (i, d) in ed.children().filter(|n| n.is_element()).enumerate() {
                match d.tag_name().name() {
                    "Data" => data.push((
                        d.attribute("Name")
                            .map(String::from)
                            .unwrap_or_else(|| i.to_string()),
                        d.text().unwrap_or("").trim().to_string(),
                    )),
                    "Binary" => binary = d.text().map(|s| s.trim().to_string()),
                    _ => {}
                }
            }
        }
        if let Some(ud) = child(ev, "UserData") {
            for d in ud
                .descendants()
                .filter(|n| n.is_element() && !n.children().any(|c| c.is_element()))
            {
                data.push((
                    d.tag_name().name().to_string(),
                    d.text().unwrap_or("").trim().to_string(),
                ));
            }
        }

        v.push(SysEvent {
            time,
            provider,
            id,
            record_id,
            data,
            binary,
        });
    }
    v
}
