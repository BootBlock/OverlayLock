//! Draws the centred `--message` with DirectWrite into a GDI bitmap, and copies it to the window
//! (OL8). Nothing here touches the graphics card: the first use of it in a process starts the
//! driver, which takes about 0.2 s.
//!
//! Without `--message` nothing here runs: the overlay class brush paints the background alone.

use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteBitmapRenderTarget1, IDWriteFactory,
    IDWriteGdiInterop, IDWriteRenderingParams, IDWriteTextFormat, IDWriteTextLayout,
    IDWriteTextRenderer,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateSolidBrush, DeleteObject, FillRect, HDC, MONITOR_DEFAULTTONEAREST,
    MonitorFromWindow, SRCCOPY,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{BOOL, HSTRING, Interface, w};

use crate::cli::MessageStyle;
use crate::colour::Colour;

#[allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "the code that `implement` makes does both"
)]
mod glyphs;

use glyphs::GlyphRenderer;

/// The share of the client width the text wraps at.
const WRAP_WIDTH: f32 = 0.8;

/// The pixels per inch at which one DIP is one pixel.
const BASE_DPI: f32 = 96.0;

/// The pixels around the ink of the text that smoothing may still colour.
const SMOOTHING_MARGIN: f32 = 2.0;

/// The family used when `--font` is absent, if it is installed.
const PREFERRED_FAMILY: &str = "Segoe UI Variable Display";

/// The family used when `--font` is absent and the preferred one is not installed.
const FALLBACK_FAMILY: &str = "Segoe UI";

/// The DirectWrite objects, the text format and the colours shared by every overlay.
pub struct TextRenderer {
    dwrite: IDWriteFactory,
    interop: IDWriteGdiInterop,
    format: IDWriteTextFormat,
    text: Vec<u16>,
    background: COLORREF,
    foreground: COLORREF,
}

