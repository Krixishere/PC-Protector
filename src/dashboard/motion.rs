//! Redraw only the animated controls. Keep the native layout stable between frames.
use super::*;

type Targets = (bool, u64);
const IDLE: Targets = (false, 0);
const HOVER_DURATION: Duration = Duration::from_millis(130);
const FRAME_MS: u32 = 15;

#[derive(Clone, Copy)]
struct Fade {
    start: Instant,
    from: f32,
    to: f32,
}

impl Fade {
    fn value(self) -> f32 {
        let t = (self.start.elapsed().as_secs_f32() / HOVER_DURATION.as_secs_f32()).min(1.0);
        self.from + (self.to - self.from) * (1.0 - (1.0 - t).powi(3))
    }
}

thread_local! {
    static LAST: Cell<Targets> = const { Cell::new(IDLE) };
    static FADES: RefCell<[Option<Fade>; BUTTONS.len()]> = const { RefCell::new([None; BUTTONS.len()]) };
    static WINDOW: RefCell<Option<Buffer>> = const { RefCell::new(None) };
    static CONTROL: RefCell<Option<Buffer>> = const { RefCell::new(None) };
}

fn hover_mask() -> u64 {
    FADES.with(|fades| {
        let mut mask = 0;
        for (i, fade) in fades.borrow_mut().iter_mut().enumerate() {
            if let Some(f) = fade {
                if f.start.elapsed() < HOVER_DURATION {
                    mask |= 1 << i;
                } else {
                    *fade = None;
                }
            }
        }
        mask
    })
}

pub(super) unsafe fn hover(control: HWND, index: usize, active: bool) {
    let enabled = VIEW.with(|v| v.borrow().as_ref().is_some_and(View::motion_allowed));
    if enabled && index < BUTTONS.len() {
        let to = f32::from(u8::from(active));
        FADES.with(|fades| {
            let mut fades = fades.borrow_mut();
            let from = fades[index].map_or(1.0 - to, Fade::value);
            fades[index] = Some(Fade {
                start: Instant::now(),
                from,
                to,
            });
        });
        schedule(GetParent(control), LAST.with(Cell::get));
    }
    InvalidateRect(control, null(), 0);
}

pub(super) unsafe fn schedule(hwnd: HWND, (content, controls): Targets) {
    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return;
    }
    let targets = (content, controls | hover_mask());
    let prev = LAST.with(|last| last.replace(targets));
    if targets == IDLE {
        KillTimer(hwnd, MOTION_TIMER);
    } else if prev == IDLE && SetTimer(hwnd, MOTION_TIMER, FRAME_MS, None) == 0 {
        LAST.with(|last| last.set(IDLE));
    }
}

pub(super) unsafe fn tick(hwnd: HWND) {
    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        pause(hwnd);
        return;
    }
    let (content, controls) = VIEW.with(|v| v.borrow().as_ref().map_or(IDLE, View::frame_targets));
    let next = (content, controls | hover_mask());
    let prev = LAST.with(|last| last.replace(next));
    // Include the preceding targets so each transition paints its exact final value.
    if prev.0 || next.0 {
        InvalidateRect(hwnd, null(), 0);
    }
    let mut dirty = prev.1 | next.1;
    while dirty != 0 {
        let control = GetDlgItem(hwnd, dirty.trailing_zeros() as i32 + 1);
        if !control.is_null() && IsWindowVisible(control) != 0 {
            InvalidateRect(control, null(), 0);
        }
        dirty &= dirty - 1;
    }
    if next == IDLE {
        KillTimer(hwnd, MOTION_TIMER);
    }
}

pub(super) unsafe fn pause(hwnd: HWND) {
    KillTimer(hwnd, MOTION_TIMER);
    LAST.with(|last| last.set(IDLE));
    HOVER.with(|h| h.set(None));
    FADES.with(|f| f.borrow_mut().fill(None));
    WINDOW.with(|b| b.borrow_mut().take());
    CONTROL.with(|b| b.borrow_mut().take());
    view::release_fonts();
}

struct Buffer {
    dc: HDC,
    bitmap: HBITMAP,
    original: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.original);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Buffer {
    unsafe fn acquire(
        slot: &mut Option<Self>,
        dest: HDC,
        area: RECT,
        grow_only: bool,
    ) -> Option<HDC> {
        let (width, height) = (area.right, area.bottom);
        if width <= 0 || height <= 0 {
            return None;
        }
        if let Some(b) = slot {
            if (width == b.width && height == b.height)
                || (grow_only && width <= b.width && height <= b.height)
            {
                return Some(b.dc);
            }
        }
        let dc = CreateCompatibleDC(dest);
        if dc.is_null() {
            return None;
        }
        let bitmap = CreateCompatibleBitmap(dest, width, height);
        if bitmap.is_null() {
            DeleteDC(dc);
            return None;
        }
        let original = SelectObject(dc, bitmap);
        *slot = Some(Self {
            dc,
            bitmap,
            original,
            width,
            height,
        });
        Some(dc)
    }
}

pub(super) unsafe fn paint_window(view: &View, dest: HDC, client: RECT) {
    WINDOW.with(|b| {
        let Some(dc) = Buffer::acquire(&mut b.borrow_mut(), dest, client, false) else {
            return view.paint(dest, client);
        };
        view.paint(dc, client);
        BitBlt(dest, 0, 0, client.right, client.bottom, dc, 0, 0, SRCCOPY);
    });
}

pub(super) unsafe fn paint_button(
    view: &View,
    item: &DRAWITEMSTRUCT,
    button: Button,
    index: usize,
) {
    let hovered = HOVER.with(Cell::get) == Some(index);
    let hover = FADES.with(|f| {
        f.borrow()[index]
            .filter(|_| view.motion_allowed())
            .map_or(f32::from(u8::from(hovered)), Fade::value)
    });
    CONTROL.with(|b| {
        let area = item.rcItem;
        let Some(dc) = Buffer::acquire(&mut b.borrow_mut(), item.hDC, area, true) else {
            return view.paint_button(item, button, hover);
        };
        let mut buffered = *item;
        buffered.hDC = dc;
        view.paint_button(&buffered, button, hover);
        let alpha = view.button_alpha(button);
        if alpha < 255 {
            let base = view::blend(view::BG, button.surface(), alpha as f32 / 255.0);
            view::fill(item.hDC, area, base);
            let blend = BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: 0,
            };
            if GdiAlphaBlend(
                item.hDC,
                0,
                0,
                area.right,
                area.bottom,
                dc,
                0,
                0,
                area.right,
                area.bottom,
                blend,
            ) != 0
            {
                return;
            }
        }
        BitBlt(item.hDC, 0, 0, area.right, area.bottom, dc, 0, 0, SRCCOPY);
    });
}
