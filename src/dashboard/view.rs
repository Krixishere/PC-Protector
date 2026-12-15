//! Dark dashboard, gauges, live charts and transitions.
//! Layout uses logical pixels at 96 DPI, scaled to the current monitor.

mod chart;
mod icons;
use chart::{History, LINES, RANGES};
#[cfg(test)]
mod tests;

use super::gfx;
use super::specs::Spec;
use crate::autostart::Status as AutoStatus;
use crate::cleanup::Scope;
use crate::presets::{self, Preset};
use crate::state::{Config, Heartbeat};
use crate::winutil::wide;
use chrono::{DateTime, Utc};
use icons::Icon;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, SystemParametersInfoW, DI_NORMAL, HICON, SPI_GETCLIENTAREAANIMATION,
};

pub const MIN_WIDTH: i32 = 940;
pub const MIN_HEIGHT: i32 = 640;
pub const START_WIDTH: i32 = 1120;
pub const START_HEIGHT: i32 = 740;
const SIDEBAR: i32 = 218;

pub const BG: u32 = rgb(11, 13, 17);
pub const SIDEBAR_BG: u32 = rgb(15, 17, 22);
pub const CARD: u32 = rgb(21, 24, 31);
const CARD_HI: u32 = rgb(34, 39, 50);
const BORDER: u32 = rgb(42, 47, 57);
pub const INK: u32 = rgb(242, 245, 251);
const MUTED: u32 = rgb(166, 176, 194);
const FAINT: u32 = rgb(133, 144, 164);
const ACCENT: u32 = rgb(64, 135, 255);
const ACCENT_DEEP: u32 = rgb(44, 95, 232);
const BLUE: u32 = rgb(92, 162, 255);
const VIOLET: u32 = rgb(179, 142, 255);
const MINT: u32 = rgb(53, 216, 190);
const ACCENT2: u32 = rgb(83, 190, 255);
const ACCENT_SOFT: u32 = rgb(24, 41, 69);
const ACCENT_TEXT: u32 = rgb(118, 178, 255);
const GREEN: u32 = rgb(70, 213, 154);
const ORANGE: u32 = rgb(251, 187, 86);
const RED: u32 = rgb(254, 119, 128);

thread_local! {
    static BRAND: std::cell::RefCell<(i32,HICON)> = const { std::cell::RefCell::new((0,null_mut())) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Presets,
    Cleanup,
    Settings,
    Diagnostics,
    Specs,
    Incidents,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Overview,
    Presets,
    Cleanup,
    Settings,
    Diagnostics,
    Specs,
    Optimize,
    CleanRam,
    FullRam,
    Temp,
    Browser,
    Autostart,
    AutoRam,
    GeneralTab,
    MonitorTab,
    AlertsTab,
    OpenCrash,
    Animations,
    Interval,
    Retention,
    EventCheck,
    Threshold,
    RamAlert,
    GpuAlert,
    CpuAlert,
    BatteryAlert,
    StatusReport,
    LastReport,
    History,
    Reports,
    Quit,
    RefreshHistory,
    ExportHistory,
    Back,
    PresetGame,
    PresetBalanced,
    PresetQuiet,
    PresetHunter,
    CpuLine,
    RamLine,
    GpuLine,
    Minute,
    FiveMinutes,
    AllTime,
    ProfileLink,
    CustomProfile,
    HealthLink,
}

use Button::*;
pub const BUTTONS: [Button; 47] = [
    Overview,
    Presets,
    Cleanup,
    Specs,
    Diagnostics,
    Settings,
    Optimize,
    CleanRam,
    FullRam,
    Temp,
    Browser,
    Autostart,
    AutoRam,
    GeneralTab,
    MonitorTab,
    AlertsTab,
    OpenCrash,
    Animations,
    Interval,
    Retention,
    EventCheck,
    Threshold,
    RamAlert,
    GpuAlert,
    CpuAlert,
    BatteryAlert,
    StatusReport,
    LastReport,
    History,
    Reports,
    Quit,
    RefreshHistory,
    ExportHistory,
    Back,
    PresetGame,
    PresetBalanced,
    PresetQuiet,
    PresetHunter,
    CpuLine,
    RamLine,
    GpuLine,
    Minute,
    FiveMinutes,
    AllTime,
    ProfileLink,
    CustomProfile,
    HealthLink,
];

const NAV: [Button; 6] = [Overview, Presets, Cleanup, Specs, Diagnostics, Settings];
const SETTINGS_TABS: [Button; 3] = [GeneralTab, MonitorTab, AlertsTab];
const SETTINGS_TOP: i32 = 156;
const SETTINGS_STEP: i32 = 92;

fn settings_buttons(tab: Button) -> [Button; 4] {
    match tab {
        MonitorTab => [Interval, Retention, EventCheck, Threshold],
        AlertsTab => [RamAlert, GpuAlert, CpuAlert, BatteryAlert],
        _ => [Autostart, AutoRam, OpenCrash, Animations],
    }
}

impl Button {
    pub fn label(self) -> &'static str {
        match self {
            CpuLine => "CPU",
            RamLine => "RAM",
            GpuLine => "GPU",
            Minute => "1 min",
            FiveMinutes => "5 min",
            AllTime => "All",
            ProfileLink => "Active profile",
            CustomProfile => "Customize",
            HealthLink => "Diagnostics",
            Overview => "Overview",
            Presets => "Profiles",
            Cleanup => "Cleanup",
            Settings => "Settings",
            Diagnostics => "Diagnostics",
            Specs => "System specs",
            Optimize => "Optimize RAM",
            CleanRam => "Clean RAM",
            FullRam => "Deep clean",
            Temp => "Scan files",
            Browser => "Scan cache",
            Autostart => "Startup",
            AutoRam => "Auto optimization",
            GeneralTab => "General",
            MonitorTab => "Monitoring",
            AlertsTab => "Alerts",
            OpenCrash => "Crash details",
            Animations => "Animations",
            Interval | Retention | EventCheck | Threshold | RamAlert | GpuAlert | CpuAlert
            | BatteryAlert => "Change…",
            StatusReport => "Open report",
            LastReport => "View diagnosis",
            History => "View history",
            Reports => "Open folder",
            Quit => "Quit PC Protector",
            RefreshHistory => "Refresh",
            ExportHistory => "Export HTML",
            Back => "Back",
            PresetGame | PresetBalanced | PresetQuiet | PresetHunter => "Apply profile",
        }
    }

    pub fn page(self) -> Option<Page> {
        match self {
            Overview => Some(Page::Overview),
            Presets => Some(Page::Presets),
            Cleanup => Some(Page::Cleanup),
            Settings => Some(Page::Settings),
            Diagnostics => Some(Page::Diagnostics),
            Specs => Some(Page::Specs),
            _ => None,
        }
    }

    pub fn scope(self) -> Option<Scope> {
        match self {
            Temp => Some(Scope::Temp),
            Browser => Some(Scope::Browser),
            _ => None,
        }
    }

    pub fn preset(self) -> Option<Preset> {
        match self {
            PresetGame => Some(Preset::Game),
            PresetBalanced => Some(Preset::Balanced),
            PresetQuiet => Some(Preset::Quiet),
            PresetHunter => Some(Preset::Hunter),
            _ => None,
        }
    }

    fn icon(self) -> Option<Icon> {
        match self {
            Overview => Some(Icon::Grid),
            Presets => Some(Icon::Layers),
            Cleanup => Some(Icon::Broom),
            Diagnostics => Some(Icon::Pulse),
            Settings => Some(Icon::Sliders),
            Specs => Some(Icon::Screen),
            _ => None,
        }
    }

    /// Match the surface under the corners of each rounded button.
    pub fn surface(self) -> u32 {
        if self.page().is_some() || self == ProfileLink {
            SIDEBAR_BG
        } else if matches!(
            self,
            Back | RefreshHistory | ExportHistory | Quit | Optimize
        ) || SETTINGS_TABS.contains(&self)
        {
            BG
        } else {
            CARD
        }
    }
}