impl TextRenderer {
    /// Initialises a new instance of the [`TextRenderer`] type for a message on a background.
    pub fn new(style: &MessageStyle, background: Colour) -> windows::core::Result<Self> {
        // SAFETY: plain factory constructor. The factory needs no COM apartment.
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }?;
        // SAFETY: plain call on the factory made above.
        let interop = unsafe { dwrite.GetGdiInterop() }?;
        let family = match &style.font {
            Some(font) => HSTRING::from(font.as_str()),
            None if family_exists(&dwrite, PREFERRED_FAMILY)? => HSTRING::from(PREFERRED_FAMILY),
            None => HSTRING::from(FALLBACK_FAMILY),
        };
        // A family that is not installed is not an error: DirectWrite falls back by itself.
        // SAFETY: the strings are valid for the call; `None` is the system font collection.
        let format = unsafe {
            dwrite.CreateTextFormat(
                &family,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size_points * BASE_DPI / 72.0,
                w!(""),
            )
        }?;
        // SAFETY: plain setters on the format made above.
        unsafe {
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        }
        Ok(Self {
            dwrite,
            interop,
            format,
            text: style.text.encode_utf16().collect(),
            background: background.to_colorref(),
            foreground: style.colour.to_colorref(),
        })
    }

    /// Paints the message over the background that the class brush left on `hwnd`. `hdc` is the
    /// device context of the paint.
    pub fn paint(&self, hwnd: HWND, hdc: HDC) -> windows::core::Result<()> {
        let mut client = RECT::default();
        // SAFETY: `client` is writable and `hwnd` is a live overlay.
        unsafe { GetClientRect(hwnd, &raw mut client) }?;
        // SAFETY: plain query of a live overlay.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        #[allow(clippy::cast_precision_loss, reason = "a DPI is a small integer")]
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / BASE_DPI };
        // The parameters of the overlay's own monitor, because each monitor can have its own
        // ClearType settings.
        // SAFETY: plain calls; a monitor handle that has gone stale is an error, not a fault.
        let parameters = unsafe {
            self.dwrite
                .CreateMonitorRenderingParams(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))
        }?;
        self.draw(hdc, (client.right, client.bottom), scale, &parameters)
    }

    /// Draws the message on `hdc`, centred in `size` pixels, at `scale` pixels for one DIP.
    fn draw(
        &self,
        hdc: HDC,
        size: (i32, i32),
        scale: f32,
        parameters: &IDWriteRenderingParams,
    ) -> windows::core::Result<()> {
        let (layout, origin_x) = self.layout(size, scale)?;
        let Some(ink) = ink(&layout, origin_x, size, scale)? else {
            return Ok(());
        };
        let (width, height) = (ink.right - ink.left, ink.bottom - ink.top);
        // SAFETY: `hdc` is the device context of the paint. The target owns its bitmap and its
        // device context, and frees both when it is dropped.
        let bitmap = unsafe {
            let bitmap = self.interop.CreateBitmapRenderTarget(
                Some(hdc),
                width.unsigned_abs(),
                height.unsigned_abs(),
            )?;
            bitmap.SetPixelsPerDip(scale)?;
            bitmap.cast::<IDWriteBitmapRenderTarget1>()?
        };
        // SAFETY: plain query; the device context lives as long as `bitmap`.
        let memory = unsafe { bitmap.GetMemoryDC() };
        fill(memory, width, height, self.background);
        let glyphs: IDWriteTextRenderer = GlyphRenderer {
            dwrite: self.dwrite.clone(),
            bitmap,
            parameters: parameters.clone(),
            colour: self.foreground,
            scale,
        }
        .into();
        #[allow(
            clippy::cast_precision_loss,
            reason = "monitor sizes are far below 2^24"
        )]
        let (left, top) = (ink.left as f32 / scale, ink.top as f32 / scale);
        // SAFETY: the layout and the renderer are valid for the call. The renderer holds the
        // bitmap, so `memory` is valid until the copy is done.
        unsafe {
            layout.Draw(None, &glyphs, origin_x - left, -top)?;
            BitBlt(
                hdc,
                ink.left,
                ink.top,
                width,
                height,
                Some(memory),
                0,
                0,
                SRCCOPY,
            )
        }
    }

    /// Lays the text out at 80 % of the client width and the full client height, in DIPs, and
    /// returns the layout with the x coordinate that centres it.
    fn layout(
        &self,
        (width, height): (i32, i32),
        scale: f32,
    ) -> windows::core::Result<(IDWriteTextLayout, f32)> {
        #[allow(
            clippy::cast_precision_loss,
            reason = "monitor sizes are far below 2^24"
        )]
        let (width, height) = (width as f32 / scale, height as f32 / scale);
        let wrap = width * WRAP_WIDTH;
        // SAFETY: the text and the format are valid for the call.
        let layout = unsafe {
            self.dwrite
                .CreateTextLayout(&self.text, &self.format, wrap, height)
        }?;
        Ok((layout, (width - wrap) / 2.0))
    }
}

/// Gets the pixels that the glyphs of `layout` cover, clipped to the client area. Returns `None`
/// if there are none, as for a message of spaces.
fn ink(
    layout: &IDWriteTextLayout,
    origin_x: f32,
    (width, height): (i32, i32),
    scale: f32,
) -> windows::core::Result<Option<RECT>> {
    // SAFETY: plain queries of the layout.
    let (overhang, box_width, box_height) = unsafe {
        (
            layout.GetOverhangMetrics()?,
            layout.GetMaxWidth(),
            layout.GetMaxHeight(),
        )
    };
    // Each overhang is the distance from an edge of the layout box out to the ink, and is negative
    // for ink inside the box.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a cast from f32 saturates, and the clip follows"
    )]
    let pixel = |dips: f32, margin: f32| (dips * scale + margin) as i32;
    let ink = RECT {
        left: pixel(origin_x - overhang.left, -SMOOTHING_MARGIN).max(0),
        top: pixel(-overhang.top, -SMOOTHING_MARGIN).max(0),
        right: pixel(
            origin_x + box_width + overhang.right,
            SMOOTHING_MARGIN + 1.0,
        )
        .min(width),
        bottom: pixel(box_height + overhang.bottom, SMOOTHING_MARGIN + 1.0).min(height),
    };
    Ok((ink.left < ink.right && ink.top < ink.bottom).then_some(ink))
}

