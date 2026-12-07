use ab_glyph::{Font as _, FontArc, GlyphId, Point, PxScale, PxScaleFont, ScaleFont};
use core_maths::CoreFloat;

use crate::Canvas;

pub struct Font {
    inner: FontArc,
}

impl core::fmt::Debug for Font {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str("Font")
    }
}

impl Clone for Font {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

#[derive(Clone)]
pub struct FontSet {
    pub regular: Font,
    pub bold: Font,
}

impl Font {
    pub fn from_bytes(data: &'static [u8]) -> Option<Self> {
        FontArc::try_from_slice(data).ok().map(|inner| Self { inner })
    }

    fn scaled(&self, size: f32) -> PxScaleFont<&FontArc> {
        self.inner.as_scaled(PxScale::from(size))
    }

    pub fn line_height(&self, size: f32) -> i32 {
        self.scaled(size).height().ceil() as i32
    }

    pub fn ascent(&self, size: f32) -> i32 {
        self.scaled(size).ascent().ceil() as i32
    }

    pub fn text_width(&self, text: &str, size: f32) -> f32 {
        let scaled = self.scaled(size);
        let mut x = 0.0f32;
        let mut prev: Option<GlyphId> = None;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                x += scaled.kern(p, id);
            }
            x += scaled.h_advance(id);
            prev = Some(id);
        }
        x
    }

    pub fn draw_text(&self, canvas: &mut Canvas, x: i32, y_top: i32, text: &str, gray: u8, size: f32) {
        let scaled = self.scaled(size);
        let baseline = y_top as f32 + scaled.ascent();
        let mut pen_x = x as f32;
        let mut prev: Option<GlyphId> = None;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                pen_x += scaled.kern(p, id);
            }
            let glyph = id.with_scale_and_position(
                PxScale::from(size),
                Point {
                    x: pen_x,
                    y: baseline,
                },
            );
            if let Some(outlined) = self.inner.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let min_x = bounds.min.x as i32;
                let min_y = bounds.min.y as i32;
                outlined.draw(|dx, dy, coverage| {
                    if coverage > 0.0 {
                        canvas.blend(min_x + dx as i32, min_y + dy as i32, gray, coverage);
                    }
                });
            }
            pen_x += scaled.h_advance(id);
            prev = Some(id);
        }
    }
}

impl Canvas {
    pub fn text_font(&mut self, font: &Font, x: i32, y: i32, text: &str, gray: u8, size: f32) {
        font.draw_text(self, x, y, text, gray, size);
    }
}
