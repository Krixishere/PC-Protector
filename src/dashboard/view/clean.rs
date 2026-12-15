use super::*;
use crate::cleanup::{self, size};
use std::sync::atomic::Ordering;

pub const LOCATIONS: [Button; 5] = [Temp, Chrome, Edge, Brave, Firefox];

#[derive(Default)]
pub enum ScanState {
    #[default]
    Ready,
    Running(std::sync::Arc<cleanup::Progress>),
    Done(cleanup::Summary, chrono::DateTime<chrono::Local>),
    Removing,
    Removed(cleanup::Outcome),
    Canceled,
    Failed,
}

impl ScanState {
    pub fn running(&self) -> bool {
        matches!(self, Self::Running(_))
    }
    pub fn has_results(&self) -> bool {
        matches!(self,Self::Done(s,_) if s.count()>0)
    }
}

struct Layout {
    x: i32,
    end: i32,
    mid: i32,
    top: i32,
    bottom: i32,
    step: i32,
}
impl Layout {
    fn new(view: &View, client: RECT) -> Self {
        let (x, end) = view.content(client);
        let height = client.bottom * 96 / view.dpi as i32;
        let mid = x + (end - x) * 53 / 100;
        let top = 288 + ((height - MIN_HEIGHT) / 4).clamp(0, 40);
        let bottom = (height - 133).min(740);
        Self {
            x,
            end,
            mid,
            top,
            bottom,
            step: (bottom - top - 52) / 5,
        }
    }
    fn location_y(&self, i: usize) -> i32 {
        self.top + 44 + self.step * i as i32 + self.step / 2
    }
    fn option_y(&self, i: i32) -> i32 {
        self.top + 44 + (2 * i + 1) * (self.bottom - self.top - 94) / 6
    }
    fn button(&self, b: Button, ready: bool) -> Option<RECT> {
        if let Some(i) = LOCATIONS.iter().position(|&x| x == b) {
            let y = self.location_y(i);
            return Some(rect(self.mid - 74, y - 16, self.mid - 22, y + 16));
        }
        let r = self.end;
        let row = |i, width| {
            let y = self.option_y(i);
            rect(r - 20 - width, y - 16, r - 20, y + 16)
        };
        let cy = (148 + self.top - 14) / 2;
        let y = self.bottom + 49;
        match b {
            StartScan => {
                let right = r - 26 - if ready { 163 } else { 0 };
                Some(rect(right - 142, cy - 21, right, cy + 21))
            }
            RemoveScan if ready => Some(rect(r - 178, cy - 21, r - 26, cy + 21)),
            FileAge => Some(row(0, 126)),
            ScanSchedule => Some(row(1, 126)),
            AutoRemove => Some(row(2, 52)),
            CleanRam => Some(rect(r - 307, y - 17, r - 168, y + 17)),
            FullRam => Some(rect(r - 158, y - 17, r - 19, y + 17)),
            _ => None,
        }
    }
}

impl View {
    pub(super) fn clean_button(&self, client: RECT, b: Button) -> Option<RECT> {
        Layout::new(self, client).button(b, self.scan.has_results())
    }

