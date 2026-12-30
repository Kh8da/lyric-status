//! Shapes, text and icons, drawn by Direct2D and DirectWrite on the processor.
//! Nothing here needs the graphics card, so an open window costs little memory.

use crate::{geom::Rect, lrc, pixels::Image, screen::Surface};
use std::{cell::RefCell, collections::HashMap, marker::PhantomData, mem::ManuallyDrop};
use windows::{
    core::{Interface, Result, BOOL, HSTRING},
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{GdiFlush, HDC},
        },
    },
};
use windows_numerics::{Matrix3x2, Vector2};

/// Text, size, weight, room, and how it is set.
type Key = (String, u32, bool, i32, Set);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Set {
    /// On one line, cut short where it does not fit.
    Line,
    /// On as many lines as it takes, centred.
    Block,
    /// The same without the centring.
    Flush,
    /// Lyrics: roomier lines, starting at the side where the language starts.
    Verse,
}

struct Tools {
    d2d: ID2D1Factory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    write: IDWriteFactory,
    /// The faces for running text and for large text.
    faces: [&'static str; 2],
    /// What is being drawn, before it goes where it belongs. Only ever grows.
    pad: Option<Surface>,
    layouts: HashMap<Key, IDWriteTextLayout>,
}

thread_local!(static TOOLS: RefCell<Option<Tools>> = const { RefCell::new(None) });

fn build() -> Result<Tools> {
    unsafe {
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
        let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: format, dpiX: 96., dpiY: 96., ..Default::default()
        })?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let brush = target.CreateSolidColorBrush(&color(!0), None)?;
        let cap = D2D1_CAP_STYLE_ROUND;
        let round = d2d.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES {
            startCap: cap, endCap: cap, dashCap: cap, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 1., ..Default::default()
        }, None)?;
        // The Windows 11 faces, cut for their size, or the classic one.
        let mut fonts = None;
        write.GetSystemFontCollection(&mut fonts, false)?;
        let has = |n: &str| {
            let (mut i, mut found) = (0, BOOL(0));
            fonts.as_ref().is_some_and(|f| f.FindFamilyName(&HSTRING::from(n), &mut i, &mut found).is_ok()) && found.as_bool()
        };
        let faces = ["Segoe UI Variable Text", "Segoe UI Variable Display"].map(|n| if has(n) { n } else { "Segoe UI" });
        Ok(Tools { d2d, target, brush, round, write, faces, pad: None, layouts: HashMap::new() })
    }
}

/// Runs `f` with the drawing tools, made on first use.
fn tools<R>(f: impl FnOnce(&mut Tools) -> R) -> R {
    TOOLS.with(|t| f(t.borrow_mut().get_or_insert_with(|| build().expect("Direct2D is part of Windows"))))
}

/// Gives the memory back. Everything is made again when it is needed.
pub fn stop() {
    TOOLS.with(|t| *t.borrow_mut() = None);
}

fn color(c: u32) -> D2D1_COLOR_F {
    let v = |sh: u32| (c >> sh & 255) as f32 / 255.;
    D2D1_COLOR_F { r: v(16), g: v(8), b: v(0), a: v(24) }
}

fn rect_f(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.l as f32, top: r.t as f32, right: r.r as f32, bottom: r.b as f32 }
}

fn rounded((x, y, w, h): (f32, f32, f32, f32), radius: f32) -> D2D1_ROUNDED_RECT {
    let radius = radius.min(w / 2.).min(h / 2.).max(0.);
    D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: radius, radiusY: radius }
}

fn area_of(r: Rect) -> (f32, f32, f32, f32) {
    (r.l as f32, r.t as f32, r.w() as f32, r.h() as f32)
}

// ---- text ----

