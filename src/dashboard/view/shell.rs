use super::*;

impl View {
    pub(super) fn nav_bounds(&self, client: RECT, button: Button) -> RECT {
        let (left, right) = self.content(client);
        let widths = [111, 99, 102, 132, 126, 104];
        let gap = ((right - left - 195 - widths.iter().sum::<i32>()) / 5).clamp(2, 18);
        let mut x = right - widths.iter().sum::<i32>() - gap * 5;
        for (key, w) in NAV.into_iter().zip(widths) {
            if key == button {
                return rect(x, 13, x + w, 53);
            }
            x += w + gap;
        }
        rect(0, 0, 0, 0)
    }

    pub(super) unsafe fn chrome(&self, c: &Canvas, client: RECT) {
        let dc = c.dc;
        let (left, right) = self.content(client);
        let w = client.right * 96 / self.dpi as i32;
        let height = client.bottom * 96 / self.dpi as i32;
        fill(dc, scale_rect(rect(0, 0, w + 1, 66), self.dpi), SIDEBAR_BG);
        c.boxed(rect(0, 65, w + 1, 66), 0, BORDER, None);
        let logo = BRAND.with(|logo| {
            let mut logo = logo.borrow_mut();
            let size = px(39, self.dpi);
            if logo.0 != size {
                if !logo.1.is_null() {
                    DestroyIcon(logo.1);
                }
                *logo = (
                    size,
                    super::super::make_hicon(size as u32, crate::appicon::Badge::None),
                );
            }
            *logo
        });
        DrawIconEx(
            dc,
            px(left - 5, self.dpi),
            px(13, self.dpi),
            logo.1,
            logo.0,
            logo.0,
            0,
            null_mut(),
            DI_NORMAL,
        );
        c.text(
            rect(left + 41, 9, left + 187, 55),
            "PC Protector",
            19,
            600,
            INK,
        );
        // Keep the underline in the parent so it can travel between native tabs.
        let underline = |page: Page| {
            let page = if page == Page::Incidents {
                Page::Diagnostics
            } else {
                page
            };
            NAV.into_iter()
                .find(|b| b.page() == Some(page))
                .map(|b| self.nav_bounds(client, b))
        };
        if let Some(to) = underline(self.page) {
            let from = underline(self.previous_page).unwrap_or(to);
            let t = self.progress(0);
            let x = (from.left as f32 + (to.left - from.left) as f32 * t).round() as i32;
            let r = (from.right as f32 + (to.right - from.right) as f32 * t).round() as i32;
            c.boxed(rect(x + 7, 63, r - 7, 66), 2, MINT, None);
        }
        let (title, subtitle) = match self.page {
            Page::Overview => ("System overview", "Live readings from this computer"),
            Page::Cleanup => ("Cleanup", "Choose where to scan and when to run it."),
            Page::Presets => (
                "Profiles",
                "Choose a monitoring profile and Windows power plan.",
            ),
            Page::Diagnostics => ("Diagnostics", "Review shutdowns and export local reports."),
            Page::Incidents => ("Crash history", "Select a day to explore recorded events."),
            Page::Settings => ("Settings", "Changes are saved on this computer."),
            Page::Specs => ("System specs", "Hardware, firmware and Windows details"),
            Page::Credits => (
                "Credits",
                "The people and open-source projects behind PC Protector.",
            ),
        };
        let head = c.appear(self.progress(0));
        head.text(rect(left, 76, right, 113), title, 28, 600, INK);
        head.text(rect(left, 111, right, 136), subtitle, 13, 400, MUTED);
        let foot = height - 45;
        c.boxed(rect(0, foot, w + 1, foot + 1), 0, BORDER, None);
        let y = height - 22;
        if self.busy || !self.notice.is_empty() {
            if self.busy {
                c.spinner(
                    left + 9,
                    y,
                    7,
                    if self.motion_enabled {
                        self.busy_since.elapsed().as_secs_f32() * 310.
                    } else {
                        0.
                    },
                );
            } else {
                c.icon(
                    if self.error {
                        Icon::Warning
                    } else {
                        Icon::Check
                    },
                    left,
                    y - 8,
                    16,
                    if self.error { RED } else { MINT },
                );
            }
            c.text(
                rect(left + 26, y - 16, right - 174, y + 16),
                &self.notice,
                13,
                500,
                if self.error { RED } else { INK },
            );
        } else {
            let state = if self.sample_time.is_none() {
                "Starting…"
            } else {
                "Monitoring"
            };
            c.dot(
                left + 6,
                y,
                4,
                if self.sample_time.is_none() {
                    FAINT
                } else {
                    MINT
                },
            );
            c.text(
                rect(left + 20, y - 16, left + 104, y + 16),
                state,
                12,
                600,
                INK,
            );
            let updated = self.sample_time.map_or(String::new(), |time| {
                format!(
                    "Every {} s     /     Updated {}",
                    self.config.interval_secs,
                    time.with_timezone(&chrono::Local).format("%H:%M:%S")
                )
            });
            c.text(
                rect(left + 105, y - 16, right - 185, y + 16),
                &updated,
                12,
                400,
                MUTED,
            );
            if self.page != Page::Overview && self.page != Page::Cleanup {
                c.icon(Icon::Tray, right - 437, y - 8, 16, FAINT);
                c.text(
                    rect(right - 414, y - 16, right - 175, y + 16),
                    "Closing the window keeps the tray active.",
                    12,
                    400,
                    FAINT,
                );
            }
        }
        c.label(
            rect(right - 176, y - 16, right - 112, y + 16),
            concat!("v", env!("CARGO_PKG_VERSION")),
            12,
            400,
            FAINT,
            DT_RIGHT,
        );
        c.boxed(rect(right - 99, y - 8, right - 98, y + 8), 0, BORDER, None);
    }

