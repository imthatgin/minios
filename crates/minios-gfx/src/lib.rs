#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use core_maths::CoreFloat;

mod font8x8_data;

pub mod draw;
pub mod font;

pub use draw::DrawCmd;
pub use font::{Font, FontSet};

pub const BLACK: u8 = 0x00;
pub const DARK: u8 = 0x40;
pub const GRAY: u8 = 0x80;
pub const LIGHT: u8 = 0xC0;
pub const WHITE: u8 = 0xFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }
}

pub struct Canvas {
    w: u16,
    h: u16,
    buf: Vec<u8>,
}

impl Canvas {
    pub fn new(w: u16, h: u16) -> Self {
        Self {
            w,
            h,
            buf: alloc::vec![WHITE; w as usize * h as usize],
        }
    }

    pub fn width(&self) -> u16 {
        self.w
    }

    pub fn height(&self) -> u16 {
        self.h
    }

    pub fn clear(&mut self, gray: u8) {
        self.buf.fill(gray);
    }

    pub fn get(&self, x: u16, y: u16) -> u8 {
        self.buf[y as usize * self.w as usize + x as usize]
    }

    pub fn set(&mut self, x: i32, y: i32, gray: u8) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        self.buf[y as usize * self.w as usize + x as usize] = gray;
    }

    pub fn blend(&mut self, x: i32, y: i32, gray: u8, alpha: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || alpha <= 0.0 {
            return;
        }
        let i = y as usize * self.w as usize + x as usize;
        let bg = self.buf[i] as f32;
        let fg = gray as f32;
        let v = bg + (fg - bg) * alpha.min(1.0);
        self.buf[i] = v.round() as u8;
    }

    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, gray: u8) {
        let mut x = x0;
        let mut y = y0;
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.set(x, y, gray);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    pub fn rect_fill(&mut self, x: i32, y: i32, w: i32, h: i32, gray: u8) {
        for yy in y..(y + h) {
            for xx in x..(x + w) {
                self.set(xx, yy, gray);
            }
        }
    }

    pub fn rect_stroke(&mut self, x: i32, y: i32, w: i32, h: i32, gray: u8) {
        let x1 = x + w - 1;
        let y1 = y + h - 1;
        self.line(x, y, x1, y, gray);
        self.line(x, y1, x1, y1, gray);
        self.line(x, y, x, y1, gray);
        self.line(x1, y, x1, y1, gray);
    }

    pub fn circle_fill(&mut self, cx: i32, cy: i32, r: i32, gray: u8) {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r * r {
                    self.set(cx + dx, cy + dy, gray);
                }
            }
        }
    }

    pub fn circle_stroke(&mut self, cx: i32, cy: i32, r: i32, gray: u8) {
        let mut x = r;
        let mut y = 0;
        let mut err = 1 - r;
        while x >= y {
            self.set(cx + x, cy + y, gray);
            self.set(cx + y, cy + x, gray);
            self.set(cx - y, cy + x, gray);
            self.set(cx - x, cy + y, gray);
            self.set(cx - x, cy - y, gray);
            self.set(cx - y, cy - x, gray);
            self.set(cx + y, cy - x, gray);
            self.set(cx + x, cy - y, gray);
            y += 1;
            if err < 0 {
                err += 2 * y + 1;
            } else {
                x -= 1;
                err += 2 * (y - x) + 1;
            }
        }
    }

    pub fn text(&mut self, x: i32, y: i32, s: &str, gray: u8, scale: i32) {
        let mut ox = x;
        for ch in s.chars() {
            self.glyph(ox, y, ch, gray, scale);
            ox += 8 * scale;
        }
    }

    fn glyph(&mut self, x: i32, y: i32, ch: char, gray: u8, scale: i32) {
        let code = ch as usize;
        if code >= 128 {
            self.rect_fill(x, y, 8 * scale, 8 * scale, gray);
            return;
        }
        let bits = font8x8_data::BASIC_FONT[code].1;
        for (row, byte) in bits.iter().enumerate() {
            for col in 0..8u8 {
                if byte & (1 << col) != 0 {
                    let px = x + col as i32 * scale;
                    let py = y + row as i32 * scale;
                    self.rect_fill(px, py, scale, scale, gray);
                }
            }
        }
    }

    pub fn text_width(s: &str, scale: i32) -> i32 {
        8 * scale * s.chars().count() as i32
    }
}

pub const PLANE_PALETTE: [u8; 4] = [0x00, 0x55, 0xAA, 0xFF];

pub struct Plane2 {
    w: u16,
    h: u16,
    buf: Vec<u8>,
}

impl Plane2 {
    pub fn new(w: u16, h: u16) -> Self {
        Self {
            w,
            h,
            buf: alloc::vec![3u8; w as usize * h as usize],
        }
    }

    pub fn width(&self) -> u16 {
        self.w
    }

    pub fn height(&self) -> u16 {
        self.h
    }

    pub fn get(&self, x: u16, y: u16) -> u8 {
        self.buf[y as usize * self.w as usize + x as usize] & 3
    }

    pub fn gray(&self, x: u16, y: u16) -> u8 {
        PLANE_PALETTE[self.get(x, y) as usize]
    }

    pub fn from_canvas(canvas: &Canvas) -> Self {
        let w = canvas.w as usize;
        let h = canvas.h as usize;
        let mut plane = Self::new(canvas.w, canvas.h);
        for y in 0..h {
            for x in 0..w {
                let v = canvas.buf[y * w + x] as u32;
                let b = bayer(x as u32, y as u32) as u32;
                let level = ((v * 16 + b) >> 8) >> 2;
                plane.buf[y * w + x] = level as u8;
            }
        }
        plane
    }

    pub fn diff_rect(&self, other: &Plane2) -> Option<Rect> {
        if self.w != other.w || self.h != other.h {
            return Some(Rect::new(0, 0, self.w, self.h));
        }
        let w = self.w as i32;
        let h = self.h as i32;
        let mut x0 = w;
        let mut y0 = h;
        let mut x1 = -1;
        let mut y1 = -1;
        for y in 0..h as usize {
            let row = y * self.w as usize;
            for x in 0..w as usize {
                if self.buf[row + x] != other.buf[row + x] {
                    let xi = x as i32;
                    let yi = y as i32;
                    if xi < x0 {
                        x0 = xi;
                    }
                    if xi > x1 {
                        x1 = xi;
                    }
                    if yi < y0 {
                        y0 = yi;
                    }
                    if yi > y1 {
                        y1 = yi;
                    }
                }
            }
        }
        if x1 < 0 {
            return None;
        }
        Some(Rect::new(
            x0 as u16,
            y0 as u16,
            (x1 - x0 + 1) as u16,
            (y1 - y0 + 1) as u16,
        ))
    }
}

const BAYER: [[u16; 4]; 4] = [
    [0, 8, 2, 10],
    [12, 4, 14, 6],
    [3, 11, 1, 9],
    [15, 7, 13, 5],
];

fn bayer(x: u32, y: u32) -> u16 {
    BAYER[(y & 3) as usize][(x & 3) as usize]
}