    pub(super) fn cleanup(&self, canvas: &Canvas, client: RECT) {
        let l = Layout::new(self, client);
        let Layout {
            x,
            end,
            mid,
            top,
            bottom,
            ..
        } = l;
        let opt = self.config.cleanup;
        let count = opt.count();
        let c = canvas.appear(self.progress(1));
        let cy = (148 + top - 14) / 2;
        let accent = if matches!(self.scan, ScanState::Failed) {
            RED
        } else {
            MINT
        };
        c.gradient(rect(x, 148, end, top - 14), 18, rgb(17, 54, 51), CARD);
        c.outline(rect(x, 148, end, top - 14), 18, blend(CARD, accent, 0.23));
        let progress = if self.motion_enabled && self.scan.running() {
            self.busy_since.elapsed().as_secs_f32() * 0.72
        } else {
            self.progress(1) * 0.34
        };
        let cx = x + 78;
        let radius = if top > 305 { 51 } else { 43 };
        c.radar(cx, cy, radius, progress, accent);
        let (headline, desc) = match &self.scan {
            ScanState::Ready if count == 0 => (
                "Choose a location".into(),
                "Switch on at least one source below.".into(),
            ),
            ScanState::Ready => (
                "Ready to scan".into(),
                format!(
                    "{} {}   ·   Files older than {} days",
                    count,
                    if count == 1 { "location" } else { "locations" },
                    opt.days
                ),
            ),
            ScanState::Running(p) => {
                let name = cleanup::SOURCES[p.source.load(Ordering::Relaxed).min(4)];
                let checked = p.checked.load(Ordering::Relaxed);
                (
                    if p.cancel.load(Ordering::Relaxed) {
                        "Canceling…"
                    } else {
                        "Scanning…"
                    }
                    .into(),
                    format!("{name}    ·    {checked} items checked"),
                )
            }
            ScanState::Done(summary, time) => {
                let title = if summary.count() == 0 {
                    if summary.skipped > 0 {
                        "Partial scan"
                    } else {
                        "Nothing to clean"
                    }
                    .into()
                } else {
                    format!("{} to review", size(summary.total()))
                };
                let extra = if summary.limited {
                    "Batch limit reached".into()
                } else if summary.skipped > 0 {
                    format!("{} skipped", summary.skipped)
                } else {
                    format!("Scanned at {}", time.format("%H:%M"))
                };
                (title, format!("{} files    ·    {extra}", summary.count()))
            }
            ScanState::Removing => (
                "Cleaning up…".into(),
                "Checking each file before removal.".into(),
            ),
            ScanState::Removed(o) => (
                format!("{} removed", size(o.bytes)),
                format!("{} files cleaned    ·    {} skipped", o.removed, o.skipped),
            ),
            ScanState::Canceled => ("Scan canceled".into(), "No files were removed.".into()),
            ScanState::Failed => (
                "Scan interrupted".into(),
                "Check the message below and try again.".into(),
            ),
        };
        let right = end - if self.scan.has_results() { 352 } else { 199 };
        c.text(
            rect(x + 156, cy - 36, right, cy + 3),
            &headline,
            26,
            600,
            INK,
        );
        c.text(rect(x + 156, cy + 6, right, cy + 32), &desc, 14, 400, MUTED);
        let left = canvas.appear(self.progress(2));
        left.card(rect(x, top, mid - 7, bottom));
        left.icon(Icon::Folder, x + 20, top + 15, 19, MINT);
        left.text(
            rect(x + 49, top + 9, mid - 100, top + 41),
            "Scan locations",
            16,
            600,
            INK,
        );
        left.label(
            rect(mid - 118, top + 9, mid - 26, top + 41),
            &format!("{count} of 5"),
            12,
            600,
            FAINT,
            DT_RIGHT,
        );
        for (i, key) in cleanup::SOURCES.iter().enumerate() {
            let y = l.location_y(i);
            let col = [
                MINT,
                rgb(113, 169, 255),
                rgb(70, 208, 232),
                rgb(254, 142, 88),
                VIOLET,
            ][i];
            let checked = opt.selected[i];
            let icon = if i == 0 { Icon::Box } else { Icon::Globe };
            if i > 0 {
                let line = y - l.step / 2;
                left.boxed(rect(x + 21, line, mid - 25, line + 1), 0, BORDER, None);
            }
            left.icon(icon, x + 22, y - 9, 18, if checked { col } else { FAINT });
            left.text(
                rect(x + 51, y - 15, mid - 206, y + 15),
                key,
                13,
                600,
                if checked { INK } else { MUTED },
            );
            let subtitle = match &self.scan {
                _ if !checked => "Excluded".into(),
                ScanState::Done(s, _) if s.visited[i] => {
                    format!("{}  ·  {}", s.counts[i], size(s.bytes[i]))
                }
                ScanState::Done(..) => "Not scanned".into(),
                ScanState::Running(p) if p.source.load(Ordering::Relaxed) == i => {
                    "Scanning…".into()
                }
                _ if i == 0 => "Temp folder".into(),
                _ => "Cache".into(),
            };
            left.label(
                rect(mid - 205, y - 15, mid - 88, y + 15),
                &subtitle,
                12,
                400,
                if checked { MUTED } else { FAINT },
                DT_RIGHT,
            );
        }
        let c = canvas.appear(self.progress(3));
        c.card(rect(mid + 7, top, end, bottom));
        c.icon(Icon::Tune, mid + 28, top + 15, 19, MINT);
        c.text(
            rect(mid + 57, top + 9, end - 14, top + 41),
            "Scan settings",
            16,
            600,
            INK,
        );
        for (i, (icon, label)) in [
            (Icon::Clock, "Files older than"),
            (Icon::Calendar, "Automatic scans"),
            (Icon::Bin, "Auto-remove files"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = l.option_y(i as i32);
            c.icon(icon, mid + 28, y - 9, 18, MUTED);
            c.text(
                rect(mid + 57, y - 18, end - 153, y + 18),
                label,
                13,
                600,
                INK,
            );
        }
        c.boxed(
            rect(mid + 28, bottom - 45, end - 20, bottom - 44),
            0,
            BORDER,
            None,
        );
        let detail = match (opt.schedule, opt.auto_remove) {
            (0, _) => "Choose a schedule to enable auto-removal.".into(),
            (1, true) => "On launch · Permanent removal enabled.".into(),
            (1, false) => "On launch · Review results before removal.".into(),
            _ => {
                let when = DateTime::<Utc>::from_timestamp(opt.next(), 0)
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%d %b, %H:%M")
                            .to_string()
                    })
                    .unwrap_or("pending".into());
                format!(
                    "Next run · {when}   /   {}",
                    if opt.auto_remove {
                        "Auto-remove"
                    } else {
                        "Scan only"
                    }
                )
            }
        };
        c.text(
            rect(mid + 28, bottom - 41, end - 18, bottom - 5),
            &detail,
            12,
            400,
            if opt.auto_remove { ORANGE } else { MUTED },
        );
        let c = canvas.appear(self.progress(4));
        c.row(
            rect(x, bottom + 14, end, bottom + 84),
            "Memory tools",
            "Clean RAM trims background apps. Deep clean also clears standby memory.",
            324,
            Icon::Memory,
        );
    }
}