fn preset_icon(p: Preset) -> Icon {
    match p {
        Preset::Game => Icon::Gamepad,
        Preset::Balanced => Icon::Gauge,
        Preset::Quiet => Icon::Leaf,
        Preset::Hunter => Icon::Search,
    }
}

fn preset_colors(p: Preset) -> (u32, u32) {
    match p {
        Preset::Game => (rgb(244, 63, 94), rgb(251, 146, 60)),
        Preset::Balanced => (ACCENT, ACCENT2),
        Preset::Quiet => (rgb(16, 185, 129), rgb(132, 204, 22)),
        Preset::Hunter => (rgb(245, 158, 11), rgb(239, 68, 68)),
    }
}

pub struct View {
    pub page: Page,
    pub dpi: u32,
    pub busy: bool,
    pub error: bool,
    pub notice: String,
    pub autostart: AutoStatus,
    pub config: Config,
    settings_tab: Button,
    changed_switch: Option<(Button, Instant)>,
    changed_tab: Option<Instant>,
    pub crash: bool,
    pub preset: Option<Preset>,
    pub hunter_recommended: bool,
    pub previews: [Option<(usize, String)>; 2],
    pub sample_time: Option<DateTime<Utc>>,
    pub specs: Option<Vec<Spec>>,
    ram: Option<(f32, f32, f32)>,
    cpu: Option<f32>,
    gpu: Option<f32>,
    gpu_name: Option<String>,
    gpu_power: Option<f32>,
    threads: usize,
    history: History,
    warning: Option<String>,
    motion_enabled: bool,
    entered: Instant,
    busy_since: Instant,
    meters: [Meter; 3],
}

const PAGE_MOTION: Duration = Duration::from_millis(210);
const STAGGER: Duration = Duration::from_millis(14);
const PAGE_TOTAL: Duration = Duration::from_millis(210 + 14 * 6);
const METER_MOTION: Duration = Duration::from_millis(430);
const SWITCH_MOTION: Duration = Duration::from_millis(160);

struct Meter {
    from: f32,
    to: f32,
    changed: Instant,
}

impl Meter {
    fn value(&self, motion: bool) -> f32 {
        if motion {
            self.from + (self.to - self.from) * eased(self.changed, METER_MOTION)
        } else {
            self.to
        }
    }
}

