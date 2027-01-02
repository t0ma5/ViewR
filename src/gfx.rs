//! Drawing with Direct2D: rectangles, lines, text in Montserrat, icons, photos. All places are in units of 1/96 inch,
//! and the lines sit on whole pixels.

use crate::decode::Pixels;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{w, Interface, Result as Win, HRESULT, PCWSTR};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct R {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl R {
    pub fn new(l: f32, t: f32, r: f32, b: f32) -> R {
        R { l, t, r, b }
    }
    pub fn w(&self) -> f32 {
        self.r - self.l
    }
    pub fn h(&self) -> f32 {
        self.b - self.t
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn inset(&self, x: f32, y: f32) -> R {
        R::new(self.l + x, self.t + y, self.r - x, self.b - y)
    }
    pub fn middle(&self) -> (f32, f32) {
        ((self.l + self.r) / 2.0, (self.t + self.b) / 2.0)
    }
}

/// 0xRRGGBB
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub back: u32,
    pub text: u32,
    pub quiet: u32,
    pub line: u32,
    pub second: u32,
}

pub const DARK: Look = Look { back: 0x111111, text: 0xE6E6E6, quiet: 0x8C8C8C, line: 0x2C2C2C, second: 0x1C1C1C };
pub const LIGHT: Look = Look { back: 0xFAFAFA, text: 0x1A1A1A, quiet: 0x6B6B6B, line: 0xDCDCDC, second: 0xEFEFEF };

#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    Name,
    BoxTitle,
    Menu,
    Note,
    Page,
    Button,
    Label,
}

struct Kind {
    size: f32,
    weight: i32,
    /// Share of the size that is added between letters. More than 0: in capitals.
    space: f32,
    line: f32,
}

const KINDS: [Kind; 7] = [
    Kind { size: 16.0, weight: 400, space: 0.0, line: 24.0 },
    Kind { size: 16.0, weight: 500, space: 0.0, line: 24.0 },
    Kind { size: 14.0, weight: 400, space: 0.0, line: 21.0 },
    Kind { size: 13.0, weight: 400, space: 0.0, line: 19.0 },
    Kind { size: 14.0, weight: 600, space: 0.15, line: 20.0 },
    Kind { size: 12.0, weight: 500, space: 0.12, line: 16.0 },
    Kind { size: 11.0, weight: 500, space: 0.1, line: 16.0 },
];

/// A photo on the graphics chip, in tiles when it is too large for one.
pub struct Picture {
    pub w: u32,
    pub h: u32,
    tiles: Vec<(D2D_RECT_F, D2D_RECT_F, ID2D1Bitmap1)>,
}

pub struct Gfx {
    dc: ID2D1DeviceContext,
    factory: ID2D1Factory1,
    swap: IDXGISwapChain1,
    chip: IDXGIDevice3,
    trim_soon: Cell<bool>,
    brush: ID2D1SolidColorBrush,
    write: IDWriteFactory5,
    formats: Vec<IDWriteTextFormat>,
    /// The dots at the end of a text that has no room, for each format.
    dots: Vec<IDWriteInlineObject>,
    round: ID2D1StrokeStyle1,
    icons: RefCell<HashMap<&'static str, ID2D1PathGeometry1>>,
    size: Cell<(u32, u32)>,
    scale: Cell<f32>,
    alpha: Cell<f32>,
}

pub fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let c = |shift: u32| (rgb >> shift & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r: c(16), g: c(8), b: c(0), a }
}

fn rect(r: R) -> D2D_RECT_F {
    D2D_RECT_F { left: r.l, top: r.t, right: r.r, bottom: r.b }
}

fn device(kind: D3D_DRIVER_TYPE) -> Win<ID3D11Device> {
    let mut d = None;
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            // no threads of its own: they cost memory and we draw little
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d),
            None,
            None,
        )?;
    }
    d.ok_or_else(windows_core::Error::empty)
}

const FORMAT: D2D1_PIXEL_FORMAT =
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

