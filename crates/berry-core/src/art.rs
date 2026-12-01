use color_quant::NeuQuant;
use image::imageops::FilterType;

/// A cover after the berry filter: every pixel is an index into a palette of up to 256 colours.
pub struct Quantized {
    pub width: u32,
    pub height: u32,
    /// The colours, three bytes (r, g, b) each.
    pub palette: Vec<u8>,
    /// One palette index per pixel, row by row.
    pub indices: Vec<u8>,
}

/// Decode an image, fit it inside max_w x max_h pixels (keeping its shape), and reduce it to its
/// best 256 colours with dithering. `None` if the bytes aren't an image berry can read.
pub fn quantize(bytes: &[u8], max_w: u32, max_h: u32) -> Option<Quantized> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = img.resize(max_w.max(1), max_h.max(1), FilterType::Lanczos3).to_rgba8();
    let (w, h) = img.dimensions();

    // flatten any transparency onto black, then pick the best 256 colours
    let mut rgba = img.into_raw();
    for px in rgba.chunks_mut(4) {
        let a = px[3] as u32;
        for c in &mut px[..3] { *c = (*c as u32 * a / 255) as u8; }
        px[3] = 255;
    }
    let nq = NeuQuant::new(10, 256, &rgba);
    let indices = dither(&rgba, w as usize, h as usize, &nq);
    Some(Quantized { width: w, height: h, palette: nq.color_map_rgb(), indices })
}

impl Quantized {
    /// The picture as plain RGBA bytes (fully opaque), for anything that doesn't speak Sixel.
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.indices.len() * 4);
        for &i in &self.indices {
            let c = &self.palette[i as usize * 3..i as usize * 3 + 3];
            out.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
        out
    }
}

/// Map each pixel to its nearest palette colour with Floyd-Steinberg dithering,
/// so smooth gradients don't band into flat patches.
fn dither(rgba: &[u8], w: usize, h: usize, nq: &NeuQuant) -> Vec<u8> {
    let palette = nq.color_map_rgb();
    let mut buf: Vec<[f32; 3]> = rgba.chunks(4).map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let c = buf[i].map(|v| v.clamp(0.0, 255.0));
            let idx = nq.index_of(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
            out[i] = idx as u8;
            let chosen = &palette[idx * 3..idx * 3 + 3];
            let err = [c[0] - chosen[0] as f32, c[1] - chosen[1] as f32, c[2] - chosen[2] as f32];
            let mut spread = |xx: isize, yy: usize, f: f32| {
                if xx >= 0 && (xx as usize) < w && yy < h {
                    let px = &mut buf[yy * w + xx as usize];
                    for k in 0..3 { px[k] += err[k] * f; }
                }
            };
            spread(x as isize + 1, y, 7.0 / 16.0);
            spread(x as isize - 1, y + 1, 3.0 / 16.0);
            spread(x as isize, y + 1, 5.0 / 16.0);
            spread(x as isize + 1, y + 1, 1.0 / 16.0);
        }
    }
    out
}

pub struct Mosaic {
    pub cols: u16,
    pub rows: u16,

    pub cells: Vec<Option<([u8; 3], Option<[u8; 3]>)>>,
}

pub fn mosaic(bytes: &[u8], cols: u16, rows: u16) -> Option<Mosaic> {
    if cols == 0 || rows == 0 { return None; }
    let img = image::load_from_memory(bytes).ok()?.to_rgb8();
    let scale = (cols as f32 / img.width() as f32).min(rows as f32 * 2.0 / img.height() as f32);
    let w = ((img.width() as f32 * scale).round() as u32).clamp(1, cols as u32);
    let h = (((img.height() as f32 * scale) / 2.0).round() as u32 * 2).clamp(2, rows as u32 * 2);
    let small = image::imageops::resize(&img, w, h, FilterType::Triangle);
    let (left, top) = ((cols as u32 - w) / 2, (rows as u32 * 2 - h) / 4);
    let px = |x: u32, y: u32| small.get_pixel(x, y).0;
    let mut cells = Vec::with_capacity(cols as usize * rows as usize);
    for r in 0..rows as u32 {
        for c in 0..cols as u32 {
            let inside = r >= top && c >= left && c - left < w && (r - top) * 2 < h;
            cells.push(inside.then(|| {
                let (x, y) = (c - left, (r - top) * 2);
                (px(x, y), (y + 1 < h).then(|| px(x, y + 1)))
            }));
        }
    }
    Some(Mosaic { cols, rows, cells })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_a_cover() {
        // a 300x200 gradient, as a PNG, squeezed into a 120x120 box
        let img = image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([(x * 255 / 299) as u8, (y * 255 / 199) as u8, 128]));
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let q = quantize(&png, 120, 120).unwrap();
        assert_eq!((q.width, q.height), (120, 80)); // shape kept
        assert!(q.palette.len() <= 256 * 3 && q.palette.len() % 3 == 0);
        assert_eq!(q.indices.len(), 120 * 80);
        assert!(q.indices.iter().all(|&i| (i as usize) < q.palette.len() / 3));
        assert_eq!(q.to_rgba().len(), 120 * 80 * 4);
        assert!(quantize(b"not an image", 10, 10).is_none());
    }

    fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb(f(x, y)));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn mosaic_of_a_square_cover() {
        // top half red, bottom half blue, in a 20 by 10 cell box: 20 by 20 pixels, filling it
        let m = mosaic(&png(100, 100, |_, y| if y < 50 { [255, 0, 0] } else { [0, 0, 255] }), 20, 10).unwrap();
        assert_eq!(m.cells.len(), 200);
        assert!(m.cells.iter().all(|c| c.is_some()));
        assert_eq!(m.cells[0], Some(([255, 0, 0], Some([255, 0, 0]))));
        assert_eq!(m.cells[199], Some(([0, 0, 255], Some([0, 0, 255]))));
    }

    #[test]
    fn mosaic_of_a_wide_picture_in_a_square_box() {
        // 16:9 in a 20x10 box: 20 wide, about 11 pixels (6 cells) tall, centred, blank rows around it
        let m = mosaic(&png(160, 90, |_, _| [0, 200, 0]), 20, 10).unwrap();
        let filled: Vec<usize> = (0..10).filter(|r| m.cells[r * 20].is_some()).collect();
        assert_eq!(filled, vec![2, 3, 4, 5, 6, 7]);
        assert!(mosaic(b"not an image", 20, 10).is_none());
    }
}