fn eased(start: Instant, duration: Duration) -> f32 {
    let t = (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
    1.0 - (1.0 - t).powi(3)
}

fn eased_after(start: Instant, delay: Duration, duration: Duration) -> f32 {
    let elapsed = start.elapsed();
    if elapsed <= delay {
        return 0.0;
    }
    let t = ((elapsed - delay).as_secs_f32() / duration.as_secs_f32()).min(1.0);
    1.0 - (1.0 - t).powi(3)
}

type Placement = Option<(RECT, &'static str, bool)>;

impl View {
    pub fn new(dpi: u32) -> Self {
        let mut view = Self {
            page: Page::Overview,
            dpi: dpi.max(96),
            busy: false,
            error: false,
            notice: String::new(),
            autostart: AutoStatus::Off,
            config: Config::default(),
            settings_tab: GeneralTab,
            changed_switch: None,
            changed_tab: None,
            crash: false,
            preset: None,
            hunter_recommended: false,
            previews: [None, None],
            sample_time: None,
            specs: None,
            ram: None,
            cpu: None,
            gpu: None,
            gpu_name: None,
            gpu_power: None,
            history: History::default(),
            threads: std::thread::available_parallelism().map_or(1, usize::from),
            warning: None,
            motion_enabled: false,
            entered: Instant::now(),
            busy_since: Instant::now(),
            meters: std::array::from_fn(|_| Meter {
                from: 0.0,
                to: 0.0,
                changed: Instant::now(),
            }),
        };
        view.refresh_motion_preference();
        view
    }

    pub fn refresh_motion_preference(&mut self) {
        let mut enabled = 0i32;
        self.motion_enabled = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            ) != 0
        } && enabled != 0
            && self.config.animations;
    }

    pub fn navigate(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.history.reset_pointer();
            self.changed_tab = None;
            self.changed_switch = None;
            self.entered = Instant::now();
            if !self.busy {
                self.notice.clear();
            }
        }
    }

    pub fn set_busy(&mut self, busy: bool) {
        if busy && !self.busy {
            self.busy_since = Instant::now();
        }
        self.busy = busy;
    }

    pub fn page_animating(&self) -> bool {
        self.motion_enabled && self.entered.elapsed() < PAGE_TOTAL
    }

    pub fn motion_allowed(&self) -> bool {
        self.motion_enabled
    }

    pub fn button_alpha(&self, button: Button) -> u8 {
        if !self.motion_enabled || button.page().is_some() || button == ProfileLink {
            return 255;
        }
        let mut progress = self.progress(3);
        if self.page == Page::Settings && !SETTINGS_TABS.contains(&button) && button != Quit {
            if let Some(t) = self.changed_tab {
                progress = progress.min(eased(t, PAGE_MOTION));
            }
        }
        (255.0 * progress) as u8
    }

    /// The window and the small native child controls update independently.
    pub fn frame_targets(&self) -> (bool, u64) {
        if !self.motion_enabled {
            return (false, 0);
        }
        let entering = self.page_animating();
        let changing_tab = self.page == Page::Settings
            && self.changed_tab.is_some_and(|t| t.elapsed() < PAGE_MOTION);
        let meters = self.page == Page::Overview
            && (self.meters[0].changed.elapsed() < METER_MOTION || self.history.animating());
        let content = entering || changing_tab || self.busy || meters;
        let mut buttons = 0;
        if entering || changing_tab || self.switch_animating() {
            for (i, &b) in BUTTONS.iter().enumerate() {
                if (entering && b.page().is_none())
                    || (changing_tab && settings_buttons(self.settings_tab).contains(&b))
                    || (self.switch_animating()
                        && self.changed_switch.is_some_and(|(changed, _)| changed == b))
                {
                    buttons |= 1u64 << i;
                }
            }
        }
        (content, buttons)
    }

    #[cfg(test)]
    pub fn in_motion(&self) -> bool {
        self.frame_targets() != (false, 0)
    }

    pub fn set_metrics(&mut self, hb: &Heartbeat) {
        if let Some(sample) = hb.last() {
            self.sample_time = Some(sample.t);
            self.ram = (sample.ram_total_mb > 0).then_some((
                sample.ram_pct(),
                sample.ram_used_mb as f32 / 1024.0,
                sample.ram_total_mb as f32 / 1024.0,
            ));
            self.cpu = Some(sample.cpu_pct);
            self.gpu = sample.gpu.as_ref().and_then(|gpu| gpu.temp_c);
            self.gpu_name = sample
                .gpu
                .as_ref()
                .map(|g| g.name.replace("NVIDIA GeForce ", ""));
            self.gpu_power = sample.gpu.as_ref().and_then(|g| g.power_w);
            let targets = [sample.ram_pct(), sample.cpu_pct, self.gpu.unwrap_or(0.0)];
            for (meter, target) in self.meters.iter_mut().zip(targets) {
                let from = meter.value(self.motion_enabled);
                *meter = Meter {
                    from,
                    to: target,
                    changed: Instant::now(),
                };
            }
            self.history.update(hb);
        }
        self.warning = hb
            .warnings
            .back()
            .filter(|w| Utc::now() - w.t < chrono::Duration::minutes(30))
            .map(|warning| warning.text.clone());
    }

    pub fn set_notice(&mut self, result: std::io::Result<()>, success: &str) {
        self.error = result.is_err();
        self.notice = result
            .err()
            .map_or_else(|| success.into(), |e| e.to_string());
    }

    pub fn switch_animating(&self) -> bool {
        self.motion_enabled
            && self
                .changed_switch
                .is_some_and(|(_, t)| t.elapsed() < SWITCH_MOTION)
    }

    pub fn switch_changed(&mut self, button: Button) {
        self.changed_switch = Some((button, Instant::now()));
    }

    fn switch_state(&self, button: Button) -> Option<bool> {
        match button {
            Autostart if matches!(self.autostart, AutoStatus::On | AutoStatus::Off) => {
                Some(self.autostart == AutoStatus::On)
            }
            AutoRam => Some(self.config.auto_clean_ram),
            OpenCrash => Some(self.config.open_crash_details),
            Animations => Some(self.config.animations),
            _ => None,
        }
    }

    fn label(&self, button: Button) -> &'static str {
        if button == CustomProfile && self.preset.is_some() && self.config.custom.is_some() {
            return "Apply custom";
        }
        if let Some(p) = button.preset() {
            return if self.preset == Some(p) {
                "Active"
            } else {
                "Apply profile"
            };
        }
        match button {
            Temp | Browser => {
                let i = usize::from(button == Browser);
                if self.previews[i]
                    .as_ref()
                    .is_some_and(|(count, _)| *count > 0)
                {
                    "Delete files"
                } else {
                    button.label()
                }
            }
            Autostart => match self.autostart {
                AutoStatus::On => "Disable startup",
                AutoStatus::Off => "Enable startup",
                AutoStatus::BlockedInTaskManager | AutoStatus::Broken => "Repair startup",
            },
            AutoRam => {
                if self.config.auto_clean_ram {
                    "Disable auto optimization"
                } else {
                    "Enable auto optimization"
                }
            }
            OpenCrash => {
                if self.config.open_crash_details {
                    "Hide crash details on startup"
                } else {
                    "Show crash details on startup"
                }
            }
            Animations => {
                if self.config.animations {
                    "Disable animations"
                } else {
                    "Enable animations"
                }
            }
            _ => button.label(),
        }
    }

    fn content(&self, client: RECT) -> (i32, i32) {
        let width = client.right * 96 / self.dpi as i32;
        let margin = ((width - SIDEBAR - 1240) / 2).max(30);
        (SIDEBAR + margin, width - margin)
    }

    fn preset_cell(&self, client: RECT, index: usize) -> RECT {
        let (left, right) = self.content(client);
        let w = (right - left - 14) / 2;
        let x = left + (index as i32 % 2) * (w + 14);
        let y = 112 + (index as i32 / 2) * 176;
        rect(x, y, x + w, y + 162)
    }

    fn health_rect(&self, client: RECT, right: i32) -> RECT {
        let h = client.bottom * 96 / self.dpi as i32;
        rect(right - 158, h - 109, right - 18, h - 73)
    }

    pub fn buttons(&self, client: RECT) -> [Placement; BUTTONS.len()] {
        let (left, right) = self.content(client);
        BUTTONS.map(|button| {
            let position = if let Some(i) = NAV.iter().position(|b| *b == button) {
                let y = 136 + i as i32 * 48 + if i >= 3 { 48 } else { 0 };
                Some(rect(14, y, SIDEBAR - 14, y + 42))
            } else if let Some(p) = button.preset() {
                (self.page == Page::Presets).then(|| {
                    let index = presets::ALL.iter().position(|x| *x == p).unwrap_or(0);
                    let cell = self.preset_cell(client, index);
                    rect(
                        cell.right - 146,
                        cell.top + 122,
                        cell.right - 16,
                        cell.top + 152,
                    )
                })
            } else {
                match (button, self.page) {
                    (ProfileLink, _) => {
                        let h = client.bottom * 96 / self.dpi as i32;
                        Some(rect(14, h - 142, SIDEBAR - 14, h - 75))
                    }
                    (Optimize, Page::Overview) => Some(rect(right - 160, 29, right, 69)),
                    (LastReport, Page::Overview) if self.crash => {
                        Some(self.health_rect(client, right))
                    }
                    (HealthLink, Page::Overview) if !self.crash => {
                        Some(self.health_rect(client, right))
                    }
                    (b, Page::Overview) => self.chart_button(b, client),
                    (CustomProfile, Page::Presets) => Some(rect(right - 146, 494, right - 16, 528)),
                    (Temp, Page::Cleanup) => Some(rect(right - 170, 144, right - 18, 180)),
                    (Browser, Page::Cleanup) => Some(rect(right - 170, 256, right - 18, 292)),
                    (CleanRam, Page::Cleanup) => Some(rect(right - 330, 368, right - 178, 404)),
                    (FullRam, Page::Cleanup) => Some(rect(right - 170, 368, right - 18, 404)),
                    (Quit, Page::Settings) => Some(rect(right - 162, 34, right, 70)),
                    (_, Page::Settings) => {
                        let group = settings_buttons(self.settings_tab);
                        if let Some(i) = SETTINGS_TABS.iter().position(|&b| b == button) {
                            let x = left + i as i32 * 128;
                            Some(rect(x, 104, x + 120, 138))
                        } else {
                            group.iter().position(|&b| b == button).map(|i| {
                                let y = SETTINGS_TOP + i as i32 * SETTINGS_STEP + 23;
                                let width = if self.switch_state(button).is_some() {
                                    96
                                } else {
                                    162
                                };
                                rect(right - 18 - width, y, right - 18, y + 34)
                            })
                        }
                    }
                    (StatusReport, Page::Diagnostics) => {
                        Some(rect(right - 170, 136, right - 18, 172))
                    }
                    (LastReport, Page::Diagnostics) => {
                        Some(rect(right - 170, 230, right - 18, 266))
                    }
                    (History, Page::Diagnostics) => Some(rect(right - 170, 324, right - 18, 360)),
                    (Reports, Page::Diagnostics) => Some(rect(right - 170, 418, right - 18, 454)),
                    (Back, Page::Incidents) => Some(rect(left, 102, left + 96, 136)),
                    (ExportHistory, Page::Incidents) => {
                        Some(rect(right - 248, 102, right - 112, 136))
                    }
                    (RefreshHistory, Page::Incidents) => Some(rect(right - 104, 102, right, 136)),
                    _ => None,
                }
            };
            position.map(|pos| {
                let enabled = (!self.busy
                    || button.page().is_some()
                    || matches!(button, Autostart | AutoRam | Back))
                    && !(button.preset().is_some() && button.preset() == self.preset);
                (
                    scale_rect(pos, self.dpi),
                    self.label(button),
                    enabled && (button != GpuLine || self.history.has_gpu()),
                )
            })
        })
    }

    fn history_areas(&self, client: RECT) -> [RECT; 2] {
        let (left, right) = self.content(client);
        let split = left + (right - left) * 40 / 100;
        let bottom = client.bottom * 96 / self.dpi as i32 - 64;
        [
            rect(left, 148, split - 7, bottom),
            rect(split + 7, 148, right, bottom),
        ]
    }

    pub fn history_layout(&self, client: RECT) -> Option<[RECT; 2]> {
        (self.page == Page::Incidents).then(|| {
            self.history_areas(client).map(|b| {
                scale_rect(
                    rect(b.left + 14, b.top + 52, b.right - 14, b.bottom - 14),
                    self.dpi,
                )
            })
        })
    }

    fn primary(&self, button: Button) -> bool {
        button == self.settings_tab
            || matches!(button, Optimize | StatusReport | LastReport)
            || (matches!(button, Temp | Browser) && self.label(button) == "Delete files")
            || (button == Autostart && self.autostart != AutoStatus::On)
    }

    // Buttons

    pub unsafe fn paint_button(&self, item: &DRAWITEMSTRUCT, button: Button, hover: f32) {
        let dc = item.hDC;
        let area = item.rcItem;
        let (x, y) = (area.left as f32, area.top as f32);
        let (w, h) = (
            (area.right - area.left) as f32,
            (area.bottom - area.top) as f32,
        );
        let r = self.f(9);
        let pressed = item.itemState & ODS_SELECTED != 0;
        let disabled = item.itemState & ODS_DISABLED != 0;
        let focus = item.itemState & ODS_FOCUS != 0;
        fill(dc, area, button.surface());

        if LINES.contains(&button) || RANGES.contains(&button) {
            self.paint_chart_button(dc, area, button, if disabled { 0. } else { hover }, focus);
            return;
        }
        if button == ProfileLink {
            let c = Canvas {
                dc,
                dpi: self.dpi,
                oy: 0,
                fade: 1.,
            };
            c.boxed(
                rect(0, 0, SIDEBAR - 28, 67),
                12,
                blend(CARD, CARD_HI, hover),
                Some(if focus { BLUE } else { BORDER }),
            );
            let icon = self.preset.map_or(Icon::Tune, preset_icon);
            let col = self.preset.map_or(VIOLET, |p| {
                if p == Preset::Balanced {
                    BLUE
                } else {
                    preset_colors(p).0
                }
            });
            c.boxed(rect(12, 16, 46, 50), 9, blend(CARD, col, 0.12), None);
            c.icon(icon, 19, 23, 20, col);
            c.text(rect(58, 11, 166, 32), "Active profile", 12, 400, MUTED);
            c.text(
                rect(58, 31, 168, 55),
                self.preset.map_or("Custom", |p| p.name()),
                14,
                600,
                INK,
            );
            c.icon(Icon::Chevron, 160, 25, 17, blend(MUTED, INK, hover));
            return;
        }
        if let Some(on) = self.switch_state(button) {
            let t = match self.changed_switch {
                Some((b, start)) if b == button && self.motion_enabled => {
                    eased(start, SWITCH_MOTION)
                }
                _ => 1.0,
            };
            let offset = if on { t } else { 1.0 - t };
            let cy = y + h * 0.5;
            let left = x + w - self.f(49);
            let color = blend(rgb(67, 76, 96), ACCENT, offset);
            gfx::round_rect(
                dc,
                left,
                cy - self.f(12),
                self.f(46),
                self.f(24),
                self.f(12),
                Some(gfx::argb(color, 255)),
                None,
            );
            let radius = if pressed { 7.0 } else { 8.0 + hover };
            gfx::circle(
                dc,
                left + self.f(12) + offset * self.f(22),
                cy,
                self.f(1) * radius,
                gfx::argb(INK, 255),
            );
            let mut caption = area;
            caption.right -= px(56, self.dpi);
            label(
                dc,
                caption,
                &wide(if on { "On" } else { "Off" }),
                self.dpi,
                12,
                600,
                if on { ACCENT_TEXT } else { MUTED },
                DT_CENTER,
            );
            if focus {
                gfx::round_rect(
                    dc,
                    x,
                    y,
                    w,
                    h,
                    r,
                    None,
                    Some((gfx::argb(ACCENT2, 200), self.f(1))),
                );
            }
            return;
        }

        let nav = button.page();
        let active = nav == Some(self.page)
            || (nav == Some(Page::Diagnostics) && self.page == Page::Incidents);
        let active_preset = button.preset().is_some() && button.preset() == self.preset;
        let fg;
        if nav.is_some() {
            if active {
                gfx::round_rect(dc, x, y, w, h, r, Some(gfx::argb(ACCENT_SOFT, 255)), None);
                gfx::round_rect(
                    dc,
                    x + self.f(2),
                    y + h * 0.28,
                    self.f(3),
                    h * 0.44,
                    self.f(2),
                    Some(gfx::argb(ACCENT, 255)),
                    None,
                );
                fg = ACCENT_TEXT;
            } else if hover > 0.0 || pressed {
                let t = if pressed { 1.0 } else { hover };
                gfx::round_rect(
                    dc,
                    x,
                    y,
                    w,
                    h,
                    r,
                    Some(gfx::argb(blend(SIDEBAR_BG, CARD_HI, t), 255)),
                    None,
                );
                fg = blend(MUTED, INK, t);
            } else {
                fg = MUTED;
            }
        } else if active_preset {
            gfx::round_rect(
                dc,
                x,
                y,
                w,
                h,
                r,
                Some(gfx::argb(rgb(20, 46, 40), 255)),
                Some((gfx::argb(rgb(31, 92, 72), 255), 1.0)),
            );
            fg = GREEN;
        } else if disabled {
            gfx::round_rect(
                dc,
                x,
                y,
                w,
                h,
                r,
                Some(gfx::argb(rgb(26, 31, 43), 255)),
                Some((gfx::argb(BORDER, 255), 1.0)),
            );
            fg = FAINT;
        } else if self.primary(button) {
            let (c1, c2) = if pressed {
                (ACCENT_DEEP, ACCENT_DEEP)
            } else {
                (
                    blend(ACCENT, rgb(93, 162, 255), hover),
                    blend(ACCENT_DEEP, ACCENT, hover),
                )
            };
            gfx::round_rect_gradient(dc, x, y, w, h, r, gfx::argb(c1, 255), gfx::argb(c2, 255));
            fg = rgb(255, 255, 255);
        } else {
            let bg = if pressed {
                rgb(26, 31, 43)
            } else {
                blend(rgb(34, 39, 49), rgb(45, 53, 68), hover)
            };
            let border = if button == Quit {
                rgb(96, 46, 54)
            } else {
                BORDER
            };
            gfx::round_rect(
                dc,
                x,
                y,
                w,
                h,
                r,
                Some(gfx::argb(bg, 255)),
                Some((gfx::argb(border, 255), 1.0)),
            );
            fg = if button == Quit { RED } else { INK };
        }
        if focus && !active {
            gfx::round_rect(
                dc,
                x,
                y,
                w,
                h,
                r,
                None,
                Some((gfx::argb(ACCENT2, 200), self.f(2).max(1.5))),
            );
        }

        let mut text_area = area;
        let mut align = DT_CENTER;
        if let Some(icon) = button.icon() {
            let size = px(19, self.dpi);
            let ix = area.left + px(14, self.dpi);
            let iy = (area.top + area.bottom - size) / 2;
            icon.paint(dc, ix, iy, size, fg);
            text_area.left += px(44, self.dpi);
            align = DT_LEFT;
            if button == Diagnostics && self.crash {
                gfx::circle(
                    dc,
                    area.right as f32 - self.f(16),
                    (area.top + area.bottom) as f32 / 2.0,
                    self.f(4),
                    gfx::argb(RED, 255),
                );
            }
        } else if button == Optimize {
            let size = px(17, self.dpi);
            Icon::Zap.paint(dc, px(18, self.dpi), (area.bottom - size) / 2, size, fg);
            text_area.left += px(22, self.dpi);
        } else if button == HealthLink {
            let size = px(16, self.dpi);
            Icon::Arrow.paint(
                dc,
                area.right - px(32, self.dpi),
                (area.bottom - size) / 2,
                size,
                fg,
            );
            text_area.right -= px(21, self.dpi);
        } else if active_preset {
            let size = px(16, self.dpi);
            let text_w = px(58, self.dpi);
            let total = size + px(6, self.dpi) + text_w;
            let ix = (area.left + area.right - total) / 2;
            Icon::Check.paint(dc, ix, (area.top + area.bottom - size) / 2, size, GREEN);
            text_area.left = ix + size + px(6, self.dpi);
            align = DT_LEFT;
        }
        label(
            dc,
            text_area,
            &wide(self.label(button)),
            self.dpi,
            if nav.is_some() { 14 } else { 13 },
            if nav.is_some() && !active { 400 } else { 600 },
            fg,
            align,
        );
    }

    // Pages

    pub unsafe fn paint(&self, dc: HDC, client: RECT) {
        let canvas = Canvas {
            dc,
            dpi: self.dpi,
            oy: 0,
            fade: 1.0,
        };
        let (left, right) = self.content(client);
        let width = client.right * 96 / self.dpi as i32;
        let height = client.bottom * 96 / self.dpi as i32;
        fill(dc, client, BG);

        // Sidebar
        fill(
            dc,
            scale_rect(rect(0, 0, SIDEBAR, height), self.dpi),
            SIDEBAR_BG,
        );
        fill(
            dc,
            scale_rect(rect(SIDEBAR, 0, SIDEBAR + 1, height), self.dpi),
            BORDER,
        );
        let logo = BRAND.with(|logo| {
            let mut logo = logo.borrow_mut();
            let size = px(43, self.dpi);
            if logo.0 != size {
                if !logo.1.is_null() {
                    DestroyIcon(logo.1);
                }
                *logo = (
                    size,
                    super::make_hicon(size as u32, crate::appicon::Badge::None),
                );
            }
            *logo
        });
        DrawIconEx(
            dc,
            px(16, self.dpi),
            px(26, self.dpi),
            logo.1,
            logo.0,
            logo.0,
            0,
            null_mut(),
            DI_NORMAL,
        );
        canvas.text(rect(65, 24, SIDEBAR - 8, 68), "PC Protector", 19, 600, INK);
        canvas.boxed(rect(20, 88, SIDEBAR - 20, 89), 0, BORDER, None);
        canvas.text(
            rect(28, 108, SIDEBAR - 14, 126),
            "WORKSPACE",
            11,
            600,
            FAINT,
        );
        canvas.text(rect(28, 300, SIDEBAR - 14, 318), "SYSTEM", 11, 600, FAINT);
        let status_top = height - 56;
        canvas.boxed(
            rect(20, status_top, SIDEBAR - 20, status_top + 1),
            0,
            BORDER,
            None,
        );
        let (dot, state) = if self.crash {
            (RED, "Crash detected")
        } else if self.warning.is_some() {
            (ORANGE, "Warning")
        } else if self.sample_time.is_some() {
            (GREEN, "Monitoring")
        } else {
            (FAINT, "Starting…")
        };
        let t = self.meters[0].changed.elapsed().as_secs_f32() / METER_MOTION.as_secs_f32();
        if self.motion_enabled && self.page == Page::Overview && t < 1. {
            canvas.ring_alpha(28, height - 28, 5. + 6. * t, dot, ((1. - t) * 120.) as u8);
        }
        canvas.dot(28, height - 28, 4, dot);
        canvas.text(
            rect(41, height - 45, SIDEBAR - 65, height - 11),
            state,
            12,
            600,
            if dot == FAINT { MUTED } else { dot },
        );
        canvas.label(
            rect(SIDEBAR - 69, height - 45, SIDEBAR - 20, height - 11),
            concat!("v", env!("CARGO_PKG_VERSION")),
            12,
            400,
            FAINT,
            DT_RIGHT,
        );

        // Header
        let (title, subtitle) = match self.page {
            Page::Overview => ("Overview", "Live performance and system health"),
            Page::Presets => (
                "Profiles",
                "Choose how PC Protector monitors your computer.",
            ),
            Page::Cleanup => ("Cleanup", "Review temporary files or free up memory."),
            Page::Settings => (
                "Settings",
                "Manage startup, monitoring and personal preferences.",
            ),
            Page::Diagnostics => (
                "Diagnostics",
                "System reports, warnings and unexpected shutdowns",
            ),
            Page::Specs => ("System specs", "Hardware, Windows and storage details"),
            Page::Incidents => (
                "Crash history",
                "Select an event to see possible causes and next steps.",
            ),
        };
        let head = canvas.appear(self.progress(0));
        head.text(rect(left, 19, right, 58), title, 29, 600, INK);
        head.text(
            rect(
                left,
                57,
                if self.page == Page::Settings || self.page == Page::Overview {
                    right - 175
                } else {
                    right
                },
                79,
            ),
            subtitle,
            14,
            400,
            MUTED,
        );

        match self.page {
            Page::Overview => self.overview(&canvas, client),
            Page::Presets => self.presets(&canvas, client, left, right),
            Page::Cleanup => self.cleanup(&canvas, left, right),
            Page::Settings => self.settings(&canvas, left, right),
            Page::Diagnostics => self.diagnostics(&canvas, left, right),
            Page::Specs => self.specifications(&canvas, left, right),
            Page::Incidents => {
                let c = canvas.appear(self.progress(1));
                for (area, (heading, icon)) in self.history_areas(client).into_iter().zip([
                    ("Events · 30 days", Icon::Clock),
                    ("Diagnosis and next steps", Icon::Report),
                ]) {
                    c.card(area);
                    c.chip(area.left + 14, area.top + 12, 28, Icon::Clock == icon, icon);
                    c.text(
                        rect(
                            area.left + 52,
                            area.top + 12,
                            area.right - 14,
                            area.top + 40,
                        ),
                        heading,
                        14,
                        700,
                        INK,
                    );
                    c.boxed(
                        rect(
                            area.left + 14,
                            area.top + 46,
                            area.right - 14,
                            area.top + 47,
                        ),
                        0,
                        BORDER,
                        None,
                    );
                }
            }
        }

        // Footer
        let footer = height - 46;
        fill(
            dc,
            scale_rect(rect(SIDEBAR + 1, footer, width, footer + 1), self.dpi),
            BORDER,
        );
        let mut text_left = left;
        if !self.busy && self.notice.is_empty() {
            canvas.icon(Icon::Tray, left, footer + 15, 16, FAINT);
            text_left += 24;
            let info = self.sample_time.map_or("Waiting for data".into(), |t| {
                format!(
                    "Updated {}    ·    Every {} s",
                    t.with_timezone(&chrono::Local).format("%H:%M:%S"),
                    self.config.interval_secs
                )
            });
            canvas.label(
                rect(right - 210, footer + 4, right, height - 4),
                &info,
                12,
                400,
                FAINT,
                DT_RIGHT,
            );
        }
        if self.busy {
            let angle = if self.motion_enabled {
                self.busy_since.elapsed().as_secs_f32() * 300.0
            } else {
                0.0
            };
            canvas.spinner(left + 9, footer + 23, 7, angle);
            text_left += 26;
        }
        let (text, size, weight, color) = if !self.notice.is_empty() {
            (
                self.notice.as_str(),
                13,
                600,
                if self.error { RED } else { INK },
            )
        } else {
            (
                "Closing this window keeps PC Protector in the tray.",
                12,
                400,
                FAINT,
            )
        };
        canvas.text(
            rect(
                text_left,
                footer + 4,
                if self.notice.is_empty() {
                    right - 216
                } else {
                    right
                },
                height - 4,
            ),
            text,
            size,
            weight,
            color,
        );
    }

    /// Stagger the entrance of consecutive elements.
    fn progress(&self, index: u32) -> f32 {
        if !self.motion_enabled {
            return 1.0;
        }
        eased_after(self.entered, STAGGER * index, PAGE_MOTION)
    }

    fn f(&self, v: i32) -> f32 {
        v as f32 * self.dpi as f32 / 96.0
    }

    fn overview(&self, canvas: &Canvas, client: RECT) {
        let (x, right) = self.content(client);
        let height = client.bottom * 96 / self.dpi as i32;
        let width = (right - x - 28) / 3;
        let ram = self
            .ram
            .map_or("Waiting for data".into(), |(_, used, total)| {
                format!("{used:.1} / {total:.1} GB")
            });
        let cpu = format!("{} logical processors", self.threads);
        let gpu = match (&self.gpu_name, self.gpu_power) {
            (Some(name), Some(w)) => format!("{w:.0} W   ·   {name}"),
            (Some(name), _) => name.clone(),
            _ if self.sample_time.is_none() => "Waiting for data".into(),
            _ => "Sensor unavailable".into(),
        };
        let cards = [
            (
                "CPU usage",
                Icon::Chip,
                1,
                self.cpu,
                cpu,
                "%",
                (BLUE, rgb(70, 113, 251)),
            ),
            (
                "Memory",
                Icon::Memory,
                0,
                self.ram.map(|r| r.0),
                ram,
                "%",
                (VIOLET, rgb(138, 92, 246)),
            ),
            (
                "GPU temperature",
                Icon::Gpu,
                2,
                self.gpu,
                gpu,
                "°C",
                (MINT, rgb(19, 181, 157)),
            ),
        ];
        for (i, (title, icon, m, value, detail, unit, colors)) in cards.into_iter().enumerate() {
            let c = canvas.appear(self.progress(1 + i as u32));
            let left = x + (width + 14) * i as i32;
            let end = if i == 2 { right } else { left + width };
            let narrow = end - left < 242;
            let padding = if narrow { 16 } else { 20 };
            let tx = left + padding;
            c.card(rect(left, 98, end, 240));
            let available = value.is_some();
            let current = self.meters[m].value(self.motion_enabled);
            let color = if available { colors.0 } else { FAINT };
            let r = if narrow { 26 } else { 32 };
            let cx = end - padding - r;
            let cy = 165;
            c.gauge(
                cx,
                cy,
                r,
                if available { current / 100. } else { 0. },
                colors,
            );
            let size = if narrow { 23 } else { 26 };
            c.icon(icon, cx - size / 2, cy - size / 2, size, color);
            c.text(rect(tx, 113, end - 10, 137), title, 14, 600, MUTED);
            let number = if available {
                format!("{current:.0}{unit}")
            } else {
                "—".to_string()
            };
            c.text(
                rect(tx, 139, cx - r - 3, 188),
                &number,
                if narrow { 31 } else { 36 },
                600,
                INK,
            );
            c.text(rect(tx, 199, end - 12, 224), &detail, 13, 400, MUTED);
        }
        self.history_chart(canvas, client);
        let c = canvas.appear(self.progress(5));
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
                    "Auto RAM optimization at {:.0}%.",
                    self.config.auto_clean_threshold
                )
            } else {
                "Automatic RAM optimization is off.".into()
            };
            (
                "System running normally",
                format!("No recent warnings. {mode}"),
                GREEN,
                Icon::Shield,
            )
        };
        let y = height - 130;
        c.card(rect(x, y, right, height - 52));
        c.boxed(
            rect(x + 20, y + 19, x + 60, y + 59),
            12,
            blend(CARD, color, 0.12),
            None,
        );
        c.icon(icon, x + 28, y + 27, 24, color);
        c.text(
            rect(x + 76, y + 14, right - 162, y + 39),
            heading,
            16,
            600,
            INK,
        );
        c.text(
            rect(x + 76, y + 39, right - 162, y + 62),
            &detail,
            13,
            400,
            MUTED,
        );
    }

    fn presets(&self, canvas: &Canvas, client: RECT, _left: i32, right: i32) {
        for (i, p) in presets::ALL.into_iter().enumerate() {
            let c = canvas.appear(self.progress(1 + i as u32));
            let cell = self.preset_cell(client, i);
            let active = self.preset == Some(p);
            c.boxed(cell, 14, CARD, Some(if active { ACCENT } else { BORDER }));
            let (c1, c2) = preset_colors(p);
            c.gradient(
                rect(cell.left + 16, cell.top + 16, cell.left + 56, cell.top + 56),
                12,
                c1,
                c2,
            );
            c.icon(
                preset_icon(p),
                cell.left + 25,
                cell.top + 25,
                22,
                rgb(255, 255, 255),
            );
            let badge = if !active && p == Preset::Hunter && self.hunter_recommended {
                Some(("SUGGESTED", ORANGE, rgb(56, 42, 14)))
            } else {
                None
            };
            let name_end = if badge.is_some() {
                cell.right - 104
            } else {
                cell.right - 16
            };
            c.text(
                rect(cell.left + 68, cell.top + 16, name_end, cell.top + 40),
                p.name(),
                17,
                700,
                INK,
            );
            c.text(
                rect(
                    cell.left + 68,
                    cell.top + 38,
                    cell.right - 16,
                    cell.top + 58,
                ),
                p.tagline(),
                12,
                400,
                MUTED,
            );
            if let Some((text, fg, bg)) = badge {
                c.boxed(
                    rect(
                        cell.right - 96,
                        cell.top + 18,
                        cell.right - 16,
                        cell.top + 40,
                    ),
                    11,
                    bg,
                    None,
                );
                c.label(
                    rect(
                        cell.right - 96,
                        cell.top + 18,
                        cell.right - 16,
                        cell.top + 40,
                    ),
                    text,
                    10,
                    700,
                    fg,
                    DT_CENTER,
                );
            }
            for (j, line) in p.details().iter().enumerate() {
                let y = cell.top + 64 + j as i32 * 18;
                let end = cell.right - 16;
                c.dot(cell.left + 22, y + 9, 2, c1);
                c.text(rect(cell.left + 32, y, end, y + 18), line, 12, 400, INK);
            }
        }
        let c = canvas.appear(self.progress(5));
        let x = self.content(client).0;
        c.row(
            rect(x, 474, right, 548),
            if self.preset.is_none() {
                "Custom profile · Active"
            } else {
                "Custom profile"
            },
            if self.preset.is_some() && self.config.custom.is_some() {
                "Restore your saved monitoring preferences."
            } else {
                "Choose your own sampling interval and alerts."
            },
            162,
            Icon::Tune,
        );
    }

    fn specifications(&self, canvas: &Canvas, left: i32, right: i32) {
        let Some(specs) = &self.specs else {
            let c = canvas.appear(self.progress(1));
            c.spinner(
                left + 10,
                132,
                8,
                self.busy_since.elapsed().as_secs_f32() * 360.0,
            );
            c.text(
                rect(left + 30, 118, right, 146),
                "Reading system information…",
                15,
                600,
                MUTED,
            );
            return;
        };
        let cell = (right - left - 14) / 2;
        let icons = [
            Icon::Chip,
            Icon::Memory,
            Icon::Screen,
            Icon::Disk,
            Icon::Windows,
            Icon::Board,
        ];
        for (index, (spec, icon)) in specs.iter().zip(icons).enumerate() {
            let c = canvas.appear(self.progress(1 + index as u32));
            let x = left + (index as i32 % 2) * (cell + 14);
            let y = 112 + (index as i32 / 2) * 130;
            let end = x + cell;
            c.card(rect(x, y, end, y + 118));
            c.chip(x + 16, y + 16, 32, false, icon);
            c.text(
                rect(x + 58, y + 18, end - 16, y + 46),
                spec.title,
                13,
                600,
                MUTED,
            );
            c.text(
                rect(x + 18, y + 54, end - 16, y + 82),
                &spec.value,
                17,
                700,
                INK,
            );
            c.text(
                rect(x + 18, y + 84, end - 16, y + 104),
                &spec.detail,
                12,
                400,
                MUTED,
            );
        }
    }

    fn cleanup(&self, canvas: &Canvas, x: i32, right: i32) {
        let cards = [
            (
                "Temporary app files",
                "Files in your Windows Temp folder older than two days.",
                Icon::Folder,
            ),
            (
                "Browser cache",
                "Older cache files from Chrome, Edge, Brave and Firefox.",
                Icon::Globe,
            ),
        ];
        for (i, (title, description, icon)) in cards.into_iter().enumerate() {
            let c = canvas.appear(self.progress(1 + i as u32));
            let y = 112 + i as i32 * 112;
            c.row(rect(x, y, right, y + 100), title, description, 186, icon);
            if let Some((count, bytes)) = &self.previews[i] {
                c.text(
                    rect(x + 66, y + 73, right - 186, y + 96),
                    &format!("{count} files · {bytes}"),
                    12,
                    700,
                    ACCENT2,
                );
            }
        }
        let c = canvas.appear(self.progress(3));
        c.row(
            rect(x, 336, right, 436),
            "Memory",
            "Deep clean also clears standby RAM.",
            346,
            Icon::Memory,
        );
    }

    pub fn select_settings(&mut self, tab: Button) {
        if self.settings_tab != tab {
            self.settings_tab = tab;
            self.notice.clear();
            self.changed_tab = Some(Instant::now());
        }
    }

    fn settings(&self, canvas: &Canvas, x: i32, right: i32) {
        let cfg = &self.config;
        for (i, button) in settings_buttons(self.settings_tab).into_iter().enumerate() {
            let (title, detail, icon) = match button {
                Autostart => (
                    "Start with Windows",
                    self.autostart.describe().to_string(),
                    Icon::Windows,
                ),
                AutoRam => (
                    "Automatic RAM optimization",
                    if cfg.auto_clean_ram {
                        format!(
                            "On · after three readings at or above {:.0}%.",
                            cfg.auto_clean_threshold
                        )
                    } else {
                        "Off · run optimization on demand.".into()
                    },
                    Icon::Spark,
                ),
                OpenCrash => (
                    "Open crash details",
                    if cfg.open_crash_details {
                        "On · show the diagnosis after an unexpected restart."
                    } else {
                        "Off · save reports without opening the window."
                    }
                    .into(),
                    Icon::Report,
                ),
                Animations => (
                    "Interface animations",
                    if !cfg.animations {
                        "Off · show all changes immediately."
                    } else if self.motion_enabled {
                        "On · smooth transitions for pages, charts and gauges."
                    } else {
                        "On · paused by Windows animation preferences."
                    }
                    .into(),
                    Icon::Layers,
                ),
                Interval => (
                    "Sampling interval",
                    format!(
                        "Every {} s · longer intervals use fewer resources.",
                        cfg.interval_secs
                    ),
                    Icon::Clock,
                ),
                Retention => (
                    "Reading history",
                    format!(
                        "{} min · {} readings kept in memory.",
                        cfg.history_minutes,
                        cfg.sample_capacity()
                    ),
                    Icon::Pulse,
                ),
                EventCheck => (
                    "Hardware event checks",
                    format!("Check the Windows log every {} s.", cfg.hw_check_secs),
                    Icon::Search,
                ),
                Threshold => (
                    "RAM optimization threshold",
                    format!(
                        "{:.0}% usage · applies when automatic optimization is on.",
                        cfg.auto_clean_threshold
                    ),
                    Icon::Memory,
                ),
                RamAlert => (
                    "Memory usage",
                    format!("Warn at {:.0}% RAM usage.", cfg.ram_warn),
                    Icon::Memory,
                ),
                GpuAlert => (
                    "GPU temperature",
                    format!(
                        "Warn at {:.0} °C when a GPU sensor is available.",
                        cfg.gpu_temp_warn
                    ),
                    Icon::Screen,
                ),
                CpuAlert => (
                    "ACPI temperature",
                    format!(
                        "Warn at {:.0} °C when a sensor is available.",
                        cfg.cpu_temp_warn
                    ),
                    Icon::Chip,
                ),
                BatteryAlert => (
                    "Low battery",
                    format!("Warn at {}% or less while on battery.", cfg.battery_warn),
                    Icon::Power,
                ),
                _ => unreachable!(),
            };
            let p = match self.changed_tab {
                Some(t) if self.motion_enabled => eased(t, PAGE_MOTION),
                _ => self.progress(1 + i as u32),
            };
            let c = canvas.appear(p);
            let y = SETTINGS_TOP + i as i32 * SETTINGS_STEP;
            c.row(rect(x, y, right, y + 80), title, &detail, 196, icon);
        }
    }

    fn diagnostics(&self, canvas: &Canvas, x: i32, right: i32) {
        let rows = [
            (
                "System status",
                "Open current readings, charts and top processes in your browser.",
                Icon::Pulse,
            ),
            (
                "Latest crash",
                "Read the diagnosis and suggested checks in the app.",
                Icon::Report,
            ),
            (
                "Crash history",
                "Browse Windows events from the past 30 days.",
                Icon::Clock,
            ),
            ("Saved reports", "Browse local HTML reports.", Icon::Folder),
        ];
        for (i, (title, description, icon)) in rows.into_iter().enumerate() {
            let c = canvas.appear(self.progress(1 + i as u32));
            let y = 112 + i as i32 * 94;
            c.row(rect(x, y, right, y + 84), title, description, 186, icon);
            if i == 1 && self.crash {
                c.dot(x + 54, y + 24, 5, RED);
            }
        }
    }
}

