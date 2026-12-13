//! Draw antialiased shapes with Windows GDI+.
//! GDI renders ClearType text, so each drawing call manages
//! the lifetime of its own GDI+ Graphics object.

use std::ptr::null_mut;
use std::sync::Once;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::GdiPlus::*;

static START: Once = Once::new();

pub fn startup() {
    START.call_once(|| unsafe {
        let mut input: GdiplusStartupInput = std::mem::zeroed();
        input.GdiplusVersion = 1;
        let mut token = 0usize;
        GdiplusStartup(&mut token, &input, null_mut());
    });
}

/// Convert a COLORREF and alpha byte to GDI+ ARGB.
pub fn argb(color: u32, alpha: u8) -> u32 {
    ((alpha as u32) << 24) | ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff)
}

struct G(*mut GpGraphics);

impl G {
    unsafe fn new(dc: HDC) -> Option<G> {
        let mut g = null_mut();
        if GdipCreateFromHDC(dc, &mut g) != 0 || g.is_null() {
            return None;
        }
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        Some(G(g))
    }
}

impl Drop for G {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.0);
        }
    }
}

struct Path(*mut GpPath);

impl Path {
    unsafe fn new() -> Option<Path> {
        let mut p = null_mut();
        if GdipCreatePath(FillModeAlternate, &mut p) != 0 || p.is_null() {
            return None;
        }
        Some(Path(p))
    }

    unsafe fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
        let p = Path::new()?;
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        if r < 0.5 {
            GdipAddPathRectangle(p.0, x, y, w, h);
        } else {
            let d = r * 2.0;
            GdipAddPathArc(p.0, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(p.0, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(p.0, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p.0, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p.0);
        }
        Some(p)
    }
}

impl Drop for Path {
    fn drop(&mut self) {
        unsafe {
            GdipDeletePath(self.0);
        }
    }
}

struct Brush(*mut GpBrush);

impl Brush {
    unsafe fn solid(color: u32) -> Option<Brush> {
        let mut b = null_mut();
        if GdipCreateSolidFill(color, &mut b) != 0 || b.is_null() {
            return None;
        }
        Some(Brush(b as *mut GpBrush))
    }

    unsafe fn linear(x1: f32, y1: f32, x2: f32, y2: f32, c1: u32, c2: u32) -> Option<Brush> {
        let p1 = PointF { X: x1, Y: y1 };
        let p2 = PointF { X: x2, Y: y2 };
        let mut b = null_mut();
        if GdipCreateLineBrush(&p1, &p2, c1, c2, WrapModeTileFlipXY, &mut b) != 0 || b.is_null() {
            return None;
        }
        Some(Brush(b as *mut GpBrush))
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteBrush(self.0);
        }
    }
}

struct Pen(*mut GpPen);

impl Pen {
    unsafe fn new(color: u32, width: f32) -> Option<Pen> {
        let mut p = null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut p) != 0 || p.is_null() {
            return None;
        }
        GdipSetPenStartCap(p, LineCapRound);
        GdipSetPenEndCap(p, LineCapRound);
        GdipSetPenLineJoin(p, LineJoinRound);
        Some(Pen(p))
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        unsafe {
            GdipDeletePen(self.0);
        }
    }
}

/// Rounded rectangle with optional outline.
pub unsafe fn round_rect(
    dc: HDC,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    fill: Option<u32>,
    stroke: Option<(u32, f32)>,
) {
    let Some(g) = G::new(dc) else { return };
    if let Some(fill) = fill {
        if let (Some(p), Some(b)) = (Path::rounded(x, y, w, h, r), Brush::solid(fill)) {
            GdipFillPath(g.0, b.0, p.0);
        }
    }
    if let Some((color, width)) = stroke {
        let inset = width / 2.0;
        if let (Some(p), Some(pen)) = (
            Path::rounded(
                x + inset,
                y + inset,
                w - width,
                h - width,
                (r - inset).max(0.0),
            ),
            Pen::new(color, width),
        ) {
            GdipDrawPath(g.0, pen.0, p.0);
        }
    }
}