fn fonts(write: &IDWriteFactory5) -> Win<IDWriteFontCollection1> {
    const FILES: [&[u8]; 3] = [
        include_bytes!("../assets/montserrat_regular.ttf"),
        include_bytes!("../assets/montserrat_medium.ttf"),
        include_bytes!("../assets/montserrat_semibold.ttf"),
    ];
    unsafe {
        let loader = write.CreateInMemoryFontFileLoader()?;
        write.RegisterFontFileLoader(&loader)?;
        let set = write.CreateFontSetBuilder()?;
        for f in FILES {
            let file = loader.CreateInMemoryFontFileReference(write, f.as_ptr().cast(), f.len() as u32, None)?;
            set.AddFontFile(&file)?;
        }
        write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)
    }
}

impl Gfx {
    pub fn new(window: HWND, size: (u32, u32), scale: f32) -> Win<Gfx> {
        unsafe {
            let d3 = device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| device(D3D_DRIVER_TYPE_WARP))?;
            let dxgi: IDXGIDevice1 = d3.cast()?;
            dxgi.SetMaximumFrameLatency(1)?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dc = factory.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0.max(1),
                Height: size.1.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let dxgi_factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let swap = dxgi_factory.CreateSwapChainForHwnd(&d3, window, &desc, None, None)?;
            dxgi_factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES)?;

