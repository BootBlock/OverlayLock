//! The DirectWrite text renderer that draws the glyphs of the message into a GDI bitmap.

use std::ffi::c_void;

use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_GLYPH_RUN, DWRITE_GLYPH_RUN_DESCRIPTION, DWRITE_MATRIX, DWRITE_MEASURING_MODE,
    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_RENDERING_MODE_OUTLINE, DWRITE_STRIKETHROUGH,
    DWRITE_TEXT_ANTIALIAS_MODE, DWRITE_TEXT_ANTIALIAS_MODE_CLEARTYPE,
    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, DWRITE_UNDERLINE, IDWriteBitmapRenderTarget1,
    IDWriteFactory, IDWriteInlineObject, IDWritePixelSnapping_Impl, IDWriteRenderingParams,
    IDWriteTextRenderer, IDWriteTextRenderer_Impl,
};
use windows::core::{BOOL, IUnknown, Ref, implement};

/// Receives the glyph runs of a layout and draws each one into the bitmap, in one colour.
#[implement(IDWriteTextRenderer)]
pub struct GlyphRenderer {
    pub dwrite: IDWriteFactory,
    /// The bitmap that takes the glyphs.
    pub bitmap: IDWriteBitmapRenderTarget1,
    /// How the system wants text smoothed.
    pub parameters: IDWriteRenderingParams,
    /// The colour of every glyph.
    pub colour: COLORREF,
    /// The pixels for one DIP.
    pub scale: f32,
}

impl GlyphRenderer {
    /// Gets how to smooth a glyph run, as Direct2D would.
    ///
    /// DirectWrite recommends outlines for large glyphs. Those are smoothed in grey, because the
    /// coloured edges of `ClearType` would show. The bitmap draws an outline with no smoothing at
    /// all above some size, so the parameters then ask for the best smoothed mode by name. Every
    /// other run keeps the parameters, so a system that smooths nothing gets aliased text.
    fn smoothing(
        &self,
        run: &DWRITE_GLYPH_RUN,
        measuring: DWRITE_MEASURING_MODE,
    ) -> windows::core::Result<(DWRITE_TEXT_ANTIALIAS_MODE, IDWriteRenderingParams)> {
        let face = run
            .fontFace
            .as_ref()
            .ok_or_else(windows::core::Error::empty)?;
        let system = &self.parameters;
        // SAFETY: plain query of the font face of the run.
        let mode = unsafe {
            face.GetRecommendedRenderingMode(run.fontEmSize, self.scale, measuring, system)
        }?;
        if mode != DWRITE_RENDERING_MODE_OUTLINE {
            return Ok((DWRITE_TEXT_ANTIALIAS_MODE_CLEARTYPE, system.clone()));
        }
        // SAFETY: plain queries, and a constructor that takes plain values.
        let smoothed = unsafe {
            self.dwrite.CreateCustomRenderingParams(
                system.GetGamma(),
                system.GetEnhancedContrast(),
                system.GetClearTypeLevel(),
                system.GetPixelGeometry(),
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
            )
        }?;
        Ok((DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, smoothed))
    }
}

impl IDWritePixelSnapping_Impl for GlyphRenderer_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> windows::core::Result<BOOL> {
        Ok(BOOL::from(false))
    }

    fn GetCurrentTransform(
        &self,
        _: *const c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> windows::core::Result<()> {
        // SAFETY: DirectWrite passes a writable matrix.
        unsafe { self.bitmap.GetCurrentTransform(transform) }
    }

    fn GetPixelsPerDip(&self, _: *const c_void) -> windows::core::Result<f32> {
        Ok(self.scale)
    }
}

impl IDWriteTextRenderer_Impl for GlyphRenderer_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        baseline_x: f32,
        baseline_y: f32,
        measuring: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        // SAFETY: DirectWrite passes a glyph run that is valid for this call.
        unsafe {
            let (mode, parameters) = self.smoothing(&*run, measuring)?;
            self.bitmap.SetTextAntialiasMode(mode)?;
            self.bitmap.DrawGlyphRun(
                baseline_x,
                baseline_y,
                measuring,
                run,
                &parameters,
                self.colour,
                None,
            )
        }
    }

    // The message has one plain format, so DirectWrite never calls the three methods below.

    fn DrawUnderline(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: Ref<IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}