impl Tools {
    fn layout(&mut self, s: &str, size: f32, bold: bool, room: i32, set: Set) -> Result<IDWriteTextLayout> {
        let key = (s.to_string(), size.to_bits(), bold, room, set);
        if let Some(l) = self.layouts.get(&key) {
            return Ok(l.clone());
        }
        let units: Vec<u16> = s.encode_utf16().collect();
        let rtl = lrc::rtl(s);
        let l = unsafe {
            let weight = if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let face = HSTRING::from(self.faces[(size >= 20.) as usize]);
            let f = self.write.CreateTextFormat(&face, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, windows::core::w!("en-us"))?;
            f.SetReadingDirection(if rtl { DWRITE_READING_DIRECTION_RIGHT_TO_LEFT } else { DWRITE_READING_DIRECTION_LEFT_TO_RIGHT })?;
            match set {
                Set::Line => {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &self.write.CreateEllipsisTrimmingSign(&f)?)?;
                }
                Set::Block => f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?,
                Set::Flush => {}
                Set::Verse => {
                    // Persian and Arabic letters reach further up and down.
                    let h = size * if rtl { 1.45 } else { 1.28 };
                    f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, h, h * 0.79)?;
                }
            }
            self.write.CreateTextLayout(&units, &f, room.max(1) as f32, 100_000.)?
        };
        // Lyrics are drawn once and kept as pictures.
        if set != Set::Verse {
            if self.layouts.len() > 200 {
                self.layouts.clear();
            }
            self.layouts.insert(key, l.clone());
        }
        Ok(l)
    }
}

fn metrics(l: &IDWriteTextLayout) -> DWRITE_TEXT_METRICS {
    let mut m = DWRITE_TEXT_METRICS::default();
    let _ = unsafe { l.GetMetrics(&mut m) };
    m
}

/// How wide a line of text is, in pixels.
pub fn width(s: &str, size: f32, bold: bool) -> f32 {
    tools(|t| t.layout(s, size, bold, ENDLESS, Set::Line)).map_or(0., |l| metrics(&l).widthIncludingTrailingWhitespace)
}

/// How high a paragraph is that may be `room` wide.
pub fn height(s: &str, size: f32, bold: bool, room: i32) -> f32 {
    tools(|t| t.layout(s, size, bold, room, Set::Block)).map_or(0., |l| metrics(&l).height)
}

/// Room for a line that should never be cut short.
const ENDLESS: i32 = 100_000;

/// Where such a line's left end is, trailing spaces included. Text that runs from
/// right to left lies at the far end of its room.
fn left_end(l: &IDWriteTextLayout, s: &str) -> f32 {
    if lrc::rtl(s) { ENDLESS as f32 - metrics(l).widthIncludingTrailingWhitespace } else { 0. }
}

/// Finds places in a line of text for the text box.
pub struct Ruler(Option<IDWriteTextLayout>, f32);

pub fn ruler(s: &str, size: f32) -> Ruler {
    let l = tools(|t| t.layout(s, size, false, ENDLESS, Set::Line)).ok();
    let left = l.as_ref().map_or(0., |l| left_end(l, s));
    Ruler(l, left)
}