// Drawing helpers

#[derive(Clone, Copy)]
struct Canvas {
    dc: HDC,
    dpi: u32,
    /// Vertical offset during the entrance transition.
    oy: i32,
    /// 0 blends into the background, 1 shows the full color.
    fade: f32,
}

impl Canvas {
    fn appear(&self, p: f32) -> Canvas {
        Canvas {
            oy: ((1.0 - p) * 5.0).round() as i32,
            fade: p,
            ..*self
        }
    }

    fn col(&self, c: u32) -> u32 {
        if self.fade >= 1.0 {
            c
        } else {
            blend(BG, c, self.fade)
        }
    }

    fn f(&self, v: i32) -> f32 {
        v as f32 * self.dpi as f32 / 96.0
    }

    fn rf(&self, a: RECT) -> (f32, f32, f32, f32) {
        let y = a.top + self.oy;
        (
            self.f(a.left),
            self.f(y),
            self.f(a.right - a.left),
            self.f(a.bottom - a.top),
        )
    }

    fn boxed(&self, area: RECT, radius: i32, bg: u32, stroke: Option<u32>) {
        let (x, y, w, h) = self.rf(area);
        unsafe {
            gfx::round_rect(
                self.dc,
                x,
                y,
                w,
                h,
                self.f(radius),
                Some(gfx::argb(self.col(bg), 255)),
                stroke.map(|s| (gfx::argb(self.col(s), 255), 1.0)),
            )
        };
    }

