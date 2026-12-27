//! Prototype from the audit: DirectWrite text through a GDI bitmap, with no Direct2D. It proved the
//! timing and the drawing. It is not finished code: stage 04 lists what it lacks. Not compiled.
use std::cell::RefCell;
use std::ffi::c_void;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::core::*;
#[implement(IDWriteTextRenderer)]
struct R { t: IDWriteBitmapRenderTarget, p: IDWriteRenderingParams, c: COLORREF, ppd: f32, err: RefCell<Option<Error>> }
impl IDWritePixelSnapping_Impl for R_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> { Ok(false.into()) }
    fn GetCurrentTransform(&self, _: *const c_void, m: *mut DWRITE_MATRIX) -> Result<()> { unsafe { self.t.GetCurrentTransform(m) } }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> { Ok(self.ppd) }
}
impl IDWriteTextRenderer_Impl for R_Impl {
    fn DrawGlyphRun(&self, _: *const c_void, x: f32, y: f32, m: DWRITE_MEASURING_MODE, g: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> Result<()> {
        unsafe { self.t.DrawGlyphRun(x, y, m, g, &self.p, self.c, None) }
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> { Ok(()) }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> { Ok(()) }
    fn DrawInlineObject(&self, _: *const c_void, _: f32, _: f32, _: Ref<IDWriteInlineObject>, _: BOOL, _: BOOL, _: Ref<IUnknown>) -> Result<()> { Ok(()) }
}
pub fn draw(dw: &IDWriteFactory, l: &IDWriteTextLayout, ox: f32, hdc: HDC, dpi: f32, bg: COLORREF, fg: COLORREF) -> Result<()> {
    unsafe {
        let mut m = DWRITE_TEXT_METRICS::default();
        l.GetMetrics(&mut m)?;
        let s = dpi / 96.0;
        let pad = 8.0;
        let (px, py) = (((ox + m.left - pad) * s).floor(), ((m.top - pad) * s).floor());
        let (w, h) = (((m.width + 2.0 * pad) * s).ceil() as i32, ((m.height + 2.0 * pad) * s).ceil() as i32);
        let t = dw.GetGdiInterop()?.CreateBitmapRenderTarget(Some(hdc), w as u32, h as u32)?;
        t.SetPixelsPerDip(s)?;
        let mdc = t.GetMemoryDC();
        let b = CreateSolidBrush(bg);
        FillRect(mdc, &RECT { left: 0, top: 0, right: w, bottom: h }, b);
        let _ = DeleteObject(b.into());
        let r: IDWriteTextRenderer = R { t: t.clone(), p: dw.CreateRenderingParams()?, c: fg, ppd: s, err: RefCell::new(None) }.into();
        l.Draw(None, &r, ox - px / s, -py / s)?;
        BitBlt(hdc, px as i32, py as i32, w, h, Some(mdc), 0, 0, SRCCOPY)
    }
}