impl Ruler {
    /// How far from its left end the caret stands before the unit at `at`.
    pub fn x(&self, at: usize) -> f32 {
        let (mut x, mut y, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
        if let Some(l) = &self.0 {
            let _ = unsafe { l.HitTestTextPosition(at as u32, false, &mut x, &mut y, &mut m) };
        }
        x - self.1
    }
    /// The place in the text nearest to `x`.
    pub fn at(&self, x: f32) -> usize {
        let (mut after, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        if let Some(l) = &self.0 {
            let _ = unsafe { l.HitTestPoint(x + self.1, 4., &mut after, &mut inside, &mut m) };
        }
        m.textPosition as usize + if after.as_bool() { m.length as usize } else { 0 }
    }
    /// The bounds of the letter at `at`, which may take several units.
    pub fn letter(&self, at: usize) -> (usize, usize) {
        let (mut x, mut y, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
        if let Some(l) = &self.0 {
            let _ = unsafe { l.HitTestTextPosition(at as u32, false, &mut x, &mut y, &mut m) };
        }
        (m.textPosition as usize, m.textPosition as usize + m.length.max(1) as usize)
    }
    /// The stretches, as left and width, that a selection covers.
    pub fn spans(&self, from: usize, to: usize) -> Vec<(f32, f32)> {
        let Some(l) = self.0.as_ref().filter(|_| to > from) else { return vec![] };
        let mut n = 0;
        let mut v = vec![DWRITE_HIT_TEST_METRICS::default(); 24];
        let _ = unsafe { l.HitTestTextRange(from as u32, (to - from) as u32, 0., 0., Some(&mut v), &mut n) };
        v.iter().take(n as usize).map(|m| (m.left - self.1, m.width)).collect()
    }
}

/// How solid each pixel of some white text is, at twice its size on screen.
#[derive(Default)]
pub struct Mask {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u8>,
    /// Where the letters begin and end in each row.
    pub ink: Vec<(i32, i32)>,
}

/// How high a lyric line is, in whole pixels.
pub fn verse_height(s: &str, size: f32, room: i32) -> f32 {
    tools(|t| t.layout(s, size * 2., true, room * 2, Set::Verse)).map_or(0., |l| (metrics(&l).height / 2.).ceil())
}

/// One lyric line, which may wrap, for a space of `room` pixels.
pub fn mask(s: &str, size: f32, room: i32) -> Mask {
    let Ok(l) = tools(|t| t.layout(s, size * 2., true, room * 2, Set::Verse)) else { return Mask::default() };
    let h = verse_height(s, size, room) as i32 * 2;
    let mut img = Image::new(room * 2, h);
    let all = Rect::new(0, 0, img.w, img.h);
    Canvas::new(&mut img.px, img.w, all, (0, 0)).laid(&l, 0., 0., !0, false);
    let ink = img.px.chunks_exact(img.w as usize).map(|r| {
        let first = r.iter().position(|p| *p != 0).unwrap_or(r.len());
        (first as i32, r.iter().rposition(|p| *p != 0).map_or(first, |i| i + 1) as i32)
    }).collect();
    Mask { w: img.w, h: img.h, px: img.px.iter().map(|p| (p >> 24) as u8).collect(), ink }
}

/// A stretch of a lyric line, in pixels from its top left corner.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stretch {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
    pub rtl: bool,
}

/// Where the letters between each two of `places` stand, in a line laid out like
/// the one `mask` draws. Places count in bytes.
pub fn stretches(s: &str, size: f32, room: i32, places: &[usize]) -> Vec<Vec<Stretch>> {
    let Ok(l) = tools(|t| t.layout(s, size * 2., true, room * 2, Set::Verse)) else { return vec![] };
    let unit = |i: usize| s[..i].encode_utf16().count() as u32;
    places.windows(2).map(|w| {
        let (from, to) = (unit(w[0]), unit(w[1]));
        let (mut v, mut n) = ([DWRITE_HIT_TEST_METRICS::default(); 12], 0);
        if to > from {
            let _ = unsafe { l.HitTestTextRange(from, to - from, 0., 0., Some(&mut v), &mut n) };
        }
        let one = |m: &DWRITE_HIT_TEST_METRICS| Stretch {
            l: m.left / 2., t: m.top / 2., r: (m.left + m.width) / 2., b: (m.top + m.height) / 2., rtl: m.bidiLevel & 1 == 1,
        };
        v.iter().take(n as usize).filter(|m| m.width > 0.).map(one).collect()
    }).collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Find, Sliders, Close, Back, Copy, Paste, Cut, All, Again, Power, Trash, Window, Music, Chat, Check,
    Play, Pause, Next, Previous, Soft, Quiet, Low, Loud, Heart, Undo, Wave,
    Shuffle, Repeat, Once,
}

type Stroke = &'static [(f32, f32)];

/// The two halves of the arrows that go round.
const LOOP: [Stroke; 2] = [
    &[(3.4, 11.4), (3.4, 10.2), (3.8, 8.6), (4.9, 7.4), (6.6, 7.), (20.4, 7.), (17.6, 4.2), (20.4, 7.), (17.6, 9.8)],
    &[(20.6, 12.6), (20.6, 13.8), (20.2, 15.4), (19.1, 16.6), (17.4, 17.), (3.6, 17.), (6.4, 14.2), (3.6, 17.), (6.4, 19.8)],
];
/// How round the corners of the skip arrows are.
const SKIP: f32 = 1.9;

impl Icon {
    /// Strokes on a 24 by 24 grid.
    fn strokes(self) -> &'static [Stroke] {
        match self {
            Icon::Find => &[
                &[(16.5, 10.5), (16., 12.8), (14.7, 14.7), (12.8, 16.), (10.5, 16.5), (8.2, 16.), (6.3, 14.7), (5., 12.8), (4.5, 10.5), (5., 8.2), (6.3, 6.3), (8.2, 5.), (10.5, 4.5), (12.8, 5.), (14.7, 6.3), (16., 8.2), (16.5, 10.5)],
                &[(15., 15.), (20., 20.)],
            ],
            Icon::Sliders => &[
                &[(4., 7.5), (12., 7.5)], &[(17.5, 7.5), (20., 7.5)], &[(14.8, 4.8), (14.8, 10.2)],
                &[(4., 16.5), (6.5, 16.5)], &[(12., 16.5), (20., 16.5)], &[(9.2, 13.8), (9.2, 19.2)],
            ],
            Icon::Close => &[&[(6., 6.), (18., 18.)], &[(18., 6.), (6., 18.)]],
            Icon::Back => &[&[(14.5, 5.), (7.5, 12.), (14.5, 19.)]],
            Icon::Copy => &[&[(9., 9.), (20., 9.), (20., 20.), (9., 20.), (9., 9.)], &[(5.5, 15.), (4., 15.), (4., 4.), (15., 4.), (15., 5.5)]],
            Icon::Paste => &[
                &[(8.5, 5.5), (5., 5.5), (5., 20.), (19., 20.), (19., 5.5), (15.5, 5.5)],
                &[(8.5, 3.8), (15.5, 3.8), (15.5, 7.4), (8.5, 7.4), (8.5, 3.8)],
            ],
            Icon::Cut => &[
                &[(8.6, 15.4), (18., 4.)], &[(15.4, 15.4), (6., 4.)],
                &[(9.5, 17.5), (8.8, 19.3), (7., 20.), (5.2, 19.3), (4.5, 17.5), (5.2, 15.7), (7., 15.), (8.8, 15.7), (9.5, 17.5)],
                &[(19.5, 17.5), (18.8, 19.3), (17., 20.), (15.2, 19.3), (14.5, 17.5), (15.2, 15.7), (17., 15.), (18.8, 15.7), (19.5, 17.5)],
            ],
            Icon::All => &[
                &[(4., 8.5), (4., 4.), (8.5, 4.)], &[(15.5, 4.), (20., 4.), (20., 8.5)],
                &[(20., 15.5), (20., 20.), (15.5, 20.)], &[(8.5, 20.), (4., 20.), (4., 15.5)], &[(8.5, 12.), (15.5, 12.)],
            ],
            Icon::Again => &[
                &[(4.5, 12.), (5.5, 15.8), (8.2, 18.5), (12., 19.5), (15.8, 18.5), (18.5, 15.8), (19.5, 12.), (18.5, 8.2), (15.8, 5.5), (12., 4.5), (8.2, 5.5), (5., 8.6)],
                &[(5., 4.), (5., 8.6), (9.6, 8.6)],
            ],
            Icon::Power => &[
                &[(12., 3.5), (12., 11.)],
                &[(16.6, 6.6), (18.9, 9.4), (19.5, 13.), (18.5, 16.7), (15.8, 19.5), (12., 20.5), (8.2, 19.5), (5.5, 16.7), (4.5, 13.), (5.1, 9.4), (7.4, 6.6)],
            ],
            Icon::Trash => &[
                &[(4.5, 7.), (19.5, 7.)], &[(9.2, 7.), (9.2, 4.), (14.8, 4.), (14.8, 7.)],
                &[(6.5, 7.), (7.4, 20.), (16.6, 20.), (17.5, 7.)],
            ],
            Icon::Window => &[&[(4., 5.), (20., 5.), (20., 19.), (4., 19.), (4., 5.)], &[(8., 10.), (13., 10.)], &[(8., 14.5), (16., 14.5)]],
            Icon::Music => &[
                &[(9.5, 17.5), (9.5, 6.), (19., 4.), (19., 15.5)],
                &[(9.5, 17.5), (8.7, 19.3), (6.9, 20.), (5.2, 19.3), (4.5, 17.5), (5.2, 15.8), (6.9, 15.), (8.7, 15.8), (9.5, 17.5)],
                &[(19., 15.5), (18.2, 17.3), (16.4, 18.), (14.7, 17.3), (14., 15.5), (14.7, 13.8), (16.4, 13.), (18.2, 13.8), (19., 15.5)],
            ],
            Icon::Chat => &[&[(4., 5.), (20., 5.), (20., 16.), (12.5, 16.), (8., 20.), (8., 16.), (4., 16.), (4., 5.)]],
            Icon::Undo => &[
                &[(8.5, 4.5), (4., 9.), (8.5, 13.5)],
                &[(4., 9.), (14.5, 9.), (17.2, 9.8), (19.2, 11.8), (19.9, 14.4), (19.2, 17.), (17.2, 19.), (14.5, 19.8), (10., 19.8)],
            ],
            Icon::Wave => &[&[(4., 6.), (4., 18.)], &[(8., 9.), (8., 15.)], &[(12., 4.), (12., 20.)], &[(16., 8.), (16., 16.)], &[(20., 10.5), (20., 13.5)]],
            // The arrow heads belong to their lines, so nothing overlaps where it is see-through.
            Icon::Shuffle => &[
                &[(3., 7.), (6., 7.), (7.8, 8.), (9.6, 10.5), (10.5, 12.), (11.4, 13.5), (13.2, 16.), (15., 17.), (21., 17.), (18.2, 14.2), (21., 17.), (18.2, 19.8)],
                &[(3., 17.), (6., 17.), (7.8, 16.), (8.7, 14.9)],
                &[(12.3, 9.1), (13.2, 8.), (15., 7.), (21., 7.), (18.2, 4.2), (21., 7.), (18.2, 9.8)],
            ],
            Icon::Repeat => &[LOOP[0], LOOP[1]],
            Icon::Once => &[LOOP[0], LOOP[1], &[(10.9, 10.9), (12.5, 9.9), (12.5, 14.2)]],
            Icon::Check => &[&[(5., 12.5), (10., 17.5), (19.5, 7.)]],
            Icon::Heart => &[&[(12., 9.), (12.1, 8.4), (13., 6.9), (14.9, 5.7), (17.3, 5.7), (19.4, 7.2), (20.2, 9.5), (19.4, 12.1), (17.3, 14.4), (14.9, 16.5), (13., 18.4), (12., 20.), (11., 18.4), (9.1, 16.5), (6.7, 14.4), (4.6, 12.1), (3.8, 9.5), (4.6, 7.2), (6.7, 5.7), (9.1, 5.7), (11., 6.9), (11.9, 8.4), (12., 9.)]],
            Icon::Quiet => &[&[(15.8, 9.5), (20.8, 14.5)], &[(20.8, 9.5), (15.8, 14.5)]],
            Icon::Low => &[&[(15.4, 8.9), (16.5, 10.3), (16.9, 12.), (16.5, 13.7), (15.4, 15.1)]],
            Icon::Loud => &[
                &[(15.4, 8.9), (16.5, 10.3), (16.9, 12.), (16.5, 13.7), (15.4, 15.1)],
                &[(18., 6.4), (19.8, 8.9), (20.5, 12.), (19.8, 15.1), (18., 17.6)],
            ],
            Icon::Play | Icon::Pause | Icon::Next | Icon::Previous | Icon::Soft => &[],
        }
    }
    /// Filled shapes on the same grid, their corners rounded by this much.
    fn solids(self) -> (&'static [Stroke], f32) {
        const SPEAKER: Stroke = &[(3., 9.2), (6.6, 9.2), (12., 4.8), (12., 19.2), (6.6, 14.8), (3., 14.8)];
        match self {
            Icon::Play => (&[&[(5.6, 2.6), (21.6, 12.), (5.6, 21.4)]], 2.6),
            Icon::Pause => (&[&[(4.9, 3.6), (9.9, 3.6), (9.9, 20.4), (4.9, 20.4)], &[(14.1, 3.6), (19.1, 3.6), (19.1, 20.4), (14.1, 20.4)]], 1.5),
            Icon::Next => (&[&[(1.3, 5.), (12.5, 12.), (1.3, 19.)], &[(12.1, 5.), (23.3, 12.), (12.1, 19.)]], SKIP),
            Icon::Previous => (&[&[(22.7, 5.), (22.7, 19.), (11.5, 12.)], &[(11.9, 5.), (11.9, 19.), (0.7, 12.)]], SKIP),
            Icon::Soft | Icon::Quiet | Icon::Low | Icon::Loud => (&[SPEAKER], 1.1),
            _ => (&[], 0.),
        }
    }
}

/// Draws onto a block of pixels it borrows for its lifetime. Only one at a time.
pub struct Canvas<'a> {
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    pad: Option<Surface>,
    px: *mut u32,
    /// How many pixels a row of the block has.
    row: usize,
    /// Where on the block `area` starts.
    first: usize,
    /// The part being drawn, in the caller's coordinates.
    area: Rect,
    life: PhantomData<&'a mut [u32]>,
}

