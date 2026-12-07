use alloc::string::String;

use crate::{Canvas, Font};

#[derive(Clone, Debug)]
pub enum DrawCmd {
    Clear { gray: u8 },
    Line { x0: i32, y0: i32, x1: i32, y1: i32, gray: u8 },
    RectFill { x: i32, y: i32, w: i32, h: i32, gray: u8 },
    RectStroke { x: i32, y: i32, w: i32, h: i32, gray: u8 },
    CircleFill { cx: i32, cy: i32, r: i32, gray: u8 },
    CircleStroke { cx: i32, cy: i32, r: i32, gray: u8 },
    Text { x: i32, y: i32, text: String, gray: u8, size: i32, font: Font },
}

impl Canvas {
    pub fn apply(&mut self, cmd: &DrawCmd) {
        match cmd {
            DrawCmd::Clear { gray } => self.clear(*gray),
            DrawCmd::Line { x0, y0, x1, y1, gray } => self.line(*x0, *y0, *x1, *y1, *gray),
            DrawCmd::RectFill { x, y, w, h, gray } => self.rect_fill(*x, *y, *w, *h, *gray),
            DrawCmd::RectStroke { x, y, w, h, gray } => self.rect_stroke(*x, *y, *w, *h, *gray),
            DrawCmd::CircleFill { cx, cy, r, gray } => self.circle_fill(*cx, *cy, *r, *gray),
            DrawCmd::CircleStroke { cx, cy, r, gray } => self.circle_stroke(*cx, *cy, *r, *gray),
            DrawCmd::Text { x, y, text, gray, size, font } => {
                self.text_font(font, *x, *y, text, *gray, *size as f32)
            }
        }
    }
}