/// Fills a device context from its origin with one colour.
fn fill(hdc: HDC, width: i32, height: i32, colour: COLORREF) {
    let area = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    // SAFETY: plain GDI calls; the brush is freed here and is selected nowhere.
    unsafe {
        let brush = CreateSolidBrush(colour);
        FillRect(hdc, &raw const area, brush);
        let _ = DeleteObject(brush.into());
    }
}

fn family_exists(dwrite: &IDWriteFactory, family: &str) -> windows::core::Result<bool> {
    let mut collection = None;
    // SAFETY: the out pointer is valid.
    unsafe { dwrite.GetSystemFontCollection(&raw mut collection, false) }?;
    let collection = collection.ok_or_else(windows::core::Error::empty)?;
    let mut index = 0u32;
    let mut exists = BOOL::default();
    // SAFETY: the name is a valid wide string and both out pointers are valid.
    unsafe { collection.FindFamilyName(&HSTRING::from(family), &raw mut index, &raw mut exists) }?;
    Ok(exists.as_bool())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel,
        ReleaseDC, SelectObject,
    };

    use super::{TextRenderer, fill};
    use crate::cli::MessageStyle;
    use crate::colour::Colour;

    const SIZE: (i32, i32) = (320, 200);
    const BACKGROUND: Colour = Colour::hex(0x20_4060);
    const FOREGROUND: Colour = Colour::hex(0xFF_D040);

    /// Draws `text` on a client area of [`SIZE`] pixels and returns the box of the pixels that
    /// are not background, with every colour in it.
    fn draw(text: &str, size_points: f32) -> (Option<RECT>, HashSet<u32>) {
        let style = MessageStyle {
            text: text.to_owned(),
            font: None,
            size_points,
            colour: FOREGROUND,
        };
        let renderer = TextRenderer::new(&style, BACKGROUND).expect("the renderer builds");
        // SAFETY: plain call.
        let parameters =
            unsafe { renderer.dwrite.CreateRenderingParams() }.expect("the system has some");
        // SAFETY: every object is made, used and freed here, and each call gets live ones.
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, SIZE.0, SIZE.1);
            let old = SelectObject(memory, bitmap.into());
            fill(memory, SIZE.0, SIZE.1, BACKGROUND.to_colorref());
            let drawn = renderer.draw(memory, SIZE, 1.0, &parameters);
            let pixels: Vec<(i32, i32, COLORREF)> = (0..SIZE.1)
                .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
                .map(|(x, y)| (x, y, GetPixel(memory, x, y)))
                .filter(|&(.., colour)| colour != BACKGROUND.to_colorref())
                .collect();
            SelectObject(memory, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            drawn.expect("the text draws");
            let ink = pixels.iter().fold(None, |ink: Option<RECT>, &(x, y, _)| {
                let ink = ink.unwrap_or(RECT {
                    left: x,
                    top: y,
                    right: x,
                    bottom: y,
                });
                Some(RECT {
                    left: ink.left.min(x),
                    top: ink.top.min(y),
                    right: ink.right.max(x),
                    bottom: ink.bottom.max(y),
                })
            });
            let colours = pixels.iter().map(|&(.., colour)| colour.0).collect();
            (ink, colours)
        }
    }

    #[test]
    fn the_message_is_centred_and_in_its_own_colour() {
        let (ink, colours) = draw("HHH", 36.0);
        let ink = ink.expect("the text has ink");
        assert!(colours.contains(&FOREGROUND.to_colorref().0));
        assert!((ink.left + ink.right - SIZE.0).abs() <= 4, "{ink:?}");
        // The capitals sit a little off the middle of their line.
        assert!((ink.top + ink.bottom - SIZE.1).abs() <= 24, "{ink:?}");
    }

    /// The bitmap is as large as the text at most, and never larger than the monitor.
    #[test]
    fn a_message_larger_than_the_monitor_fills_it_with_smooth_edges() {
        let (ink, colours) = draw("OOO", 400.0);
        let ink = ink.expect("the text has ink");
        assert!(colours.contains(&FOREGROUND.to_colorref().0));
        assert!(colours.len() > 8, "the edges are not smooth: {colours:?}");
        assert_eq!((ink.top, ink.bottom), (0, SIZE.1 - 1));
    }

    #[test]
    fn a_message_with_no_ink_leaves_the_background() {
        assert_eq!(draw("   ", 36.0).0, None);
    }
}