impl<'a> Canvas<'a> {
    /// `px` holds rows of `row` pixels and starts at `from`. Only `area` is drawn.
    pub fn new(px: &'a mut [u32], row: i32, area: Rect, from: (i32, i32)) -> Self {
        let rows = px.len() as i32 / row.max(1);
        let area = area.and(&Rect::xywh(from.0, from.1, row, rows));
        let (w, h) = (area.w().max(1), area.h().max(1));
        let first = ((area.t - from.1) * row + area.l - from.0).max(0) as usize;
        let (target, brush, mut pad) = tools(|t| (t.target.clone(), t.brush.clone(), t.pad.take()));
        if pad.as_ref().is_none_or(|p| p.w < w || p.h < h) {
            let old = pad.as_ref().map_or((0, 0), |p| (p.w, p.h));
            pad = Surface::new(w.max(old.0), h.max(old.1));
        }
        let mut c = Self { target, brush, pad, px: px.as_mut_ptr(), row: row as usize, first, area, life: PhantomData };
        c.copy(true);
        if let Some(p) = &c.pad {
            unsafe {
                let _ = c.target.BindDC(HDC(p.dc), &RECT { left: 0, top: 0, right: w, bottom: h });
                c.target.BeginDraw();
                c.target.SetTransform(&Matrix3x2::translation(-area.l as f32, -area.t as f32));
            }
        }
        c
    }

