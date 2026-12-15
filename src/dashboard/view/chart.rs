//! Time-aligned chart. Missing sensors stay missing, including inside the tooltip.
use super::*;
use chrono::Local;

pub(super) const COLORS: [u32; 3] = [MINT, VIOLET, ORANGE];
pub(super) const LINES: [Button; 3] = [CpuLine, RamLine, GpuLine];
pub(super) const RANGES: [Button; 3] = [Minute, FiveMinutes, AllTime];

#[derive(Clone, Copy)]
struct Reading {
    at: DateTime<Utc>,
    values: [Option<f32>; 3],
    temp: Option<f32>,
}

pub(super) struct History {
    readings: Vec<Reading>,
    visible: [bool; 3],
    range: Button,
    cursor: Option<f32>,
    pin: Option<DateTime<Utc>>,
    transition: Option<Instant>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            readings: Vec::new(),
            visible: [true, true, false],
            range: FiveMinutes,
            cursor: None,
            pin: None,
            transition: None,
        }
    }
}

fn fraction(start: DateTime<Utc>, end: DateTime<Utc>, t: DateTime<Utc>) -> f32 {
    (t - start).num_milliseconds() as f32 / (end - start).num_milliseconds().max(1) as f32
}

impl History {
    pub(super) fn sparkline(&self, c: &Canvas, rect: RECT, i: usize, color: u32, value: f32) {
        let recent = &self.readings[self.readings.len().saturating_sub(32)..];
        let metric = |p: &Reading| if i == 2 { p.temp } else { p.values[i] };
        if recent.len() < 2 || recent.last().and_then(metric).is_none() {
            for j in 0..15 {
                let p = rect.left + j * (rect.right - rect.left) / 15;
                c.boxed(
                    super::rect(p, rect.top + 26, p + 4, rect.top + 27),
                    0,
                    FAINT,
                    None,
                );
            }
            return;
        }
        let start = recent
            .iter()
            .rposition(|p| metric(p).is_none())
            .map_or(0, |j| j + 1);
        let recent = &recent[start..];
        if recent.len() < 2 {
            return;
        }
        let (x, y, w, h) = c.rf(rect);
        let mut points = [(0., 0.); 32];
        let lo = recent.iter().filter_map(metric).fold(100., f32::min);
        let hi = recent.iter().filter_map(metric).fold(0., f32::max);
        let span = (hi - lo).max(10.);
        let mid = (hi + lo) / 2.;
        for (j, p) in recent.iter().enumerate() {
            let v = if j + 1 == recent.len() {
                value
            } else {
                metric(p).unwrap_or_default()
            };
            points[j] = (
                x + w * j as f32 / (recent.len() - 1) as f32,
                y + h * (0.5 - 0.8 * ((v - mid) / span).clamp(-0.5, 0.5) * c.fade),
            );
        }
        let points = &points[..recent.len()];
        let (xx, yy) = points[points.len() - 1];
        unsafe {
            gfx::area_chart(c.dc, points, y + h, c.col(color), c.f(2));
            gfx::circle(c.dc, xx, yy, c.f(5), gfx::argb(c.col(color), 48));
            gfx::circle(c.dc, xx, yy, c.f(3), gfx::argb(c.col(color), 255));
        }
    }

    pub(super) fn update(&mut self, hb: &Heartbeat) {
        self.readings.clear();
        // A system clock correction can move the time backwards. Keep the monotone suffix.
        for s in &hb.samples {
            if self.readings.last().is_some_and(|p| p.at >= s.t) {
                self.readings.clear();
            }
            self.readings.push(Reading {
                at: s.t,
                values: [
                    Some(s.cpu_pct),
                    (s.ram_total_mb > 0).then(|| s.ram_pct()),
                    s.gpu.as_ref().and_then(|g| g.util_pct),
                ],
                temp: s.gpu.as_ref().and_then(|g| g.temp_c),
            });
        }
        if !self.has_gpu() {
            self.visible[2] = false;
            if !self.visible.contains(&true) {
                self.visible[0] = true;
            }
        }
        if !self.window().iter().any(|r| Some(r.at) == self.pin) {
            self.pin = None;
        }
    }

    pub(super) fn animating(&self) -> bool {
        self.transition.is_some_and(|t| t.elapsed() < PAGE_MOTION)
    }
    pub(super) fn has_gpu(&self) -> bool {
        self.readings.iter().rev().any(|r| r.values[2].is_some())
    }