    fn card(&self, area: RECT) {
        self.boxed(area, 14, CARD, Some(BORDER));
    }

    fn gradient(&self, area: RECT, radius: i32, c1: u32, c2: u32) {
        let (x, y, w, h) = self.rf(area);
        unsafe {
            gfx::round_rect_gradient(
                self.dc,
                x,
                y,
                w,
                h,
                self.f(radius),
                gfx::argb(self.col(c1), 255),
                gfx::argb(self.col(c2), 255),
            )
        };
    }

    /// Draw the icon tile.
    fn chip(&self, x: i32, y: i32, size: i32, strong: bool, icon: Icon) {
        let area = rect(x, y, x + size, y + size);
        if strong {
            self.gradient(area, 8, ACCENT, ACCENT2);
        } else {
            self.boxed(area, 8, ACCENT_SOFT, None);
        }
        let inner = size * 2 / 3;
        let color = if strong {
            rgb(255, 255, 255)
        } else {
            ACCENT_TEXT
        };
        self.icon(
            icon,
            x + (size - inner) / 2,
            y + (size - inner) / 2,
            inner,
            color,
        );
    }

    fn icon(&self, icon: Icon, x: i32, y: i32, size: i32, color: u32) {
        unsafe {
            icon.paint(
                self.dc,
                px(x, self.dpi),
                px(y + self.oy, self.dpi),
                px(size, self.dpi),
                self.col(color),
            )
        };
    }