    fn copy(&mut self, in_: bool) {
        if self.area.empty() {
            return;
        }
        let (n, h) = (self.area.w() as usize, self.area.h() as usize);
        let Some(p) = &mut self.pad else { return };
        let w = p.w as usize;
        for (y, line) in p.pixels_mut().chunks_exact_mut(w).take(h).enumerate() {
            // Within `px`, because `area` was cut to it.
            let own = unsafe { std::slice::from_raw_parts_mut(self.px.add(self.first + y * self.row), n) };
            if in_ { line[..n].copy_from_slice(own) } else { own.copy_from_slice(&line[..n]) }
        }
    }

    /// True when some of `r` is being drawn.
    pub fn sees(&self, r: Rect) -> bool {
        r.touches(&self.area)
    }

    fn with(&self, c: u32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(c)) };
        &self.brush
    }

    pub fn fill(&self, r: Rect, color: u32) {
        unsafe { self.target.FillRectangle(&rect_f(r), self.with(color)) };
    }

    /// A rounded panel, with an optional hairline just inside its edge.
    pub fn round(&self, r: Rect, radius: f32, fill: u32, line: u32) {
        if !self.sees(r) {
            return;
        }
        if fill >> 24 != 0 {
            self.round_at(area_of(r), radius, fill);
        }
        if line >> 24 != 0 {
            let (x, y, w, h) = area_of(r);
            unsafe { self.target.DrawRoundedRectangle(&rounded((x + 0.5, y + 0.5, w - 1., h - 1.), radius - 0.5), self.with(line), 1., None) };
        }
    }

    /// A rounded area that may sit between whole pixels, so it can move smoothly.
    pub fn round_at(&self, area: (f32, f32, f32, f32), radius: f32, fill: u32) {
        unsafe { self.target.FillRoundedRectangle(&rounded(area, radius), self.with(fill)) };
    }

    /// Runs `draw` with everything outside the rounded area left untouched.
    pub fn within(&self, area: (f32, f32, f32, f32), radius: f32, draw: impl FnOnce()) {
        let r = rounded(area, radius);
        let shape = tools(|t| unsafe { t.d2d.CreateRoundedRectangleGeometry(&r) }).and_then(|g| g.cast::<ID2D1Geometry>());
        let mut p = D2D1_LAYER_PARAMETERS {
            contentBounds: r.rect,
            geometricMask: ManuallyDrop::new(shape.ok()),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        unsafe {
            self.target.PushLayer(&p, None);
            draw();
            self.target.PopLayer();
            ManuallyDrop::drop(&mut p.geometricMask);
        }
    }

    /// The same for a plain rectangle, which is much cheaper.
    pub fn inside(&self, r: Rect, draw: impl FnOnce()) {
        unsafe {
            self.target.PushAxisAlignedClip(&rect_f(r), D2D1_ANTIALIAS_MODE_ALIASED);
            draw();
            self.target.PopAxisAlignedClip();
        }
    }

    /// A rounded area filled with a picture of the same size.
    pub fn round_image(&self, r: Rect, radius: f32, img: &Image, solid: f32) {
        if img.w <= 0 || img.h <= 0 || !self.sees(r) {
            return;
        }
        let fill = || -> Result<()> {
            unsafe {
                let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
                let size = D2D_SIZE_U { width: img.w as u32, height: img.h as u32 };
                let b = self.target.CreateBitmap(size, Some(img.px.as_ptr().cast()), img.w as u32 * 4, &D2D1_BITMAP_PROPERTIES { pixelFormat: format, dpiX: 96., dpiY: 96. })?;
                let b = self.target.CreateBitmapBrush(&b, None, None)?;
                b.SetOpacity(solid);
                b.SetTransform(&Matrix3x2::translation(r.l as f32, r.t as f32));
                self.target.FillRoundedRectangle(&rounded(area_of(r), radius), &b);
                Ok(())
            }
        };
        let _ = fill();
    }

    /// A hairline inside a rounded edge, lit from above.
    pub fn round_edge(&self, r: Rect, radius: f32, top: u32, bottom: u32) {
        if !self.sees(r) {
            return;
        }
        let line = || -> Result<()> {
            unsafe {
                let stops = [(0., top), (1., bottom)].map(|(position, c)| D2D1_GRADIENT_STOP { position, color: color(c) });
                let stops = self.target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                let ends = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 0., Y: r.t as f32 }, endPoint: Vector2 { X: 0., Y: r.b as f32 } };
                let b = self.target.CreateLinearGradientBrush(&ends, None, &stops)?;
                let (x, y, w, h) = area_of(r);
                self.target.DrawRoundedRectangle(&rounded((x + 0.5, y + 0.5, w - 1., h - 1.), radius - 0.5), &b, 1., None);
                Ok(())
            }
        };
        let _ = line();
    }

    pub fn dot(&self, x: f32, y: f32, radius: f32, color: u32) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: radius, radiusY: radius };
        unsafe { self.target.FillEllipse(&e, self.with(color)) };
    }

    /// A line through some points, with round ends and corners.
    pub fn line(&self, pts: &[(f32, f32)], color: u32, width: f32) {
        let v: Vec<Vector2> = pts.iter().map(|p| Vector2 { X: p.0, Y: p.1 }).collect();
        let (d2d, round) = tools(|t| (t.d2d.clone(), t.round.clone()));
        let draw = || -> Result<()> {
            unsafe {
                let g = d2d.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(v[0], D2D1_FIGURE_BEGIN_HOLLOW);
                s.AddLines(&v[1..]);
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                self.target.DrawGeometry(&g, self.with(color), width, &round);
                Ok(())
            }
        };
        if v.len() > 1 {
            let _ = draw();
        }
    }

    /// A filled shape with its corners rounded off.
    fn shape(&self, pts: &[(f32, f32)], radius: f32, color: u32) {
        let n = pts.len();
        // A point on the way from one corner to another, but never past the middle.
        let along = |a: (f32, f32), b: (f32, f32)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let t = (radius / (dx * dx + dy * dy).sqrt().max(0.01)).min(0.5);
            Vector2 { X: a.0 + dx * t, Y: a.1 + dy * t }
        };
        let d2d = tools(|t| t.d2d.clone());
        let draw = || -> Result<()> {
            unsafe {
                let g = d2d.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(along(pts[0], pts[n - 1]), D2D1_FIGURE_BEGIN_FILLED);
                for i in 0..n {
                    let (p, next) = (pts[i], pts[(i + 1) % n]);
                    s.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: Vector2 { X: p.0, Y: p.1 }, point2: along(p, next) });
                    s.AddLine(along(next, p));
                }
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                self.target.FillGeometry(&g, self.with(color), None);
                Ok(())
            }
        };
        let _ = draw();
    }

    pub fn icon(&self, icon: Icon, x: f32, y: f32, size: f32, color: u32) {
        let k = size / 24.;
        let (solids, radius) = icon.solids();
        for s in solids {
            let p: Vec<_> = s.iter().map(|p| (x + p.0 * k, y + p.1 * k)).collect();
            self.shape(&p, radius * k, color);
        }
        for s in icon.strokes() {
            let p: Vec<_> = s.iter().map(|p| (x + p.0 * k, y + p.1 * k)).collect();
            self.line(&p, color, 1.85 * k);
        }
    }

    /// The skip arrows on their way, `t` from 0 to 1: one grows in behind, one moves up and one leaves.
    /// At both ends it looks just like the icon.
    pub fn skip(&self, forward: bool, x: f32, y: f32, size: f32, t: f32, color: u32) {
        let k = size / 24.;
        for (mid, n) in [(1.9 + 5. * t, t), (6.9 + 10.8 * t, 1.), (17.7 + 5. * t, 1. - t)] {
            if n > 0.04 {
                let at = |dx: f32, dy: f32| {
                    let px = mid + dx * n;
                    (x + if forward { px } else { 24. - px } * k, y + (12. + dy * n) * k)
                };
                self.shape(&[at(-5.6, -7.), at(5.6, 0.), at(-5.6, 7.)], SKIP * n * k, color);
            }
        }
    }

    fn laid(&self, l: &IDWriteTextLayout, x: f32, y: f32, color: u32, emoji: bool) {
        let o = if emoji { D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT } else { D2D1_DRAW_TEXT_OPTIONS_NONE };
        unsafe { self.target.DrawTextLayout(Vector2 { X: x, Y: y }, l, self.with(color), o) };
    }

    /// Text centred vertically in `r`, on one line, cut short if it has to be.
    pub fn label(&self, s: &str, r: Rect, size: f32, bold: bool, color: u32, align: Align) {
        if s.is_empty() || !self.sees(r) {
            return;
        }
        let Ok(l) = tools(|t| t.layout(s, size, bold, r.w(), Set::Line)) else { return };
        let m = metrics(&l);
        let left = m.left;
        let x = match align {
            Align::Left => -left,
            Align::Center => (r.w() as f32 - m.width) / 2. - left,
            Align::Right => r.w() as f32 - m.width - left,
            // Where the language puts it.
        };
        self.laid(&l, (r.l as f32 + x).round(), r.t as f32 + ((r.h() as f32 - m.height) / 2.).round(), color, true);
    }

    /// A paragraph as wide as `r`, starting at its top.
    pub fn paragraph(&self, s: &str, r: Rect, size: f32, bold: bool, color: u32, align: Align) {
        let set = if align == Align::Center { Set::Block } else { Set::Flush };
        if let Ok(l) = tools(|t| t.layout(s, size, bold, r.w(), set)) {
            self.laid(&l, r.l as f32, r.t as f32, color, true);
        }
    }

    /// Text that starts exactly at `x`, which may be off to the side.
    pub fn text_at(&self, s: &str, x: f32, r: Rect, size: f32, color: u32) {
        if let Ok(l) = tools(|t| t.layout(s, size, false, ENDLESS, Set::Line)) {
            let y = r.t as f32 + ((r.h() as f32 - metrics(&l).height) / 2.).round();
            self.laid(&l, x - left_end(&l, s), y, color, true);
        }
    }
}