    fn window(&self) -> &[Reading] {
        let Some(last) = self.readings.last() else {
            return &[];
        };
        let duration = match self.range {
            Minute => 60,
            FiveMinutes => 300,
            _ => return &self.readings,
        };
        let since = last.at - chrono::Duration::seconds(duration);
        &self.readings[self.readings.partition_point(|r| r.at < since)..]
    }

    fn selected(&self) -> Option<Reading> {
        let readings = self.window();
        if let Some(t) = self.pin {
            return readings.iter().find(|r| r.at == t).copied();
        }
        let cursor = self.cursor?;
        let (first, last) = (readings.first()?.at, readings.last()?.at);
        let at = first
            + chrono::Duration::milliseconds(
                ((last - first).num_milliseconds() as f32 * cursor).round() as i64,
            );
        let i = readings.partition_point(|r| r.at < at);
        match (
            i.checked_sub(1).and_then(|j| readings.get(j)),
            readings.get(i),
        ) {
            (Some(a), Some(b)) => Some(if at - a.at <= b.at - at { *a } else { *b }),
            (a, b) => a.or(b).copied(),
        }
    }

    pub(super) fn reset_pointer(&mut self) {
        self.cursor = None;
        self.pin = None;
    }
}

impl View {
    pub fn chart_action(&mut self, b: Button) {
        let h = &mut self.history;
        if let Some(i) = LINES.iter().position(|&x| x == b) {
            if i == 2 && !h.has_gpu() {
                return;
            }
            if h.visible[i] && h.visible.iter().filter(|v| **v).count() == 1 {
                h.visible = [true, true, false];
            } else {
                h.visible[i] = !h.visible[i];
            }
        } else if RANGES.contains(&b) {
            h.range = b;
        } else {
            return;
        }
        h.reset_pointer();
        h.transition = Some(Instant::now());
    }

    fn plot(&self, client: RECT) -> RECT {
        let x = self.content(client).0;
        let right = self.split(client) - 14;
        let height = client.bottom * 96 / self.dpi as i32;
        rect(x + 58, 362, right - 34, height - 171)
    }

    /// The client uses device units, including on fractional DPI monitors.
    pub fn chart_pointer(
        &mut self,
        client: RECT,
        position: Option<(i32, i32)>,
        click: bool,
    ) -> bool {
        if self.page != Page::Overview {
            return false;
        }
        let area = scale_rect(self.plot(client), self.dpi);
        let h = &mut self.history;
        let old = h.selected().map(|r| r.at);
        h.cursor = position.and_then(|(x, y)| {
            (x >= area.left && x <= area.right && y >= area.top && y <= area.bottom)
                .then(|| (x - area.left) as f32 / (area.right - area.left).max(1) as f32)
        });
        if click {
            h.pin = if h.pin.is_some() {
                None
            } else {
                h.selected().map(|r| r.at)
            };
        }
        click || old != h.selected().map(|r| r.at)
    }

    pub(super) fn chart_button(&self, b: Button, client: RECT) -> Option<RECT> {
        let left = self.content(client).0;
        let right = self.split(client) - 14;
        if let Some(i) = LINES.iter().position(|&x| x == b) {
            let x = left + 132 + i as i32 * 67;
            return Some(rect(x, 308, x + 64, 338));
        }
        let i = RANGES.iter().position(|&x| x == b)?;
        let x = right - 161 + i as i32 * 48;
        Some(rect(x, 308, x + 46, 338))
    }

    pub(super) unsafe fn paint_chart_button(
        &self,
        dc: HDC,
        area: RECT,
        button: Button,
        hover: f32,
        focus: bool,
    ) {
        let s = self.dpi as f32 / 96.;
        let mut label_area = area;
        let line = LINES.iter().position(|&b| b == button);
        let active = line.map_or(self.history.range == button, |i| self.history.visible[i]);
        let bg = if line.is_none() && active {
            ACCENT_SOFT
        } else {
            blend(CARD, CARD_HI, hover)
        };
        gfx::round_rect(
            dc,
            0.,
            0.,
            area.right as f32,
            area.bottom as f32,
            self.f(7),
            Some(gfx::argb(bg, 255)),
            focus.then_some((gfx::argb(BLUE, 255), s)),
        );
        let mut fg = if active {
            if line.is_some() {
                INK
            } else {
                MINT
            }
        } else {
            blend(MUTED, INK, hover)
        };
        if let Some(i) = line {
            let col = if i == 2 && !self.history.has_gpu() {
                fg = FAINT;
                FAINT
            } else {
                COLORS[i]
            };
            let (x, y) = (self.f(12), area.bottom as f32 / 2.);
            if active {
                gfx::circle(dc, x, y, 4. * s, gfx::argb(col, 255));
            } else {
                gfx::ring(dc, x, y, 3.5 * s, gfx::argb(col, 200), 1.5 * s);
            }
            label_area.left += px(16, self.dpi);
        }
        label(
            dc,
            label_area,
            &wide(button.label()),
            self.dpi,
            12,
            600,
            fg,
            DT_CENTER,
        );
    }