    pub(super) unsafe fn special_button(&self, item: &DRAWITEMSTRUCT, button: Button, hover: f32) {
        let c = Canvas {
            dc: item.hDC,
            dpi: self.dpi,
            oy: 0,
            fade: 1.,
        };
        let w = item.rcItem.right * 96 / self.dpi as i32;
        let h = item.rcItem.bottom * 96 / self.dpi as i32;
        let area = rect(0, 0, w, h);
        let focus = item.itemState & ODS_FOCUS != 0;
        if button == ProfileLink {
            c.boxed(
                area,
                10,
                blend(CARD, CARD_HI, hover),
                Some(if focus { MINT } else { BORDER }),
            );
            let icon = self.preset.map_or(Icon::Tune, preset_icon);
            c.icon(icon, 13, h / 2 - 9, 18, MINT);
            c.text(
                rect(40, 0, w - 25, h),
                self.preset.map_or("Custom", |p| p.name()),
                13,
                600,
                INK,
            );
            c.icon(Icon::Chevron, w - 24, h / 2 - 8, 16, MUTED);
        } else if button == Credits {
            let active = self.page == Page::Credits;
            let tone = if active {
                MINT
            } else {
                blend(MUTED, INK, hover)
            };
            c.boxed(area, 8, blend(BG, CARD_HI, hover), focus.then_some(MINT));
            c.icon(
                Icon::Heart,
                10,
                h / 2 - 8,
                16,
                if active { MINT } else { VIOLET },
            );
            c.text(rect(33, 0, w, h), "Credits", 12, 600, tone);
        } else {
            let on = self.sort == button;
            c.boxed(
                area,
                7,
                if on {
                    ACCENT_SOFT
                } else {
                    blend(CARD, CARD_HI, hover)
                },
                focus.then_some(MINT),
            );
            c.label(
                area,
                button.label(),
                12,
                600,
                if on { MINT } else { MUTED },
                DT_CENTER,
            );
        }
    }

    pub(super) fn credits(&self, canvas: &Canvas, x: i32, r: i32) {
        let c = canvas.appear(self.progress(1));
        c.gradient(rect(x, 148, r, 318), 18, rgb(20, 59, 55), CARD);
        c.outline(rect(x, 148, r, 318), 18, rgb(39, 77, 73));
        c.radar(x + 94, 233, 54, 0.28 * self.progress(1), MINT);
        c.text(
            rect(x + 187, 177, r - 214, 205),
            concat!("PC PROTECTOR    /    ", env!("CARGO_PKG_VERSION")),
            12,
            600,
            MINT,
        );
        c.text(
            rect(x + 187, 206, r - 214, 248),
            "Created by Krixishere",
            28,
            600,
            INK,
        );
        c.text(
            rect(x + 187, 252, r - 214, 282),
            "With thanks to everyone who contributes on GitHub.",
            14,
            400,
            MUTED,
        );
        let mid = (x + r) / 2;
        for (i, (a, b, icon, label, body)) in [
            (
                x,
                mid - 7,
                Icon::Code,
                "Rust, Windows & Inter",
                "Win32 and GDI+ · Inter by Rasmus Andersson.",
            ),
            (
                mid + 7,
                r,
                Icon::Heart,
                "Lucide & Feather",
                "Vector icons by Lucide and Feather contributors.",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let c = canvas.appear(self.progress(2 + i as u32));
            c.card(rect(a, 334, b, 469));
            c.chip(a + 21, 351, 32, false, icon);
            c.text(rect(a + 21, 388, b - 15, 418), label, 17, 600, INK);
            c.text(rect(a + 21, 419, b - 15, 451), body, 13, 400, MUTED);
        }
        canvas.appear(self.progress(4)).row(
            rect(x, 485, r, 585),
            "Open-source licenses",
            "MIT license, third-party notices and Inno Setup credits.",
            210,
            Icon::Book,
        );
    }
}
