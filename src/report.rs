//! Local HTML reports for crashes, history and system status.

use crate::diagnose::{self, Analysis, CrashKind, Incident, Sev};
use crate::events::SysEvent;
use crate::state::{reports_dir, Heartbeat, Sample};
use chrono::{DateTime, Local, Utc};
use std::fmt::Write as _;
use std::path::PathBuf;

pub fn fmt_time(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

fn fmt_hms(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M:%S").to_string()
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Render inline code enclosed in backticks.
fn rich(s: &str) -> String {
    let e = esc(s);
    let mut out = String::new();
    let mut open = false;
    for part in e.split('`') {
        if open {
            let _ = write!(out, "<code>{part}</code>");
        } else {
            out.push_str(part);
        }
        open = !open;
    }
    out
}

const CSS: &str = r#"
:root{--bg:#0d1017;--bg2:#11151e;--card:#161b26;--card2:#1c2230;--line:#252c3c;--txt:#eaeef6;--mut:#8b94a8;--faint:#5c657a;
--acc:#2ac9aa;--acc2:#59e9c8;--red:#f87171;--org:#fbbf24;--grn:#34d399;--blu:#60a5fa;--r:16px}
*{box-sizing:border-box}html{scroll-behavior:smooth}
body{margin:0;background:radial-gradient(1200px 600px at 10% -10%,#2ac9aa1f,transparent 60%),radial-gradient(900px 500px at 110% 0%,#59e9c814,transparent 55%),var(--bg);
color:var(--txt);font:15px/1.6 "Inter","Segoe UI Variable Text","Segoe UI",system-ui,sans-serif;min-height:100vh}
.top{position:sticky;top:0;z-index:5;backdrop-filter:blur(14px);background:#0d1017cc;border-bottom:1px solid var(--line)}
.top .in{max-width:1040px;margin:0 auto;padding:12px 24px;display:flex;align-items:center;gap:12px}
.logo{width:34px;height:34px;border-radius:10px;background:linear-gradient(135deg,var(--acc),var(--acc2));display:grid;place-items:center;box-shadow:0 6px 20px #2ac9aa55}
.brand b{display:block;font-size:15px}.brand span{color:var(--faint);font-size:12px}
.top .when{margin-left:auto;color:var(--mut);font-size:13px}
main{max-width:1040px;margin:0 auto;padding:34px 24px 70px}
h1{font-size:32px;line-height:1.2;margin:0 0 6px;letter-spacing:-.5px}
h2{font-size:20px;margin:36px 0 12px;letter-spacing:-.2px}h3{font-size:16px;margin:0 0 6px}
.sub{color:var(--mut);margin-bottom:24px;font-size:15px}
.card{background:linear-gradient(180deg,var(--card2),var(--card));border:1px solid var(--line);border-radius:var(--r);padding:20px 22px;margin:14px 0;
box-shadow:0 10px 30px #00000040;animation:up .5s cubic-bezier(.2,.8,.2,1) both}
.card:nth-of-type(2){animation-delay:.05s}.card:nth-of-type(3){animation-delay:.1s}.card:nth-of-type(4){animation-delay:.15s}.card:nth-of-type(5){animation-delay:.2s}
@keyframes up{from{opacity:0;transform:translateY(14px)}to{opacity:1;transform:none}}
@keyframes grow{from{width:0}}
@keyframes draw{from{stroke-dashoffset:2000}to{stroke-dashoffset:0}}
@keyframes pulse{0%,100%{box-shadow:0 0 0 0 #f8717166}50%{box-shadow:0 0 0 10px #f8717100}}
.banner{position:relative;overflow:hidden;padding-left:28px}.banner:before{content:"";position:absolute;left:0;top:0;bottom:0;width:5px;background:var(--red)}
.banner.ok:before{background:var(--grn)}.banner.warn:before{background:var(--org)}
.hero{display:flex;gap:18px;align-items:flex-start}
.hero .ic{flex:none;width:52px;height:52px;border-radius:14px;display:grid;place-items:center;background:#f871711f;color:var(--red);animation:pulse 2.4s infinite}
.hero.ok .ic{background:#34d3991f;color:var(--grn);animation:none}
.badge{display:inline-block;padding:3px 11px;border-radius:99px;font-size:12px;font-weight:700;margin-right:6px;letter-spacing:.2px}
.b-red{background:#f8717122;color:var(--red)}.b-org{background:#fbbf2422;color:var(--org)}.b-grn{background:#34d39922;color:var(--grn)}.b-blu{background:#60a5fa22;color:var(--blu)}
ul{padding-left:20px;margin:6px 0}li{margin:5px 0}
.facts li::marker{color:var(--acc)}
.cause{border-top:1px solid var(--line);padding-top:16px;margin-top:16px}.cause:first-of-type{border-top:0;margin-top:0;padding-top:0}
.cause h3{display:flex;align-items:center;gap:10px;flex-wrap:wrap}
.meter{height:6px;border-radius:9px;background:#ffffff10;margin:8px 0 10px;overflow:hidden}
.meter i{display:block;height:100%;border-radius:9px;background:linear-gradient(90deg,var(--acc),var(--acc2));animation:grow 1s cubic-bezier(.2,.8,.2,1) both}
.meter.hi i{background:linear-gradient(90deg,#fb923c,var(--red))}.meter.mid i{background:linear-gradient(90deg,var(--org),#fb923c)}
.why{color:var(--mut);margin:4px 0 8px}
ol.fix{list-style:none;padding:0;counter-reset:s}ol.fix li{counter-increment:s;margin:8px 0}
ol.fix label{display:flex;gap:12px;align-items:flex-start;cursor:pointer;padding:10px 12px;border-radius:12px;background:#ffffff06;border:1px solid transparent;transition:.2s}
ol.fix label:hover{border-color:var(--line);background:#ffffff0b}
ol.fix input{appearance:none;flex:none;width:20px;height:20px;margin-top:2px;border-radius:6px;border:2px solid var(--faint);display:grid;place-items:center;transition:.2s;cursor:pointer}
ol.fix input:checked{background:var(--grn);border-color:var(--grn)}
ol.fix input:checked:after{content:"";width:6px;height:10px;border:solid #0d1017;border-width:0 2.5px 2.5px 0;transform:rotate(45deg) translate(-1px,-1px)}
ol.fix input:checked+span{color:var(--faint);text-decoration:line-through}
ol.fix span:before{content:counter(s)". ";color:var(--acc);font-weight:700}
table{width:100%;border-collapse:collapse;font-size:13px}th,td{text-align:left;padding:8px 10px;border-bottom:1px solid var(--line);vertical-align:top}
th{color:var(--mut);font-weight:600;font-size:12px;text-transform:uppercase;letter-spacing:.5px}tr:hover td{background:#ffffff05}
td.num{text-align:right;font-variant-numeric:tabular-nums}
code{background:#2ac9aa1f;color:#92c0ff;padding:2px 7px;border-radius:6px;font-family:"Cascadia Code",Consolas,monospace;font-size:13px}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(210px,1fr));gap:14px}
.stat{background:linear-gradient(180deg,var(--card2),var(--card));border:1px solid var(--line);border-radius:var(--r);padding:18px 20px;animation:up .5s cubic-bezier(.2,.8,.2,1) both}
.stat .v{font-size:30px;font-weight:800;letter-spacing:-.5px}.stat .l{color:var(--mut);font-size:13px}
.chart svg{width:100%;height:140px;display:block;overflow:visible}.chart polyline{stroke-dasharray:2000;animation:draw 1.6s ease-out both}
.legend{font-size:13px;color:var(--mut);margin-top:8px;display:flex;flex-wrap:wrap;gap:6px 16px}.legend b{font-size:15px}
.foot{color:var(--faint);font-size:13px;margin-top:40px;text-align:center}
@media (prefers-reduced-motion:reduce){*{animation:none!important;transition:none!important}}
@media print{body{background:#fff;color:#000}.top{display:none}.card,.stat{box-shadow:none;background:#fff;border-color:#ccc;animation:none}.why,.sub{color:#444}}
"#;

const LOGO: &str = r##"<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12.5H7L9.5 6L14 19L16.5 12.5H21.5"/></svg>"##;

const FAVICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'%3E%3Cdefs%3E%3ClinearGradient id='g' x1='0' y1='0' x2='1' y2='1'%3E%3Cstop offset='0' stop-color='%232ac9aa'/%3E%3Cstop offset='1' stop-color='%2359e9c8'/%3E%3C/linearGradient%3E%3C/defs%3E%3Crect width='24' height='24' rx='6' fill='url(%23g)'/%3E%3Cpath d='M3 12.5h4l2.5-6.5 4.5 13 2.5-6.5H21' fill='none' stroke='white' stroke-width='2.2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E";

pub const ICON_ALERT: &str = r#"<svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3.5l9.5 16.5h-19z"/><path d="M12 9.5v4.5"/><circle cx="12" cy="17" r=".6" fill="currentColor"/></svg>"#;
pub const ICON_OK: &str = r#"<svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2.5l7.5 3v5.5c0 5-3.5 8.5-7.5 10.5C8 19.5 4.5 16 4.5 11V5.5z"/><path d="M8.5 12l2.5 2.5 4.5-5"/></svg>"#;

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"dark\"><title>{}</title><link rel=\"icon\" href=\"{FAVICON}\"><style>{}</style></head><body><div class=\"top\"><div class=\"in\"><div class=\"logo\">{LOGO}</div><div class=\"brand\"><b>PC Protector</b><span>System monitor · v{}</span></div><div class=\"when\">{}</div></div></div><main>{}<p class=\"foot\">Generated by PC Protector {} · {}</p></main></body></html>",
        esc(title),
        CSS,
        env!("CARGO_PKG_VERSION"),
        Local::now().format("%Y-%m-%d, %H:%M"),
        body,
        env!("CARGO_PKG_VERSION"),
        Local::now().format("%Y-%m-%d %H:%M:%S")
    )
}

fn save(prefix: &str, html: &str) -> std::io::Result<PathBuf> {
    let p = reports_dir().join(format!(
        "{}-{}.html",
        prefix,
        Local::now().format("%Y-%m-%d_%H-%M-%S")
    ));
    std::fs::write(&p, html)?;
    Ok(p)
}

fn kind_badge(k: &CrashKind) -> String {
    let (cls, txt) = match k {
        CrashKind::PowerLoss => ("b-red", "Unexpected shutdown"),
        CrashKind::PowerButton => ("b-org", "Forced shutdown"),
        CrashKind::Bsod(_) => ("b-blu", "Blue screen"),
    };
    format!("<span class=\"badge {cls}\">{txt}</span>")
}

fn sev_badge(s: Sev) -> &'static str {
    match s {
        Sev::Crit => "critical",
        Sev::Warn => "warning",
        Sev::Info => "<span class=\"badge b-blu\">info</span>",
    }
}

// Charts

type Series<'a> = (&'a str, &'a str, Vec<Option<f32>>, &'a str);

fn chart(title: &str, max: f32, series: &[Series]) -> String {
    let n = series.iter().map(|s| s.2.len()).max().unwrap_or(0);
    if n < 2 || series.iter().all(|s| s.2.iter().all(|v| v.is_none())) {
        return String::new();
    }
    static CHART_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let uid = CHART_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (w, h) = (600.0f32, 110.0f32);
    let mut svg = format!("<svg viewBox=\"0 0 {w} {h}\" preserveAspectRatio=\"none\"><defs>");
    for (i, (_, color, _, _)) in series.iter().enumerate() {
        let _ = write!(
            svg,
            "<linearGradient id=\"g{uid}_{i}\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"{color}\" stop-opacity=\".35\"/><stop offset=\"1\" stop-color=\"{color}\" stop-opacity=\"0\"/></linearGradient>"
        );
    }
    svg.push_str("</defs>");
    for g in [0.25f32, 0.5, 0.75] {
        let y = h - g * h;
        let _ = write!(svg, "<line x1=\"0\" x2=\"{w}\" y1=\"{y}\" y2=\"{y}\" stroke=\"#252c3c\" stroke-width=\"1\" stroke-dasharray=\"4 6\" vector-effect=\"non-scaling-stroke\"/>");
    }
    let mut legend = String::new();
    for (si, (label, color, vals, unit)) in series.iter().enumerate() {
        let mut segments: Vec<Vec<(f32, f32)>> = vec![Vec::new()];
        for (i, v) in vals.iter().enumerate() {
            match v {
                Some(v) => {
                    let x = i as f32 * w / (n - 1) as f32;
                    let y = h - (v / max).clamp(0.0, 1.0) * (h - 4.0) - 2.0;
                    segments.last_mut().unwrap().push((x, y));
                }
                None => {
                    if !segments.last().unwrap().is_empty() {
                        segments.push(Vec::new());
                    }
                }
            }
        }
        for seg in segments.iter().filter(|s| s.len() > 1) {
            let pts: String = seg.iter().map(|(x, y)| format!("{x:.1},{y:.1} ")).collect();
            let (x0, x1) = (seg[0].0, seg[seg.len() - 1].0);
            let _ = write!(
                svg,
                "<polygon fill=\"url(#g{uid}_{si})\" points=\"{x0:.1},{h} {pts}{x1:.1},{h}\"/>"
            );
            let _ = write!(svg, "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2.2\" stroke-linejoin=\"round\" vector-effect=\"non-scaling-stroke\" points=\"{pts}\"/>");
        }
        let last = vals.iter().rev().flatten().next();
        let peak = vals
            .iter()
            .flatten()
            .fold(None, |a: Option<f32>, v| Some(a.map_or(*v, |a| a.max(*v))));
        if let (Some(l), Some(p)) = (last, peak) {
            let _ = write!(legend, "<span><b style=\"color:{color}\">●</b> {} – latest {l:.0}{unit}, peak {p:.0}{unit}</span>", esc(label));
        }
    }
    svg.push_str("</svg>");
    format!(
        "<div class=\"card chart\"><h3>{}</h3>{svg}<div class=\"legend\">{legend}</div></div>",
        esc(title)
    )
}

fn charts(samples: &[&Sample]) -> String {
    let cpu: Vec<Option<f32>> = samples.iter().map(|s| Some(s.cpu_pct)).collect();
    let ram: Vec<Option<f32>> = samples.iter().map(|s| Some(s.ram_pct())).collect();
    let gpu_u: Vec<Option<f32>> = samples
        .iter()
        .map(|s| s.gpu.as_ref().and_then(|g| g.util_pct))
        .collect();
    let gpu_t: Vec<Option<f32>> = samples
        .iter()
        .map(|s| s.gpu.as_ref().and_then(|g| g.temp_c))
        .collect();
    let cpu_t: Vec<Option<f32>> = samples.iter().map(|s| s.cpu_temp_c).collect();
    let gpu_p: Vec<Option<f32>> = samples
        .iter()
        .map(|s| {
            s.gpu
                .as_ref()
                .and_then(|g| g.power_ratio())
                .map(|r| r * 100.0)
        })
        .collect();
    let span = match (samples.first(), samples.last()) {
        (Some(a), Some(b)) => format!(" ({} – {})", fmt_hms(a.t), fmt_hms(b.t)),
        _ => String::new(),
    };
    let mut out = String::new();
    out.push_str(&chart(
        &format!("Utilization [%]{span}"),
        100.0,
        &[
            ("CPU", "#60a5fa", cpu, "%"),
            ("RAM", "#a78bfa", ram, "%"),
            ("GPU", "#34d399", gpu_u, "%"),
        ],
    ));
    out.push_str(&chart(
        &format!("Temperature [°C]{span}"),
        105.0,
        &[
            ("GPU", "#fbbf24", gpu_t, " °C"),
            ("ACPI sensor", "#f87171", cpu_t, " °C"),
        ],
    ));
    out.push_str(&chart(
        &format!("GPU power [% of limit]{span}"),
        110.0,
        &[("GPU", "#f472b6", gpu_p, "%")],
    ));
    out
}

fn samples_table(samples: &[&Sample], limit: usize) -> String {
    let mut t = String::from("<table><tr><th>Time</th><th>CPU</th><th>RAM</th><th>GPU °C</th><th>GPU W</th><th>GPU %</th><th>Top process by CPU</th></tr>");
    for s in samples.iter().rev().take(limit) {
        let g = s.gpu.as_ref();
        let o = |v: Option<f32>| v.map_or("–".to_string(), |v| format!("{v:.0}"));
        let top = s.top_cpu.first().map_or(String::new(), |p| {
            format!("{} ({:.0}%)", esc(&p.name), p.cpu_pct)
        });
        let _ = write!(
            t,
            "<tr><td>{}</td><td class=num>{:.0}%</td><td class=num>{:.0}%</td><td class=num>{}</td><td class=num>{}</td><td class=num>{}</td><td>{}</td></tr>",
            fmt_hms(s.t),
            s.cpu_pct,
            s.ram_pct(),
            o(g.and_then(|g| g.temp_c)),
            o(g.and_then(|g| g.power_w)),
            o(g.and_then(|g| g.util_pct)),
            top
        );
    }
    t.push_str("</table>");
    t
}

fn events_table(evs: &[SysEvent]) -> String {
    if evs.is_empty() {
        return "No hardware warnings in the Windows log for this period.".into();
    }
    let mut t = String::from(
        "<table><tr><th>Time</th><th>Severity</th><th>Description</th><th>Source</th></tr>",
    );
    for e in evs.iter().rev().take(40) {
        if let Some(i) = diagnose::hw_event_info(e) {
            let _ = write!(
                t,
                "<tr><td>{}</td><td>{}</td><td>{}<div class=why>{}</div></td><td>{} / {}</td></tr>",
                fmt_time(e.time),
                sev_badge(i.sev),
                esc(i.text),
                esc(&e.data_summary()),
                esc(e.provider_short()),
                e.id
            );
        }
    }
    t.push_str("</table>");
    t
}

fn analysis_html(a: &Analysis) -> String {
    let mut h = String::new();
    let _ = write!(h, "<p>{}</p>", esc(&a.explanation));
    h.push_str("<h3>What we know</h3><ul class=\"facts\">");
    for f in &a.facts {
        let _ = write!(h, "<li>{}</li>", esc(f));
    }
    h.push_str("</ul></div><h2>Possible causes and next steps</h2><div class=\"card\"><p class=\"why\">Start at the top and check off each step as you go.</p>");
    for c in &a.causes {
        let (cls, meter) = match c.likelihood() {
            "high" => ("b-red", "hi"),
            "medium" => ("b-org", "mid"),
            _ => ("b-blu", ""),
        };
        let _ = write!(
            h,
            "<div class=\"cause\"><h3>{}<span class=\"badge {cls}\">{} likelihood</span></h3><div class=\"meter {meter}\"><i style=\"width:{}%\"></i></div>",
            esc(&c.title),
            c.likelihood(),
            c.score.clamp(5, 100)
        );
        if !c.why.is_empty() {
            let _ = write!(h, "<p class=\"why\">{}</p>", esc(&c.why));
        }
        h.push_str("<ol class=\"fix\">");
        for f in &c.fixes {
            let _ = write!(
                h,
                "<li><label><input type=\"checkbox\"><span>{}</span></label></li>",
                rich(f)
            );
        }
        h.push_str("</ol></div>");
    }
    h
}

pub fn incident_report(s: &crate::state::IncidentSummary) -> std::io::Result<PathBuf> {
    let mut b = format!(
        r#"<h1>{}</h1><div class="sub">{} · {} · Kernel-Power 41 · Record {}</div><div class="card">"#,
        esc(&s.title),
        if s.restart_only { "Restart" } else { "Event" },
        fmt_time(s.when),
        s.id
    );
    if let Some(a) = &s.analysis {
        b.push_str(&analysis_html(a));
    } else {
        let _ = write!(b, "<pre>{}</pre>", esc(&s.details));
    }
    b.push_str("</div>");
    if let Some(reading) = &s.reading {
        b.push_str("<h2>Last recorded sample</h2>");
        b.push_str(&samples_table(&[reading], 1));
    }
    save(&format!("incident-{}", s.id), &page("Incident report", &b))
}

// Crash report

pub fn crash_report(items: &[(Incident, Analysis, Option<Heartbeat>)]) -> std::io::Result<PathBuf> {
    let mut b = String::new();
    let newest = items.last();
    let _ = write!(
        b,
        "<h1>Crash report</h1><div class=\"sub\">PC Protector detected {} unexpected Windows shutdown{}.</div>",
        items.len(),
        if items.len() == 1 { "" } else { "s" }
    );
    for (inc, a, hb) in items.iter().rev() {
        let is_newest = newest.map_or(false, |n| n.0.record_id == inc.record_id);
        let when = inc.crash_time.unwrap_or(inc.boot_time);
        let _ = write!(
            b,
            "<div class=\"card banner\"><div class=\"hero\"><div class=\"ic\">{ICON_ALERT}</div><div>{}<h2 style=\"margin:8px 0 2px\">{}</h2><div class=\"sub\" style=\"margin:0 0 8px\">{} {}</div></div></div>",
            kind_badge(&inc.kind),
            esc(&a.headline),
            if inc.crash_time.is_some() { "Crash time" } else { "Restart time" },
            fmt_time(when)
        );
        b.push_str(&analysis_html(a));
        b.push_str("</div>");

        if let Some(hb) = hb {
            let samples: Vec<&Sample> = hb.samples.iter().collect();
            if !samples.is_empty() {
                b.push_str("<h2>System activity before shutdown</h2>");
                b.push_str(&charts(&samples));
                b.push_str("<div class=\"card\"><h3>Last readings, newest first</h3>");
                b.push_str(&samples_table(&samples, 24));
                b.push_str("</div>");
            }
        }
        if is_newest || !inc.related.is_empty() {
            b.push_str("<h2>Windows hardware events in the two hours before the crash</h2><div class=\"card\">");
            b.push_str(&events_table(&inc.related));
            b.push_str("</div>");
        }
    }
    save("crash", &page("PC Protector – Crash report", &b))
}

// Crash history

pub fn history_report(
    events: &[SysEvent],
    incidents: &[Incident],
    days: u32,
) -> std::io::Result<PathBuf> {
    let mut b = String::new();
    let _ = write!(b, "<h1>Crash history – last {days} days</h1><div class=\"sub\">Based on the Windows System event log.</div>");

    let n_loss = incidents
        .iter()
        .filter(|i| i.kind == CrashKind::PowerLoss)
        .count();
    let n_btn = incidents
        .iter()
        .filter(|i| i.kind == CrashKind::PowerButton)
        .count();
    let n_bsod = incidents
        .iter()
        .filter(|i| matches!(i.kind, CrashKind::Bsod(_)))
        .count();
    let hw: Vec<&SysEvent> = events
        .iter()
        .filter(|e| diagnose::hw_event_info(e).is_some())
        .collect();

    let _ = write!(
        b,
        "<div class=\"grid\"><div class=\"stat\"><div class=\"v\">{}</div><div class=\"l\">Total incidents</div></div><div class=\"stat\"><div class=\"v\" style=\"color:var(--red)\">{n_loss}</div><div class=\"l\">Unexpected shutdowns</div></div><div class=\"stat\"><div class=\"v\" style=\"color:var(--org)\">{n_btn}</div><div class=\"l\">Forced shutdowns</div></div><div class=\"stat\"><div class=\"v\" style=\"color:var(--blu)\">{n_bsod}</div><div class=\"l\">Blue screens</div></div></div>",
        incidents.len()
    );

    if incidents.is_empty() {
        let _ = write!(
            b,
            "<div class=\"card banner ok\"><div class=\"hero ok\"><div class=\"ic\">{ICON_OK}</div><div><h3>No unexpected shutdowns</h3><p class=\"why\">No crash events were found for this period.</p></div></div></div>"
        );
    } else {
        b.push_str("<h2>Incidents</h2><div class=\"card\"><table><tr><th>Time</th><th>Type</th><th>Details</th></tr>");
        for i in incidents.iter().rev() {
            let when = i.crash_time.unwrap_or(i.boot_time);
            let det = match &i.kind {
                CrashKind::Bsod(c) => format!("Stop code 0x{c:X} {}", diagnose::bugcheck_name(*c)),
                CrashKind::PowerLoss => "No stop code recorded".into(),
                CrashKind::PowerButton => "Power button held down".into(),
            };
            let extra = if i.related.is_empty() {
                String::new()
            } else {
                format!(
                    " · Hardware warnings before the crash · {}",
                    i.related.len()
                )
            };
            let _ = write!(
                b,
                "<tr><td>{}</td><td>{}</td><td>{}{}</td></tr>",
                fmt_time(when),
                kind_badge(&i.kind),
                esc(&det),
                esc(&extra)
            );
        }
        b.push_str("</table></div>");

        // Analyze the latest occurrence of the most frequent crash type.
        let mut kinds: Vec<(String, usize, &Incident)> = Vec::new();
        for i in incidents {
            let k = format!("{:?}", i.kind);
            match kinds.iter_mut().find(|x| x.0 == k) {
                Some(x) => {
                    x.1 += 1;
                    x.2 = i;
                }
                None => kinds.push((k, 1, i)),
            }
        }
        kinds.sort_by(|a, b| b.1.cmp(&a.1));
        for (_, count, inc) in kinds.iter().take(2) {
            let a = diagnose::analyze(inc, None);
            let _ = write!(
                b,
                "<h2>Diagnosis · {} ({}×)</h2><div class=\"card banner\">{}",
                esc(&a.headline),
                count,
                kind_badge(&inc.kind)
            );
            b.push_str(&analysis_html(&a));
            b.push_str("</div>");
        }
        if n_loss >= 2 {
            b.push_str("<div class=\"card banner warn\"><h3>Repeated unexpected shutdowns</h3><p>A pattern of shutdowns without stop codes can indicate power or temperature issues. Keep PC Protector running to capture system activity before the next shutdown.</p></div>");
        }
    }

    b.push_str("<h2>Hardware warnings in the Windows log</h2><div class=\"card\">");
    let owned: Vec<SysEvent> = hw.into_iter().cloned().collect();
    b.push_str(&events_table(&owned));
    b.push_str("</div>");

    save("history", &page("PC Protector – Crash history", &b))
}

// System status

pub fn status_report(hb: &Heartbeat) -> std::io::Result<PathBuf> {
    let mut b = String::new();
    let _ = write!(
        b,
        "<h1>System status</h1><div class=\"sub\">Monitoring since {} · {} readings</div>",
        fmt_time(hb.session_start),
        hb.samples.len()
    );
    let Some(s) = hb.last() else {
        b.push_str("<div class=\"card\">Waiting for the first reading…</div>");
        return save("status", &page("PC Protector – Status", &b));
    };

    b.push_str("<div class=\"grid\">");
    let stat = |b: &mut String, v: String, l: &str| {
        let _ = write!(
            b,
            "<div class=\"stat\"><div class=\"v\">{}</div><div class=\"l\">{}</div></div>",
            esc(&v),
            esc(l)
        );
    };
    stat(&mut b, format!("{:.0}%", s.cpu_pct), "CPU");
    stat(
        &mut b,
        format!("{:.0}%", s.ram_pct()),
        &format!(
            "RAM ({:.1} of {:.1} GB)",
            s.ram_used_mb as f64 / 1024.0,
            s.ram_total_mb as f64 / 1024.0
        ),
    );
    if let Some(g) = &s.gpu {
        if let Some(t) = g.temp_c {
            stat(
                &mut b,
                format!("{t:.0} °C"),
                &format!("{} – temperature", g.name),
            );
        }
        if let (Some(p), Some(l)) = (g.power_w, g.power_limit_w) {
            stat(
                &mut b,
                format!("{p:.0} W"),
                &format!("GPU power ({l:.0} W limit)"),
            );
        }
        if let (Some(u), Some(t)) = (g.mem_used_mb, g.mem_total_mb) {
            stat(
                &mut b,
                format!("{:.1} GB", u / 1024.0),
                &format!("GPU memory of {:.1} GB", t / 1024.0),
            );
        }
    }
    if let Some(t) = s.cpu_temp_c {
        stat(&mut b, format!("{t:.0} °C"), "ACPI sensor");
    }
    if let Some(p) = s.battery_pct {
        stat(
            &mut b,
            format!("{p}%"),
            if s.on_battery == Some(true) {
                "Battery (discharging)"
            } else {
                "Battery (plugged in)"
            },
        );
    }
    b.push_str("</div>");

    let samples: Vec<&Sample> = hb.samples.iter().collect();
    b.push_str(&charts(&samples));

    b.push_str("<h2>Applications</h2><div class=\"grid\" style=\"grid-template-columns:1fr 1fr\">");
    b.push_str("<div class=\"card\"><h3>Highest RAM usage</h3><table><tr><th>Application</th><th>RAM</th></tr>");
    for p in &s.top_ram {
        let cnt = if p.count > 1 {
            format!(" ×{}", p.count)
        } else {
            String::new()
        };
        let _ = write!(
            b,
            "<tr><td>{}{}</td><td class=num>{} MB</td></tr>",
            esc(&p.name),
            cnt,
            p.ram_mb
        );
    }
    b.push_str("</table></div><div class=\"card\"><h3>Highest CPU usage</h3><table><tr><th>Application</th><th>CPU</th></tr>");
    for p in &s.top_cpu {
        let cnt = if p.count > 1 {
            format!(" ×{}", p.count)
        } else {
            String::new()
        };
        let _ = write!(
            b,
            "<tr><td>{}{}</td><td class=num>{:.1}%</td></tr>",
            esc(&p.name),
            cnt,
            p.cpu_pct
        );
    }
    b.push_str("</table></div></div>");

    b.push_str("<h2>Session warnings</h2><div class=\"card\">");
    if hb.warnings.is_empty() {
        b.push_str("<p class=\"why\">No warnings in this session.</p>");
    } else {
        b.push_str("<table><tr><th>Time</th><th>Warning</th></tr>");
        for w in hb.warnings.iter().rev() {
            let _ = write!(
                b,
                "<tr><td>{}</td><td>{}</td></tr>",
                fmt_time(w.t),
                esc(&w.text)
            );
        }
        b.push_str("</table>");
    }
    b.push_str("</div>");

    b.push_str("<h2>Recent readings</h2><div class=\"card\">");
    b.push_str(&samples_table(&samples, 30));
    b.push_str("</div>");

    save("status", &page("PC Protector – System status", &b))
}