    fn dot(&self, cx: i32, cy: i32, r: i32, color: u32) {
        unsafe {
            gfx::circle(
                self.dc,
                self.f(cx),
                self.f(cy + self.oy),
                self.f(r),
                gfx::argb(self.col(color), 255),
            )
        };
    }

    fn ring_alpha(&self, cx: i32, cy: i32, r: f32, color: u32, alpha: u8) {
        let s = self.dpi as f32 / 96.0;
        unsafe {
            gfx::ring(
                self.dc,
                cx as f32 * s,
                (cy + self.oy) as f32 * s,
                r * s,
                gfx::argb(color, alpha),
                1.5 * s,
            )
        };
    }

    fn gauge(&self, cx: i32, cy: i32, r: i32, ratio: f32, (c1, c2): (u32, u32)) {
        let (fx, fy, fr, w) = (self.f(cx), self.f(cy + self.oy), self.f(r), self.f(7));
        unsafe {
            gfx::arc(
                self.dc,
                fx,
                fy,
                fr,
                -90.0,
                360.0,
                gfx::argb(self.col(rgb(43, 49, 61)), 255),
                w,
            );
            gfx::arc_gradient(
                self.dc,
                fx,
                fy,
                fr,
                -90.0,
                360.0 * ratio.clamp(0.0, 1.0),
                gfx::argb(self.col(c1), 255),
                gfx::argb(self.col(c2), 255),
                w,
            );
        }
    }

