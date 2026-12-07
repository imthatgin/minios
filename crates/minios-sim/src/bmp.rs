use std::fs::File;
use std::io::Write;
use std::path::Path;

pub fn write_bmp(path: &Path, w: u16, h: u16, pixel: impl Fn(u16, u16) -> u8) -> std::io::Result<()> {
    let row = w as usize * 3;
    let pad = (4 - row % 4) % 4;
    let data_len = (row + pad) * h as usize;
    let mut out = Vec::with_capacity(54 + data_len);

    out.extend_from_slice(b"BM");
    le(&mut out, (54 + data_len) as u32, 4);
    le(&mut out, 0, 4);
    le(&mut out, 54, 4);
    le(&mut out, 40, 4);
    le(&mut out, w as u32, 4);
    le(&mut out, h as u32, 4);
    le(&mut out, 1, 2);
    le(&mut out, 24, 2);
    le(&mut out, 0, 4);
    le(&mut out, data_len as u32, 4);
    le(&mut out, 2835, 4);
    le(&mut out, 2835, 4);
    le(&mut out, 0, 4);
    le(&mut out, 0, 4);

    for y in (0..h).rev() {
        for x in 0..w {
            let gray = pixel(x, y);
            out.extend([gray, gray, gray]);
        }
        out.extend(std::iter::repeat_n(0, pad));
    }

    let mut file = File::create(path)?;
    file.write_all(&out)?;
    Ok(())
}

fn le(out: &mut Vec<u8>, value: u32, bytes: usize) {
    for i in 0..bytes {
        out.push((value >> (8 * i)) as u8);
    }
}