            let write: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let family = fonts(&write).ok();
            let (mut formats, mut dots) = (Vec::new(), Vec::new());
            for k in KINDS {
                let (name, set) = match &family {
                    Some(f) => (w!("Montserrat"), Some(f.cast::<IDWriteFontCollection>()?)),
                    None => (w!("Segoe UI"), None),
                };
                let f = write.CreateTextFormat(
                    name,
                    set.as_ref(),
                    DWRITE_FONT_WEIGHT(k.weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    k.size,
                    w!("en-us"),
                )?;
                f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, k.line, k.line / 2.0 + k.size * 0.36)?;
                dots.push(write.CreateEllipsisTrimmingSign(&f)?);
                formats.push(f);
            }
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 1.0,
                    ..Default::default()
                },
                None,
            )?;
            let brush = dc.CreateSolidColorBrush(&color(0, 1.0), None)?;
            let g = Gfx {
                dc,
                factory,
                swap,
                chip: dxgi.cast()?,
                trim_soon: Cell::new(false),
                brush,
                write,
                formats,
                dots,
                round,
                icons: RefCell::default(),
                size: Cell::new(size),
                scale: Cell::new(scale),
                alpha: Cell::new(1.0),
            };
            g.target()?;
            Ok(g)
        }
    }

    unsafe fn target(&self) -> Win<()> {
        let dpi = 96.0 * self.scale.get();
        let p = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let surface: IDXGISurface = self.swap.GetBuffer(0)?;
        let b = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&p))?;
        self.dc.SetTarget(&b);
        self.dc.SetDpi(dpi, dpi);
        self.dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        Ok(())
    }

    /// Makes the picture as large as the window. Does nothing when it is already.
    pub fn resize(&self, size: (u32, u32), scale: f32) -> Win<()> {
        let size = (size.0.max(1), size.1.max(1));
        if size == self.size.get() && scale == self.scale.get() {
            return Ok(());
        }
        unsafe {
            self.dc.SetTarget(None);
            self.swap.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            self.size.set(size);
            self.scale.set(scale);
            self.target()
        }
    }

    /// Gives back memory that the driver keeps for later. After a page with many pictures was closed.
    pub fn trim(&self) {
        unsafe {
            if let Ok(d) = self.dc.GetDevice() {
                d.ClearResources(0);
            }
            self.chip.Trim();
        }
    }

    /// To the nearest whole pixel.
    pub fn snap(&self, v: f32) -> f32 {
        (v * self.scale.get()).round() / self.scale.get()
    }

    /// The thickness of a line of 1 unit, in whole pixels.
    pub fn thin(&self) -> f32 {
        self.scale.get().floor().max(1.0) / self.scale.get()
    }

    pub fn begin(&self, back: u32) {
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&color(back, 1.0)));
        }
        self.alpha.set(1.0);
    }

    /// Shows what was drawn. An error means the graphics chip is gone and everything on it, too.
    pub fn end(&self) -> Win<()> {
        unsafe {
            self.dc.EndDraw(None, None)?;
            let r: HRESULT = self.swap.Present(1, DXGI_PRESENT(0));
            r.ok()?;
        }
        if self.trim_soon.take() {
            self.trim();
        }
        Ok(())
    }

    /// After the next frame: until then the pictures that are not needed any more are still in use.
    pub fn trim_soon(&self) {
        self.trim_soon.set(true);
    }

    /// Everything drawn from now on is this much see-through. For fading.
    pub fn fade(&self, alpha: f32) {
        self.alpha.set(alpha);
    }

    fn paint(&self, rgb: u32, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(rgb, a * self.alpha.get())) };
        &self.brush
    }

    pub fn fill(&self, r: R, rgb: u32) {
        self.fill_clear(r, rgb, 1.0);
    }

    pub fn fill_clear(&self, r: R, rgb: u32, a: f32) {
        let r = R::new(self.snap(r.l), self.snap(r.t), self.snap(r.r), self.snap(r.b));
        unsafe { self.dc.FillRectangle(&rect(r), self.paint(rgb, a)) };
    }

    /// A border inside the rectangle.
    pub fn frame(&self, r: R, rgb: u32) {
        let t = self.thin();
        self.fill(R::new(r.l, r.t, r.r, self.snap(r.t) + t), rgb);
        self.fill(R::new(r.l, self.snap(r.b) - t, r.r, r.b), rgb);
        self.fill(R::new(r.l, r.t, self.snap(r.l) + t, r.b), rgb);
        self.fill(R::new(self.snap(r.r) - t, r.t, r.r, r.b), rgb);
    }

    /// A line from left to right, its top at `y`.
    pub fn line(&self, l: f32, r: f32, y: f32, rgb: u32) {
        let y = self.snap(y);
        self.fill(R::new(l, y, r, y + self.thin()), rgb);
    }

    pub fn clip(&self, r: R) {
        unsafe { self.dc.PushAxisAlignedClip(&rect(r), D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn unclip(&self) {
        unsafe { self.dc.PopAxisAlignedClip() };
    }

    // ---- text ----

    fn layout(&self, s: &str, style: Style, w: f32, wrap: bool) -> Win<IDWriteTextLayout> {
        let k = &KINDS[style as usize];
        let t: Vec<u16> = if k.space > 0.0 { s.to_uppercase().encode_utf16().collect() } else { s.encode_utf16().collect() };
        unsafe {
            let l = self.write.CreateTextLayout(&t, &self.formats[style as usize], w.max(0.0), 10_000.0)?;
            if k.space > 0.0 {
                let all = DWRITE_TEXT_RANGE { startPosition: 0, length: t.len() as u32 };
                l.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, k.size * k.space, 0.0, all)?;
            }
            if !wrap {
                l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let how = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                l.SetTrimming(&how, &self.dots[style as usize])?;
            }
            Ok(l)
        }
    }

    /// Width and height.
    pub fn measure(&self, s: &str, style: Style, w: f32, wrap: bool) -> (f32, f32) {
        let mut m = DWRITE_TEXT_METRICS::default();
        if let Ok(l) = self.layout(s, style, w, wrap) {
            let _ = unsafe { l.GetMetrics(&mut m) };
        }
        // the space behind the last letter does not count
        let k = &KINDS[style as usize];
        ((m.widthIncludingTrailingWhitespace - k.size * k.space).max(0.0).ceil(), m.height)
    }

    pub fn width(&self, s: &str, style: Style) -> f32 {
        self.measure(s, style, 10_000.0, false).0
    }

    /// One line, in the middle of the height of `r`. Ends in dots when there is no room.
    pub fn text(&self, s: &str, style: Style, rgb: u32, r: R) {
        if let Ok(l) = self.layout(s, style, r.w() + KINDS[style as usize].size * KINDS[style as usize].space, false) {
            let y = self.snap(r.t + (r.h() - KINDS[style as usize].line) / 2.0);
            self.draw(&l, self.snap(r.l), y, rgb);
        }
    }

    pub fn text_middle(&self, s: &str, style: Style, rgb: u32, r: R) {
        let w = self.width(s, style).min(r.w());
        self.text(s, style, rgb, R::new(r.l + (r.w() - w) / 2.0, r.t, r.r, r.b));
    }

    /// Several lines from the top of `r`. Returns their height.
    pub fn block(&self, s: &str, style: Style, rgb: u32, r: R) -> f32 {
        let Ok(l) = self.layout(s, style, r.w(), true) else { return 0.0 };
        self.draw(&l, self.snap(r.l), self.snap(r.t), rgb);
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = unsafe { l.GetMetrics(&mut m) };
        m.height
    }

    fn draw(&self, l: &IDWriteTextLayout, x: f32, y: f32, rgb: u32) {
        unsafe { self.dc.DrawTextLayout(Vector2::new(x, y), l, self.paint(rgb, 1.0), D2D1_DRAW_TEXT_OPTIONS_CLIP) };
    }

    // ---- icons ----

    /// 24 by 24, only lines. `x`, `y` is its middle.
    pub fn icon(&self, path: &'static str, x: f32, y: f32, rgb: u32, filled: bool) {
        const SIZE: f32 = 22.0;
        let mut all = self.icons.borrow_mut();
        if !all.contains_key(path) {
            let Ok(g) = self.geometry(path) else { return };
            all.insert(path, g);
        }
        let g = &all[path];
        unsafe {
            let s = SIZE / 24.0;
            let (x, y) = (self.snap(x - SIZE / 2.0), self.snap(y - SIZE / 2.0));
            self.dc.SetTransform(&Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: x, M32: y });
            if filled {
                self.dc.FillGeometry(g, self.paint(rgb, 1.0), None);
            }
            self.dc.DrawGeometry(g, self.paint(rgb, 1.0), 1.5, &self.round);
            self.dc.SetTransform(&Matrix3x2::identity());
        }
    }

    fn geometry(&self, path: &str) -> Win<ID2D1PathGeometry1> {
        unsafe {
            let g = self.factory.CreatePathGeometry()?;
            let sink = g.Open()?;
            let mut open = false;
            for step in parse(path) {
                match step {
                    Step::Move(x, y) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(Vector2::new(x, y), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Step::Line(x, y) => sink.AddLine(Vector2::new(x, y)),
                    Step::Curve(a) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: Vector2::new(a[0], a[1]),
                        point2: Vector2::new(a[2], a[3]),
                        point3: Vector2::new(a[4], a[5]),
                    }),
                    Step::Arc { rx, ry, large, sweep, x, y } => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: Vector2::new(x, y),
                        size: D2D_SIZE_F { width: rx, height: ry },
                        rotationAngle: 0.0,
                        sweepDirection: if sweep {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Step::Close => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(g)
        }
    }

    // ---- photos ----

    pub fn upload(&self, p: &Pixels) -> Win<Picture> {
        const SIDE: u32 = 4096;
        let info = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
        let mut tiles = Vec::new();
        for y in (0..p.h).step_by(SIDE as usize) {
            for x in (0..p.w).step_by(SIDE as usize) {
                let (r, b) = ((x + SIDE).min(p.w), (y + SIDE).min(p.h));
                // some pixels of the neighbours, so that no seam shows when it is made larger or smaller
                const MORE: u32 = 4;
                let (l, t) = (x.saturating_sub(MORE), y.saturating_sub(MORE));
                let (r2, b2) = ((r + MORE).min(p.w), (b + MORE).min(p.h));
                let at = (t as usize * p.w as usize + l as usize) * 4;
                let bitmap = unsafe {
                    self.dc.CreateBitmap(
                        D2D_SIZE_U { width: r2 - l, height: b2 - t },
                        Some(p.data[at..].as_ptr().cast()),
                        p.w * 4,
                        &info,
                    )?
                };
                let place = D2D_RECT_F { left: x as f32, top: y as f32, right: r as f32, bottom: b as f32 };
                let source = D2D_RECT_F {
                    left: (x - l) as f32,
                    top: (y - t) as f32,
                    right: (r - l) as f32,
                    bottom: (b - t) as f32,
                };
                tiles.push((place, source, bitmap));
            }
        }
        Ok(Picture { w: p.w, h: p.h, tiles })
    }

    /// Draws a photo into `to`. `smooth`: false shows its pixels as squares. `angle` turns it around its middle.
    pub fn photo(&self, p: &Picture, to: R, smooth: bool, angle: f32) {
        let (sx, sy) = (to.w() / p.w as f32, to.h() / p.h as f32);
        let exact = (sx * self.scale.get() - 1.0).abs() < 0.002 && angle == 0.0;
        let how = if exact || !smooth {
            D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else if sx * self.scale.get() < 1.0 {
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC
        } else {
            D2D1_INTERPOLATION_MODE_LINEAR
        };
        let (w, h) = (self.size.get().0 as f32 / self.scale.get(), self.size.get().1 as f32 / self.scale.get());
        unsafe {
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            if angle != 0.0 {
                let (x, y) = to.middle();
                self.dc.SetTransform(&Matrix3x2::rotation_around(angle, Vector2::new(x, y)));
            }
            for (place, source, bitmap) in &p.tiles {
                let r = R::new(
                    to.l + place.left * sx,
                    to.t + place.top * sy,
                    to.l + place.right * sx,
                    to.t + place.bottom * sy,
                );
                if angle == 0.0 && (r.r < 0.0 || r.b < 0.0 || r.l > w || r.t > h) {
                    continue;
                }
                self.dc.DrawBitmap(bitmap, Some(&rect(r)), self.alpha.get(), how, Some(source), None);
            }
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    /// Fills a tile with a photo, what doesn't fit is cut off.
    pub fn cover(&self, p: &Picture, to: R) {
        let s = (to.w() / p.w as f32).max(to.h() / p.h as f32);
        let (w, h) = (p.w as f32 * s, p.h as f32 * s);
        let (x, y) = to.middle();
        self.clip(to);
        self.photo(p, R::new(x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0), true, 0.0);
        self.unclip();
    }
}

// ---- SVG paths, as far as our icons need them ----

#[derive(Debug, PartialEq, Clone, Copy)]
enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Curve([f32; 6]),
    Arc { rx: f32, ry: f32, large: bool, sweep: bool, x: f32, y: f32 },
    Close,
}

fn parse(s: &str) -> Vec<Step> {
    let b = s.as_bytes();
    let (mut out, mut i, mut kind) = (Vec::new(), 0, b'M');
    let (mut x, mut y, mut start) = (0.0f32, 0.0f32, (0.0f32, 0.0f32));
    fn number(b: &[u8], i: &mut usize, flag: bool) -> f32 {
        while *i < b.len() && matches!(b[*i], b' ' | b',') {
            *i += 1;
        }
        let from = *i;
        if flag {
            *i = (*i + 1).min(b.len());
        } else {
            let mut dot = false;
            while *i < b.len() && (b[*i].is_ascii_digit() || b[*i] == b'.' && !dot || b[*i] == b'-' && *i == from) {
                dot |= b[*i] == b'.';
                *i += 1;
            }
        }
        std::str::from_utf8(&b[from..*i]).ok().and_then(|s| s.parse().ok()).unwrap_or(0.0)
    }
    while i < b.len() {
        if matches!(b[i], b' ' | b',') {
            i += 1;
            continue;
        }
        if b[i].is_ascii_alphabetic() {
            kind = b[i];
            i += 1;
        }
        let small = kind.is_ascii_lowercase();
        let (ox, oy) = if small { (x, y) } else { (0.0, 0.0) };
        let before = i;
        match kind.to_ascii_uppercase() {
            b'Z' => {
                out.push(Step::Close);
                (x, y) = start;
                continue;
            }
            b'H' => x = ox + number(b, &mut i, false),
            b'V' => y = oy + number(b, &mut i, false),
            b'C' => {
                let n: [f32; 6] = std::array::from_fn(|j| number(b, &mut i, false) + if j % 2 == 0 { ox } else { oy });
                out.push(Step::Curve(n));
                (x, y) = (n[4], n[5]);
                continue;
            }
            b'A' => {
                let (rx, ry) = (number(b, &mut i, false), number(b, &mut i, false));
                let _ = number(b, &mut i, false);
                let (large, sweep) = (number(b, &mut i, true) != 0.0, number(b, &mut i, true) != 0.0);
                (x, y) = (ox + number(b, &mut i, false), oy + number(b, &mut i, false));
                out.push(Step::Arc { rx, ry, large, sweep, x, y });
                continue;
            }
            b'M' => {
                (x, y) = (ox + number(b, &mut i, false), oy + number(b, &mut i, false));
                start = (x, y);
                out.push(Step::Move(x, y));
                // more numbers behind a move are lines
                kind = if small { b'l' } else { b'L' };
                continue;
            }
            _ => (x, y) = (ox + number(b, &mut i, false), oy + number(b, &mut i, false)),
        }
        if i == before {
            break;
        }
        out.push(Step::Line(x, y));
    }
    out
}

pub mod icons {
    pub const BACK: &str = "M19 12H5M11 6l-6 6l6 6";
    pub const CLOSE: &str = "M6 6l12 12M18 6L6 18";
    pub const MINIMIZE: &str = "M6 12h12";
    pub const MAXIMIZE: &str = "M6.5 6.5h11v11h-11z";
    pub const RESTORE: &str = "M5.5 8.5h10v10h-10zM8.5 8.5v-3h10v10h-3";
    pub const MORE: &str = "M11.5 5h1v1h-1zM11.5 11.5h1v1h-1zM11.5 18h1v1h-1z";
    pub const LEFT: &str = "M14.5 5.5L8 12l6.5 6.5";
    pub const RIGHT: &str = "M9.5 5.5L16 12l-6.5 6.5";
    pub const GRID: &str = "M4 4h7v7h-7zM13 4h7v7h-7zM4 13h7v7h-7zM13 13h7v7h-7z";
    pub const EDIT: &str = "M5 19l.8-3.6L16 5.2L18.8 8L8.6 18.2zM14 7.2l2.8 2.8";
    pub const TURN: &str = "M19.5 12a7.5 7.5 0 1 1-2.2-5.3L19.5 9M19.5 4v5h-5";
    pub const TRASH: &str = "M5 7h14M9.5 7V4.5h5V7M7 7l.8 12.5h8.4L17 7M10.5 10.5V16M13.5 10.5V16";
    pub const UNDO: &str = "M5 9.5h9a5 5 0 0 1 0 10H8M8.5 6L5 9.5L8.5 13";
    pub const REDO: &str = "M19 9.5h-9a5 5 0 0 0 0 10H16M15.5 6L19 9.5L15.5 13";
    pub const MIRROR: &str = "M12 4v16M9 7.5v9h-5.5zM15 7.5v9h5.5z";
    pub const STAR: &str = "M12 3.8l2.5 5.2l5.7 .8l-4.1 4l1 5.7L12 16.8l-5.1 2.7l1 -5.7l-4.1 -4l5.7 -.8z";
    #[cfg(test)]
    pub const ALL: [&str; 16] =
        [BACK, CLOSE, MINIMIZE, MAXIMIZE, RESTORE, MORE, LEFT, RIGHT, GRID, EDIT, TURN, TRASH, UNDO, REDO, MIRROR, STAR];
}

/// Zero-ended text for a call of Windows.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn pcw(s: &[u16]) -> PCWSTR {
    PCWSTR(s.as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(parse("M6 6l12 12M18 6L6 18"), [
            Step::Move(6.0, 6.0),
            Step::Line(18.0, 18.0),
            Step::Move(18.0, 6.0),
            Step::Line(6.0, 18.0)
        ]);
        assert_eq!(parse("M12 5h.01"), [Step::Move(12.0, 5.0), Step::Line(12.01, 5.0)]);
        assert_eq!(parse("M5 9a5 5 0 0 1 0 10H8"), [
            Step::Move(5.0, 9.0),
            Step::Arc { rx: 5.0, ry: 5.0, large: false, sweep: true, x: 5.0, y: 19.0 },
            Step::Line(8.0, 19.0)
        ]);
        assert_eq!(parse("M1 1h2z").last(), Some(&Step::Close));
    }

    #[test]
    fn icons_stay_inside() {
        for i in icons::ALL {
            let steps = parse(i);
            assert!(steps.len() > 1, "{i}");
            for s in steps {
                if let Step::Move(x, y) | Step::Line(x, y) | Step::Arc { x, y, .. } = s {
                    assert!((2.5..=21.5).contains(&x) && (2.5..=21.5).contains(&y), "{i}: {x} {y}");
                }
            }
        }
    }
}