    pub(super) fn history_chart(&self, canvas: &Canvas, client: RECT) {
        let x = self.content(client).0;
        let right = self.split(client) - 14;
        let plot = self.plot(client);
        let c = canvas.appear(self.progress(4));
        c.card(rect(x, 294, right, plot.bottom + 43));
        c.icon(Icon::Chart, x + 18, 313, 20, MINT);
        c.text(rect(x + 47, 304, x + 131, 342), "Activity", 16, 600, INK);
        for i in 0..=4 {
            let y = plot.top + (plot.bottom - plot.top) * i / 4;
            c.label(
                rect(x + 6, y - 11, plot.left - 13, y + 11),
                &format!("{}%", 100 - i * 25),
                11,
                400,
                MUTED,
                DT_RIGHT,
            );
            c.boxed(
                rect(plot.left, y, plot.right, y + 1),
                0,
                if i == 4 { BORDER } else { rgb(40, 44, 53) },
                None,
            );
        }
        let h = &self.history;
        let data = h.window();
        if data.len() < 2 {
            c.label(
                plot,
                "Collecting performance history…",
                13,
                400,
                MUTED,
                DT_CENTER,
            );
            return;
        }
        let first = data[0].at;
        let last = data[data.len() - 1].at;
        let (w, bottom) = (plot.right - plot.left, plot.bottom);
        let ticks = if w > 720 { 6 } else { 4 };
        for i in 0..=ticks {
            let t = first + (last - first) * i / ticks;
            let tx = plot.left + w * i / ticks;
            c.label(
                rect(tx - 33, bottom + 9, tx + 33, bottom + 31),
                &t.with_timezone(&Local).format("%H:%M:%S").to_string(),
                11,
                400,
                MUTED,
                DT_CENTER,
            );
        }
        let selected = h.selected();
        let phase = if self.motion_enabled && selected.is_none() {
            eased(self.meters[0].changed, METER_MOTION)
        } else {
            1.
        };
        let filter = if self.motion_enabled {
            h.transition.map_or(1., |start| eased(start, PAGE_MOTION))
        } else {
            1.
        };
        let alpha = c.fade * (0.5 + 0.5 * filter);
        let (px, py, pw, ph) = c.rf(plot);
        let position = |t| px + pw * fraction(first, last, t);
        let project = |v: f32| py + ph * (1. - v.clamp(0., 100.) / 100.);
        // Smoothly move continuing readings to the left as a sample arrives.
        let shift = if data.len() > 2 && phase < 1. {
            (1. - phase)
                * pw
                * (1. - fraction(first, last, data[data.len() - 2].at)).clamp(0., 0.22)
        } else {
            0.
        };
        let mut points = Vec::with_capacity(data.len());
        let mut any = false;
        for i in [1, 2, 0] {
            if !h.visible[i] {
                continue;
            }
            let col = blend(CARD, COLORS[i], alpha);
            let flush = |points: &mut Vec<(f32, f32)>| {
                unsafe {
                    if points.len() == 1 {
                        gfx::circle(c.dc, points[0].0, points[0].1, c.f(2), gfx::argb(col, 255));
                    } else {
                        gfx::area_chart(c.dc, points, py + ph, col, c.f(2));
                    }
                }
                points.clear();
            };
            for (j, p) in data.iter().enumerate() {
                if j > 0
                    && (p.at - data[j - 1].at).num_seconds()
                        > self.config.interval_secs.max(20) as i64 * 3
                {
                    flush(&mut points);
                }
                if let Some(mut value) = p.values[i] {
                    any = true;
                    if j == data.len() - 1 && phase < 1. {
                        if let Some(prev) = data[j - 1].values[i] {
                            value = prev + (value - prev) * phase;
                        }
                    }
                    let mut x = position(p.at);
                    if j + 1 < data.len() {
                        x += shift
                            * if h.range == AllTime
                                || (last - first).num_seconds()
                                    < if h.range == Minute { 60 } else { 300 }
                            {
                                fraction(first, last, p.at)
                            } else {
                                1.
                            };
                    }
                    points.push((x.min(px + pw), project(value)));
                } else {
                    flush(&mut points);
                }
            }
            flush(&mut points);
            if let Some(p) = selected.or_else(|| data.last().copied()) {
                if let Some(v) = p.values[i] {
                    let mut y = project(v);
                    if phase < 1. {
                        if let Some(prev) = data[data.len() - 2].values[i] {
                            y = project(prev + (v - prev) * phase);
                        }
                    }
                    unsafe {
                        gfx::circle(c.dc, position(p.at), y, c.f(5), gfx::argb(CARD, 255));
                        gfx::circle(c.dc, position(p.at), y, c.f(3), gfx::argb(col, 255));
                    }
                }
            }
        }
        if !any {
            c.label(
                plot,
                "No readings in this time range",
                13,
                400,
                MUTED,
                DT_CENTER,
            );
        }
        if let Some(p) = selected {
            let tx = plot.left + (w as f32 * fraction(first, last, p.at)).round() as i32;
            c.boxed(rect(tx, plot.top, tx + 1, plot.bottom), 0, FAINT, None);
            let a = if tx > plot.right - 188 {
                tx - 180
            } else {
                tx + 12
            };
            let y = plot.top + 4;
            c.boxed(
                rect(a, y, a + 168, y + 116),
                11,
                rgb(29, 34, 45),
                Some(rgb(72, 81, 98)),
            );
            let caption = if h.pin.is_some() { "Pinned" } else { "Reading" };
            c.text(
                rect(a + 13, y + 7, a + 160, y + 29),
                &format!(
                    "{}   ·   {caption}",
                    p.at.with_timezone(&Local).format("%H:%M:%S")
                ),
                12,
                600,
                INK,
            );
            for (i, key) in ["CPU", "RAM", "GPU", "GPU temp."].into_iter().enumerate() {
                let top = y + 30 + 20 * i as i32;
                let (v, unit) = if i == 3 {
                    (p.temp, " °C")
                } else {
                    (p.values[i], "%")
                };
                c.dot(a + 16, top + 10, 3, COLORS[i.min(2)]);
                c.text(rect(a + 28, top, a + 103, top + 20), key, 12, 400, MUTED);
                c.label(
                    rect(a + 101, top, a + 155, top + 20),
                    &v.map_or("—".into(), |v| format!("{v:.0}{unit}")),
                    12,
                    600,
                    INK,
                    DT_RIGHT,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::sample_history;
    use super::*;

    #[test]
    fn pin_is_time_based_and_expires_when_its_sample_rolls_out() {
        let mut v = View::new(144);
        let mut data = sample_history();
        v.set_metrics(&data);
        assert_eq!(v.history.window().len(), 61);
        v.chart_action(Minute);
        assert_eq!(v.history.window().len(), 13);
        let client = rect(0, 0, px(MIN_WIDTH, 144), px(MIN_HEIGHT, 144));
        let plot = scale_rect(v.plot(client), 144);
        let xy = Some(((plot.left + plot.right) / 2, plot.top));
        assert!(v.chart_pointer(client, xy, true));
        let pinned = v.history.selected().unwrap().at;
        assert_eq!(
            pinned,
            data.last().unwrap().t - chrono::Duration::seconds(30)
        );
        v.chart_pointer(client, None, false);
        for i in 1..=7 {
            let mut s = data.last().unwrap().clone();
            s.t += chrono::Duration::seconds(5);
            data.push_sample(s);
            v.set_metrics(&data);
            if i <= 6 {
                assert_eq!(v.history.selected().unwrap().at, pinned);
            }
        }
        assert!(v.history.selected().is_none());
        v.chart_action(AllTime);
        assert_eq!(v.history.window().len(), 68);
    }

    #[test]
    fn unavailable_gpu_cannot_hide_both_usage_series() {
        let mut v = View::new(96);
        let mut hb = sample_history();
        v.set_metrics(&hb);
        v.chart_action(GpuLine);
        v.chart_action(CpuLine);
        v.chart_action(RamLine);
        assert_eq!(v.history.visible, [false, false, true]);
        hb.samples[25].gpu = None;
        v.set_metrics(&hb);
        assert_eq!(v.history.readings[25].values[2], None);
        assert!(v.history.readings[26].values[2].is_some());
        for s in &mut hb.samples {
            s.gpu = None;
        }
        v.set_metrics(&hb);
        v.chart_action(GpuLine);
        assert!(!v.history.visible[2]);
        assert!(v.history.visible[0] || v.history.visible[1]);
    }
}
