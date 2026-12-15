use super::*;

impl View {
    pub fn rank(&mut self, button: Button) {
        if self.sort != button {
            self.sort = button;
            self.rank_start = Some(Instant::now());
        }
    }
    pub(super) fn split(&self, client: RECT) -> i32 {
        let (x, right) = self.content(client);
        right - ((right - x) * 31 / 100).max(280)
    }
    pub(super) fn rank_rect(&self, client: RECT, b: Button) -> RECT {
        let r = self.content(client).1;
        let x = r - if b == TopRam { 66 } else { 113 };
        rect(x, 309, x + 46, 337)
    }
    fn processes(&self, c: &Canvas, client: RECT) {
        let l = self.split(client);
        let r = self.content(client).1;
        let bottom = client.bottom * 96 / self.dpi as i32 - 128;
        c.card(rect(l, 294, r, bottom));
        c.text(
            rect(l + 18, 302, r - 116, 344),
            "Top processes",
            16,
            600,
            INK,
        );
        let memory = self.sort == TopRam;
        let rows = &self.top[usize::from(memory)];
        let value = |p: &crate::state::ProcInfo| if memory { p.ram_mb as f32 } else { p.cpu_pct };
        if rows.is_empty() {
            c.label(
                rect(l + 16, 350, r - 16, bottom - 18),
                "Collecting process data…",
                13,
                400,
                MUTED,
                DT_CENTER,
            );
            return;
        }
        let max = value(&rows[0]).max(1.);
        let step = (bottom - 356) / 5;
        let color = if memory { VIOLET } else { MINT };
        for (i, p) in rows.iter().take(5).enumerate() {
            let y = 345 + i as i32 * step + step / 2;
            let name = p.name.strip_suffix(".exe").unwrap_or(&p.name);
            let name = if p.count > 1 {
                format!("{name}  ({})", p.count)
            } else {
                name.into()
            };
            let caption = if memory {
                size_in_mb(p.ram_mb)
            } else {
                format!("{:.1}%", p.cpu_pct)
            };
            let t = if self.motion_enabled {
                self.rank_start.map_or(1., |start| {
                    eased_after(start, STAGGER * i as u32, SWITCH_MOTION)
                })
            } else {
                1.
            };
            c.text(rect(l + 19, y - 17, r - 93, y + 6), &name, 13, 500, INK);
            c.label(
                rect(r - 92, y - 17, r - 19, y + 6),
                &caption,
                12,
                600,
                MUTED,
                DT_RIGHT,
            );
            let bar =
                ((r - l - 38) as f32 * (value(p) / max).clamp(0., 1.) * t * c.fade).round() as i32;
            c.boxed(rect(l + 19, y + 10, r - 19, y + 13), 2, BORDER, None);
            if bar > 0 {
                c.boxed(
                    rect(l + 19, y + 10, l + 19 + bar, y + 13),
                    2,
                    blend(CARD, color, 0.83),
                    None,
                );
            }
        }
    }

    pub(super) fn overview(&self, canvas: &Canvas, client: RECT) {
        let (x, right) = self.content(client);
        let height = client.bottom * 96 / self.dpi as i32;
        let width = (right - x - 28) / 3;
        let ram = self
            .ram
            .map_or("Gathering data".into(), |(_, used, total)| {
                format!("{used:.1} GB of {total:.1} GB")
            });
        let cpu = format!("{} logical processors", self.threads);
        let gpu = match (&self.gpu_name, self.gpu_power) {
            (Some(name), Some(w)) => format!("{w:.0} W   ·   {name}"),
            (Some(name), _) => name.clone(),
            _ if self.sample_time.is_none() => "Gathering data".into(),
            _ => "Sensor unavailable".into(),
        };
        let cards = [
            ("CPU usage", Icon::Chip, 1, self.cpu, cpu, "%", MINT),
            (
                "Memory",
                Icon::Memory,
                0,
                self.ram.map(|r| r.0),
                ram,
                "%",
                VIOLET,
            ),
            ("GPU temperature", Icon::Gpu, 2, self.gpu, gpu, "°C", ORANGE),
        ];
        for (i, (title, icon, m, value, detail, unit, col)) in cards.into_iter().enumerate() {
            let c = canvas.appear(self.progress(1 + i as u32));
            let left = x + (width + 14) * i as i32;
            let end = if i == 2 { right } else { left + width };
            let tx = left + 20;
            let area = rect(left, 148, end, 280);
            c.gradient(area, 16, blend(CARD, col, 0.063), CARD);
            c.outline(area, 16, blend(BORDER, col, 0.08));
            c.icon(icon, tx, 166, 19, col);
            c.text(rect(tx + 29, 161, end - 12, 190), title, 14, 600, INK);
            let current = self.meters[m].value(self.motion_enabled);
            let number = if value.is_some() {
                format!("{current:.0}{unit}")
            } else {
                "—".to_string()
            };
            c.text(rect(tx, 189, tx + 130, 239), &number, 35, 600, INK);
            c.text(rect(tx, 238, end - 16, 266), &detail, 13, 400, MUTED);
            self.history.sparkline(
                &c,
                rect(left + (end - left) * 49 / 100, 185, end - 21, 237),
                i,
                col,
                current,
            );
        }
        self.history_chart(canvas, client);
        self.processes(&canvas.appear(self.progress(5)), client);
        let c = canvas.appear(self.progress(6));
        let (heading, detail, color, icon) = if self.crash {
            (
                "Unexpected shutdown",
                "Review the diagnosis and suggested checks.".into(),
                RED,
                Icon::Warning,
            )
        } else if let Some(warning) = &self.warning {
            ("Recent warning", warning.clone(), ORANGE, Icon::Warning)
        } else if self.sample_time.is_none() {
            (
                "Starting the monitor",
                "Waiting for the first reading.".into(),
                MUTED,
                Icon::Clock,
            )
        } else {
            let mode = if self.config.auto_clean_ram {
                format!(
                    "Automatic memory optimization at {:.0}%.",
                    self.config.auto_clean_threshold
                )
            } else {
                "Automatic memory optimization is off.".into()
            };
            ("No recent warnings", mode, GREEN, Icon::Shield)
        };
        let y = height - 80;
        c.boxed(rect(x, y - 33, right, y + 33), 14, CARD, Some(BORDER));
        c.icon(icon, x + 20, y - 12, 24, color);
        c.text(rect(x + 59, y - 24, right - 180, y), heading, 14, 600, INK);
        c.text(
            rect(x + 59, y, right - 180, y + 23),
            &detail,
            12,
            400,
            MUTED,
        );
    }
}
fn size_in_mb(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.1} GB", mb as f32 / 1024.)
    } else {
        format!("{mb} MB")
    }
}