    fn spinner(&self, cx: i32, cy: i32, r: i32, angle: f32) {
        unsafe {
            gfx::ring(
                self.dc,
                self.f(cx),
                self.f(cy + self.oy),
                self.f(r),
                gfx::argb(BORDER, 255),
                self.f(2),
            );
            gfx::arc(
                self.dc,
                self.f(cx),
                self.f(cy + self.oy),
                self.f(r),
                angle % 360.0,
                100.0,
                gfx::argb(ACCENT2, 255),
                self.f(2),
            );
        }
    }

    fn text(&self, area: RECT, text: &str, size: i32, weight: i32, color: u32) {
        self.label(area, text, size, weight, color, DT_LEFT);
    }

    fn label(&self, area: RECT, text: &str, size: i32, weight: i32, color: u32, align: u32) {
        let area = rect(
            area.left,
            area.top + self.oy,
            area.right,
            area.bottom + self.oy,
        );
        unsafe {
            label(
                self.dc,
                scale_rect(area, self.dpi),
                &wide(text),
                self.dpi,
                size,
                weight,
                self.col(color),
                align,
            )
        };
    }

    fn row(&self, area: RECT, heading: &str, detail: &str, action_width: i32, icon: Icon) {
        self.card(area);
        let mid = (area.top + area.bottom) / 2
            - if area.bottom - area.top == 100 && icon != Icon::Memory {
                6
            } else {
                0
            };
        self.chip(area.left + 18, mid - 18, 36, false, icon);
        self.text(
            rect(area.left + 66, mid - 22, area.right - action_width, mid + 2),
            heading,
            16,
            600,
            INK,
        );
        self.text(
            rect(area.left + 66, mid + 2, area.right - action_width, mid + 24),
            detail,
            13,
            400,
            MUTED,
        );
    }
}