impl Canvas {
    pub(super) fn outline(&self, area: RECT, r: i32, col: u32) {
        let (x, y, w, h) = self.rf(area);
        unsafe {
            gfx::round_rect(
                self.dc,
                x,
                y,
                w,
                h,
                self.f(r),
                None,
                Some((gfx::argb(self.col(col), 255), self.f(1))),
            )
        }
    }
    pub(super) fn radar(&self, x: i32, y: i32, r: i32, phase: f32, col: u32) {
        let phase = phase.fract();
        for (i, opacity) in [84, 64, 43].into_iter().enumerate() {
            self.ring_alpha(
                x,
                y,
                r as f32 * (0.5 + 0.25 * i as f32),
                self.col(col),
                opacity,
            );
        }
        let angle = phase * 360. - 90.;
        unsafe {
            gfx::arc_gradient(
                self.dc,
                self.f(x),
                self.f(y + self.oy),
                self.f(r),
                angle - 94.,
                94.,
                gfx::argb(self.col(col), 214),
                gfx::argb(self.col(col), 110),
                self.f(3),
            );
        }
        let rad = angle.to_radians();
        self.dot(
            x + (r as f32 * rad.cos()) as i32,
            y + (r as f32 * rad.sin()) as i32,
            4,
            col,
        );
        self.icon(Icon::Radar, x - 14, y - 14, 28, col);
        self.dot(x - r * 3 / 5, y - r * 2 / 5, 3, col);
        self.dot(x + r * 3 / 5, y + r * 2 / 5, 2, col);
    }
}
