//! An interactive month of Windows events, with one diagnosis in focus.
use super::*;
use crate::{diagnose::CrashKind, state::IncidentSummary};
use chrono::{Local, NaiveDate};

#[derive(Default)]
pub(super) struct Timeline {
    events: Vec<IncidentSummary>,
    index: usize,
    cause: usize,
    hovered: Option<usize>,
    changed: Option<Instant>,
    loaded: bool,
}

impl Timeline {
    pub(super) fn animating(&self) -> bool {
        self.changed.is_some_and(|t| t.elapsed() < PAGE_MOTION)
    }
    fn select(&mut self, index: usize) {
        self.index = index;
        self.cause = 0;
        self.changed = Some(Instant::now());
    }
    fn causes(&self) -> usize {
        self.events
            .get(self.index)
            .and_then(|e| e.analysis.as_ref())
            .map_or(0, |a| a.causes.len())
    }
    fn bin(s: &IncidentSummary, today: NaiveDate) -> Option<usize> {
        let days = today
            .signed_duration_since(s.when.with_timezone(&Local).date_naive())
            .num_days();
        (0..30).contains(&days).then_some((29 - days) as usize)
    }
}

struct Layout {
    x: i32,
    r: i32,
    mid: i32,
    b: i32,
}
impl Layout {
    fn new(v: &View, client: RECT) -> Self {
        let (x, r) = v.content(client);
        Self {
            x,
            r,
            mid: x + (r - x) * 37 / 100,
            b: (client.bottom * 96 / v.dpi as i32 - 63).min(798),
        }
    }
    fn slot(&self, i: usize) -> RECT {
        let at = |n: usize| self.x + 18 + (self.r - self.x - 36) * n as i32 / 30;
        rect(at(i), 184, at(i + 1), 254)
    }
}

impl View {
    pub fn selected_incident(&self) -> Option<&IncidentSummary> {
        self.incidents.events.get(self.incidents.index)
    }
    pub fn set_incidents(&mut self, events: Vec<IncidentSummary>) {
        let index = self
            .selected_incident()
            .and_then(|old| {
                events
                    .iter()
                    .position(|e| e.id == old.id && e.when == old.when)
            })
            .unwrap_or(0);
        self.incidents.events = events;
        self.incidents.loaded = true;
        self.incidents.hovered = None;
        self.incidents.select(index);
    }
    pub fn change_incident(&mut self, b: Button) {
        if !self.incident_enabled(b) {
            return;
        }
        let t = &mut self.incidents;
        match b {
            Newer => t.select(t.index - 1),
            Older => t.select(t.index + 1),
            NextCause => {
                t.cause = (t.cause + 1) % t.causes();
                t.changed = Some(Instant::now());
            }
            _ => {}
        }
    }
    pub(super) fn incident_enabled(&self, b: Button) -> bool {
        let t = &self.incidents;
        match b {
            Newer => t.index > 0,
            Older => t.index + 1 < t.events.len(),
            NextCause => t.causes() > 1,
            IncidentReport => self.selected_incident().is_some(),
            _ => true,
        }
    }
    pub(super) fn incident_button(&self, client: RECT, b: Button) -> Option<RECT> {
        let Layout {
            x,
            r,
            mid,
            b: bottom,
        } = Layout::new(self, client);
        let y = bottom - 53;
        match b {
            Back => Some(rect(r - 358, 90, r - 266, 126)),
            RefreshHistory => Some(rect(r - 256, 90, r - 148, 126)),
            ExportHistory => Some(rect(r - 138, 90, r, 126)),
            _ if self.selected_incident().is_none() => None,
            Newer => Some(rect(x + 20, y, x + 105, y + 34)),
            Older => Some(rect(mid - 112, y, mid - 27, y + 34)),
            NextCause if self.incidents.causes() > 1 => Some(rect(mid + 28, y, mid + 152, y + 34)),
            IncidentReport => Some(rect(r - 146, y, r - 20, y + 34)),
            _ => None,
        }
    }
    pub fn incident_pointer(&mut self, client: RECT, pos: Option<(i32, i32)>, click: bool) -> bool {
        let l = Layout::new(self, client);
        let t = &mut self.incidents;
        let old = t.hovered;
        let today = Local::now().date_naive();
        let slot = pos.and_then(|(x, y)| {
            (0..30).find(|&i| {
                let a = scale_rect(l.slot(i), self.dpi);
                x >= a.left && x < a.right && y >= a.top && y < a.bottom
            })
        });
        t.hovered = slot.filter(|&i| t.events.iter().any(|e| Timeline::bin(e, today) == Some(i)));
        if click {
            if let Some(i) = t.hovered {
                // Repeated clicks cycle through all events on the same local date.
                let next = (t.index + 1..t.events.len())
                    .chain(0..=t.index)
                    .find(|&n| Timeline::bin(&t.events[n], today) == Some(i));
                if let Some(n) = next {
                    t.select(n);
                    return true;
                }
            }
        }
        t.hovered != old
    }