pub fn px(amount: i32, dpi: u32) -> i32 {
    (amount * dpi as i32 + 48) / 96
}

pub fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn scale_rect(area: RECT, dpi: u32) -> RECT {
    rect(
        px(area.left, dpi),
        px(area.top, dpi),
        px(area.right, dpi),
        px(area.bottom, dpi),
    )
}

pub const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

pub fn blend(start: u32, end: u32, progress: f32) -> u32 {
    let mix = |shift: u32| {
        let from = ((start >> shift) & 255) as f32;
        let to = ((end >> shift) & 255) as f32;
        (from + (to - from) * progress.clamp(0.0, 1.0)).round() as u32
    };
    rgb(mix(0), mix(8), mix(16))
}

pub unsafe fn fill(dc: HDC, rect: RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(dc, &rect, brush);
    DeleteObject(brush);
}

pub unsafe fn font(dpi: u32, size: i32, weight: i32) -> HFONT {
    CreateFontW(
        -px(size, dpi),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        CLEARTYPE_QUALITY as u32,
        0,
        wide("Segoe UI").as_ptr(),
    )
}

// Reuse the small, fixed set of fonts while the dashboard is open.
#[derive(Default)]
struct FontCache(Vec<(u32, i32, i32, HFONT)>);

impl Drop for FontCache {
    fn drop(&mut self) {
        for (_, _, _, handle) in self.0.drain(..) {
            unsafe {
                DeleteObject(handle);
            }
        }
    }
}

thread_local! {
    static FONTS: std::cell::RefCell<FontCache> = Default::default();
}

pub fn release_fonts() {
    FONTS.with(|cache| *cache.borrow_mut() = FontCache::default());
}

unsafe fn with_font(dc: HDC, dpi: u32, size: i32, weight: i32, color: u32, draw: impl FnOnce()) {
    let font = FONTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache
            .0
            .iter()
            .find(|f| (f.0, f.1, f.2) == (dpi, size, weight))
        {
            return entry.3;
        }
        let handle = font(dpi, size, weight);
        if !handle.is_null() {
            cache.0.push((dpi, size, weight, handle));
        }
        handle
    });
    let previous = if font.is_null() {
        null_mut()
    } else {
        SelectObject(dc, font)
    };
    let old_color = SetTextColor(dc, color);
    let old_mode = SetBkMode(dc, TRANSPARENT as i32);
    draw();
    SetBkMode(dc, old_mode);
    SetTextColor(dc, old_color);
    if !previous.is_null() {
        SelectObject(dc, previous);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn label(
    dc: HDC,
    mut area: RECT,
    text: &[u16],
    dpi: u32,
    size: i32,
    weight: i32,
    color: u32,
    align: u32,
) {
    with_font(dc, dpi, size, weight, color, || {
        DrawTextW(
            dc,
            text.as_ptr(),
            (text.len() - 1) as i32,
            &mut area,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | align,
        );
    });
}