impl Drop for Canvas<'_> {
    fn drop(&mut self) {
        unsafe {
            let ok = self.target.EndDraw(None, None).is_ok();
            let _ = GdiFlush();
            self.copy(false);
            let pad = self.pad.take();
            TOOLS.with(|t| match &mut *t.borrow_mut() {
                Some(t) if ok => t.pad = pad,
                // Something is wrong with the target, so the next one starts afresh.
                t => *t = None,
            });
        }
    }
}

/// The logo: three lines of a song on a dark tile, the middle one being sung.
/// `solid` fades it, and `glow` moves the light up, at -1, or down, at 1.
pub fn logo(c: &Canvas, r: Rect, solid: f32, glow: f32) {
    if !c.sees(r) {
        return;
    }
    let (n, k) = (r.w(), r.w() as f32 / 472.);
    let mut px = Vec::with_capacity((n * n) as usize);
    for y in 0..n {
        let t = y as f32 / n as f32;
        let mix = |a: f32, b: f32, z: f32| if t < 0.5 { a + (b - a) * t * 2. } else { b + (z - b) * (t * 2. - 1.) };
        let p = 0xFF00_0000 | (mix(84., 40., 18.) as u32) << 16 | (mix(86., 41., 19.) as u32) << 8 | mix(94., 47., 22.) as u32;
        px.resize(px.len() + n as usize, p);
    }
    let shade = |a: f32| (a * solid * 255.) as u32 * 0x100_0000 | 0xFF_FFFF;
    c.round_image(r, 124. * k, &Image { w: n, h: n, px }, solid);
    c.round_edge(r, 124. * k, shade(0.6), shade(0.19));
    let light = |i: f32| shade(0.42 + 0.58 * (1. - (glow - i).abs()).clamp(0., 1.));
    let bar = |x: f32, w: f32, y: f32, color: u32| {
        let p = |x: f32| (r.l as f32 + x * k, r.t as f32 + y * k);
        c.line(&[p(x), p(x + w)], color, 44. * k);
    };
    bar(128., 128., 146., light(-1.));
    bar(216., 128., 236., light(0.));
    bar(128., 176., 326., light(1.));
    c.dot(r.l as f32 + 136. * k, r.t as f32 + 236. * k, 34. * k, light(0.));
}