    pub(super) fn incident_cards(&self, canvas: &Canvas, client: RECT) {
        let l = Layout::new(self, client);
        let Layout { x, r, mid, b } = l;
        let t = &self.incidents;
        let event = self.selected_incident();
        let c = canvas.appear(self.progress(1));
        let today = Local::now().date_naive();
        let selected = event.and_then(|e| Timeline::bin(e, today));
        let mut counts = [0usize; 30];
        for e in &t.events {
            if let Some(d) = Timeline::bin(e, today) {
                counts[d] += 1;
            }
        }
        let total = counts.iter().sum::<usize>();
        let max = counts.iter().copied().max().unwrap_or(1).max(1);
        c.card(rect(x, 148, r, 261));
        c.icon(Icon::Calendar, x + 20, 164, 18, MINT);
        c.text(
            rect(x + 49, 156, r - 210, 187),
            "Last 30 days",
            15,
            600,
            INK,
        );
        let from = today - chrono::Duration::days(29);
        c.text(
            rect(x + 170, 156, r - 228, 187),
            &format!("{}  –  {}", from.format("%d %b"), today.format("%d %b")),
            13,
            400,
            MUTED,
        );
        let counter = if let Some(i) = t.hovered {
            let date = today - chrono::Duration::days(29 - i as i64);
            format!(
                "{} · {} {}",
                date.format("%d %b"),
                counts[i],
                if counts[i] == 1 { "event" } else { "events" }
            )
        } else {
            format!("{total} {}", if total == 1 { "event" } else { "events" })
        };
        c.label(
            rect(r - 225, 156, r - 21, 187),
            &counter,
            13,
            600,
            if total > 0 { ORANGE } else { MUTED },
            DT_RIGHT,
        );
        for (i, &n) in counts.iter().enumerate() {
            let slot = l.slot(i);
            let d = today - chrono::Duration::days(29 - i as i64);
            let on = selected == Some(i);
            let hover = t.hovered == Some(i);
            let tone = if on {
                MINT
            } else if hover {
                INK
            } else if n > 0 {
                ORANGE
            } else {
                BORDER
            };
            let h = if n == 0 {
                5
            } else {
                10 + ((24 * n / max) as f32 * self.progress(2)) as i32
            };
            if n > 0 {
                c.boxed(
                    rect(slot.left + 4, 189, slot.right - 4, 229),
                    6,
                    blend(CARD, tone, 0.12),
                    None,
                );
            }
            c.boxed(
                rect(slot.left + 4, 229 - h, slot.right - 4, 229),
                4,
                tone,
                None,
            );
            c.label(
                rect(slot.left, 230, slot.right, 253),
                &d.format("%d").to_string(),
                11,
                if on || n > 0 { 600 } else { 400 },
                if n > 0 { tone } else { FAINT },
                DT_CENTER,
            );
        }
        let Some(e) = event else {
            let c = canvas.appear(self.progress(2));
            c.card(rect(x, 275, r, b));
            let (cx, y) = ((r + x) / 2, (b + 275) / 2);
            let (icon, tone, label, hint) = if self.busy {
                (
                    Icon::Clock,
                    BLUE,
                    "Checking the event log",
                    "Reading the last 30 days of Windows events.",
                )
            } else if self.error || !t.loaded {
                (
                    Icon::Warning,
                    ORANGE,
                    "History unavailable",
                    "Choose Refresh to try reading the Windows event log again.",
                )
            } else {
                (
                    Icon::Shield,
                    MINT,
                    "No recorded crashes",
                    "Windows logged no unexpected shutdowns in this period.",
                )
            };
            c.boxed(
                rect(cx - 32, y - 76, cx + 32, y - 12),
                22,
                blend(CARD, tone, 0.12),
                None,
            );
            c.icon(icon, cx - 17, y - 61, 34, tone);
            c.label(rect(x, y, r, y + 35), label, 23, 600, INK, DT_CENTER);
            c.label(rect(x, y + 39, r, y + 68), hint, 14, 400, MUTED, DT_CENTER);
            return;
        };
        let p = if self.motion_enabled {
            t.changed.map_or(1., |start| eased(start, PAGE_MOTION))
        } else {
            1.
        };
        let c = canvas.appear(self.progress(2).min(0.65 + 0.35 * p));
        let (tone, icon, title, code) = match e.kind {
            Some(CrashKind::Bsod(code)) => {
                (BLUE, Icon::Screen, "Blue screen", format!("0x{code:X}"))
            }
            Some(CrashKind::PowerButton) => {
                (ORANGE, Icon::Zap, "Forced shutdown", "Button held".into())
            }
            Some(CrashKind::PowerLoss) => (
                RED,
                Icon::Warning,
                "Unexpected shutdown",
                "None recorded".into(),
            ),
            None => (VIOLET, Icon::Clock, "Saved incident", "Unavailable".into()),
        };
        c.gradient(rect(x, 275, mid - 7, b), 16, blend(CARD, tone, 0.11), CARD);
        c.outline(rect(x, 275, mid - 7, b), 16, blend(BORDER, tone, 0.27));
        c.boxed(
            rect(x + 20, 295, x + 60, 335),
            13,
            blend(CARD, tone, 0.16),
            None,
        );
        c.icon(icon, x + 29, 304, 22, tone);
        c.text(
            rect(x + 72, 295, mid - 18, 335),
            "Kernel-Power 41",
            14,
            600,
            tone,
        );
        c.text(rect(x + 20, 344, mid - 15, 377), title, 22, 600, INK);
        let when = e.when.with_timezone(&Local).format("%d %b %Y  ·  %H:%M:%S");
        c.text(
            rect(x + 20, 377, mid - 19, 403),
            &format!(
                "{}  {when}",
                if e.restart_only { "Restart" } else { "Event" }
            ),
            13,
            400,
            MUTED,
        );
        let step = ((b - 475) / 3).clamp(34, 74);
        for (i, (key, val)) in [
            (
                if matches!(e.kind, Some(CrashKind::PowerButton)) {
                    "Power button"
                } else {
                    "Stop code"
                },
                code,
            ),
            ("WHEA events", e.hardware_events.to_string()),
            ("Record ID", e.id.to_string()),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 412 + i as i32 * step;
            c.boxed(
                rect(x + 20, y, mid - 27, y + 1),
                0,
                blend(BORDER, tone, 0.07),
                None,
            );
            c.text(rect(x + 20, y, x + 136, y + step), key, 13, 400, MUTED);
            c.label(
                rect(x + 137, y, mid - 27, y + step),
                &val,
                13,
                600,
                INK,
                DT_RIGHT,
            );
        }
        c.label(
            rect(x + 106, b - 53, mid - 113, b - 19),
            &format!("{} / {}", t.index + 1, t.events.len()),
            13,
            600,
            MUTED,
            DT_CENTER,
        );
        let a = mid + 7;
        let end = if b < 650 { 382 } else { 406 };
        let c = canvas.appear(self.progress(3).min(0.5 + 0.5 * p));
        c.card(rect(a, 275, r, end));
        c.icon(Icon::Pulse, a + 20, 291, 18, MINT);
        c.text(
            rect(a + 48, 283, r - 158, 317),
            "Last reading",
            15,
            600,
            INK,
        );
        if let Some(s) = &e.reading {
            c.label(
                rect(r - 155, 283, r - 20, 317),
                &s.t.with_timezone(&Local).format("%H:%M:%S").to_string(),
                12,
                400,
                MUTED,
                DT_RIGHT,
            );
            let span = (r - a - 24) / 3;
            let gpu = s.gpu.as_ref().and_then(|g| g.temp_c);
            for (i, (key, n, unit, col)) in [
                ("CPU", Some(s.cpu_pct), "%", MINT),
                (
                    "RAM",
                    (s.ram_total_mb > 0).then(|| s.ram_pct()),
                    "%",
                    VIOLET,
                ),
                ("GPU", gpu, "°C", ORANGE),
            ]
            .into_iter()
            .enumerate()
            {
                let x = a + 21 + span * i as i32;
                let val = n.map_or("—".into(), |v| format!("{v:.0}{unit}"));
                c.text(rect(x, 317, x + 42, end - 25), key, 12, 600, MUTED);
                c.text(
                    rect(x + 43, 317, x + span - 10, end - 25),
                    &val,
                    21,
                    600,
                    INK,
                );
                c.boxed(rect(x, end - 21, x + span - 20, end - 16), 3, BORDER, None);
                if let Some(n) = n {
                    let w = ((span - 20) as f32 * n.clamp(0., 100.) * p / 100.) as i32;
                    if w > 0 {
                        c.boxed(rect(x, end - 21, x + w, end - 16), 3, col, None);
                    }
                }
            }
        } else {
            c.text(
                rect(a + 20, 317, r - 18, end - 12),
                "No saved readings match this event.",
                14,
                400,
                MUTED,
            );
        }
        let top = end + 13;
        c.card(rect(a, top, r, b));
        let cause = e
            .analysis
            .as_ref()
            .and_then(|data| data.causes.get(t.cause));
        let count = t.causes();
        let heading = if count > 0 {
            format!("Possible cause   ·   {} of {count}", t.cause + 1)
        } else {
            "Event details".to_owned()
        };
        c.icon(Icon::Search, a + 20, top + 16, 18, VIOLET);
        c.text(
            rect(a + 48, top + 8, r - 18, top + 42),
            &heading,
            14,
            600,
            VIOLET,
        );
        let title = cause.map_or(&e.title, |f| &f.title);
        c.text(
            rect(a + 20, top + 43, r - 18, top + 74),
            title,
            18,
            600,
            INK,
        );
        let mut y = top + 80;
        if b - top >= 257 {
            if let Some(f) = cause.filter(|f| !f.why.is_empty()) {
                c.paragraph(rect(a + 20, y, r - 18, y + 42), &f.why, MUTED);
                y += 46;
            }
        }
        let tip = cause.and_then(|f| f.fixes.first()).map_or(
            "Open the full report to review the recorded events.",
            String::as_str,
        );
        c.boxed(
            rect(a + 18, y - 3, r - 18, b - 66),
            10,
            blend(CARD, MINT, 0.07),
            None,
        );
        c.icon(Icon::Check, a + 30, y + 9, 17, MINT);
        let room = b - 66 - y;
        if room >= 80 {
            c.text(
                rect(a + 56, y + 5, r - 28, y + 30),
                "Recommended check",
                13,
                600,
                MINT,
            );
            y += 27;
        }
        c.paragraph(rect(a + 56, y + 8, r - 28, b - 70), tip, INK);
    }
}

impl Canvas {
    fn paragraph(&self, mut area: RECT, text: &str, color: u32) {
        area.top += self.oy;
        area.bottom += self.oy;
        let mut area = scale_rect(area, self.dpi);
        let text = wide(text);
        unsafe {
            with_font(self.dc, self.dpi, 13, 400, self.col(color), || {
                DrawTextW(
                    self.dc,
                    text.as_ptr(),
                    (text.len() - 1) as i32,
                    &mut area,
                    DT_WORDBREAK | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            });
        }
    }
}