/// Rounded rectangle with a diagonal gradient.
pub unsafe fn round_rect_gradient(
    dc: HDC,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    c1: u32,
    c2: u32,
) {
    let Some(g) = G::new(dc) else { return };
    if let (Some(p), Some(b)) = (
        Path::rounded(x, y, w, h, r),
        Brush::linear(x, y, x + w, y + h, c1, c2),
    ) {
        GdipFillPath(g.0, b.0, p.0);
    }
}

pub unsafe fn circle(dc: HDC, cx: f32, cy: f32, r: f32, color: u32) {
    let Some(g) = G::new(dc) else { return };
    if let Some(b) = Brush::solid(color) {
        GdipFillEllipse(g.0, b.0, cx - r, cy - r, r * 2.0, r * 2.0);
    }
}

pub unsafe fn ring(dc: HDC, cx: f32, cy: f32, r: f32, color: u32, width: f32) {
    arc(dc, cx, cy, r, 0.0, 360.0, color, width);
}

/// Angles start at three o'clock and increase clockwise in degrees.
pub unsafe fn arc(
    dc: HDC,
    cx: f32,
    cy: f32,
    r: f32,
    start: f32,
    sweep: f32,
    color: u32,
    width: f32,
) {
    if sweep.abs() < 0.1 {
        return;
    }
    let Some(g) = G::new(dc) else { return };
    if let Some(pen) = Pen::new(color, width) {
        GdipDrawArc(g.0, pen.0, cx - r, cy - r, r * 2.0, r * 2.0, start, sweep);
    }
}

/// Arc with a horizontal gradient.
pub unsafe fn arc_gradient(
    dc: HDC,
    cx: f32,
    cy: f32,
    r: f32,
    start: f32,
    sweep: f32,
    c1: u32,
    c2: u32,
    width: f32,
) {
    if sweep.abs() < 0.1 {
        return;
    }
    let Some(g) = G::new(dc) else { return };
    let Some(brush) = Brush::linear(cx - r, cy - r, cx + r, cy + r, c1, c2) else {
        return;
    };
    let mut pen = null_mut();
    if GdipCreatePen2(brush.0, width, UnitPixel, &mut pen) != 0 || pen.is_null() {
        return;
    }
    let pen = Pen(pen);
    GdipSetPenStartCap(pen.0, LineCapRound);
    GdipSetPenEndCap(pen.0, LineCapRound);
    GdipDrawArc(g.0, pen.0, cx - r, cy - r, r * 2.0, r * 2.0, start, sweep);
}

pub unsafe fn polyline(dc: HDC, points: &[(f32, f32)], color: u32, width: f32) {
    if points.len() < 2 {
        return;
    }
    let Some(g) = G::new(dc) else { return };
    let pts: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
    if let Some(pen) = Pen::new(color, width) {
        GdipDrawLines(g.0, pen.0, pts.as_ptr(), pts.len() as i32);
    }
}

/// Area chart with an outline and a fill fading toward the bottom.
pub unsafe fn area_chart(dc: HDC, points: &[(f32, f32)], bottom: f32, color: u32, line_width: f32) {
    if points.len() < 2 {
        return;
    }
    let Some(g) = G::new(dc) else { return };
    let top = points.iter().map(|p| p.1).fold(f32::MAX, f32::min);
    if let (Some(path), Some(brush)) = (
        Path::new(),
        Brush::linear(0.0, top, 0.0, bottom + 1.0, argb(color, 90), argb(color, 0)),
    ) {
        let mut pts: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        pts.push(PointF {
            X: points[points.len() - 1].0,
            Y: bottom,
        });
        pts.push(PointF {
            X: points[0].0,
            Y: bottom,
        });
        GdipAddPathPolygon(path.0, pts.as_ptr(), pts.len() as i32);
        GdipFillPath(g.0, brush.0, path.0);
    }
    let pts: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
    if let Some(pen) = Pen::new(argb(color, 255), line_width) {
        GdipDrawLines(g.0, pen.0, pts.as_ptr(), pts.len() as i32);
    }
}
