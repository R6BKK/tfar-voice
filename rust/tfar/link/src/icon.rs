//! The programs' icon, drawn: a microphone on a coloured disc. Also used by the build scripts.

/// Red, green, blue.
pub type Colour = [u8; 3];

/// Distance from a point to the line between two others.
fn to_line(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// What is at a point of the unit square: nothing, the disc, or the white microphone.
fn at(x: f32, y: f32, crossed: bool) -> Option<bool> {
    if (x - 0.5).hypot(y - 0.5) > 0.49 {
        return None;
    }
    if crossed {
        let d = to_line((x, y), (0.24, 0.24), (0.76, 0.76));
        if d < 0.045 {
            return Some(true);
        }
        if d < 0.09 {
            return Some(false);
        }
    }
    let body = to_line((x, y), (0.5, 0.3), (0.5, 0.46)) < 0.115;
    let ring = (x - 0.5).hypot(y - 0.46);
    let holder = y > 0.46 && (0.17..0.23).contains(&ring);
    let foot = to_line((x, y), (0.5, 0.68), (0.5, 0.77)) < 0.03 || to_line((x, y), (0.4, 0.79), (0.6, 0.79)) < 0.03;
    Some(body || holder || foot)
}

/// `size` x `size` pixels, each blue, green, red, alpha, from the top left.
#[must_use]
pub fn draw(size: usize, colour: Colour, crossed: bool) -> Vec<u8> {
    const FINE: usize = 5;
    let mut out = Vec::with_capacity(size * size * 4);
    for row in 0..size {
        for column in 0..size {
            let (mut sum, mut seen) = ([0u32; 3], 0u32);
            for i in 0..FINE * FINE {
                let place = |n: usize, sub: usize| (n as f32 + (sub as f32 + 0.5) / FINE as f32) / size as f32;
                if let Some(white) = at(place(column, i % FINE), place(row, i / FINE), crossed) {
                    let c = if white { [255; 3] } else { colour };
                    for (s, v) in sum.iter_mut().zip(c) {
                        *s += u32::from(v);
                    }
                    seen += 1;
                }
            }
            let mean = |v: u32| (v / seen.max(1)) as u8;
            let alpha = (seen * 255 / (FINE * FINE) as u32) as u8;
            out.extend([mean(sum[2]), mean(sum[1]), mean(sum[0]), alpha]);
        }
    }
    out
}

/// An .ico file with that picture in the usual sizes.
#[must_use]
pub fn ico(colour: Colour) -> Vec<u8> {
    const SIZES: [usize; 5] = [16, 24, 32, 48, 64];
    let mut directory = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut images = Vec::new();
    for size in SIZES {
        let pixels = draw(size, colour, false);
        let mask_row = size.div_ceil(32) * 4;
        let mut image = Vec::new();
        for n in [40, size as u32, size as u32 * 2] {
            image.extend(n.to_le_bytes());
        }
        image.extend([1, 0, 32, 0]);
        image.extend([0u8; 24]);
        // From the bottom up, then a mask that isn't needed with alpha.
        for row in pixels.chunks(size * 4).rev() {
            image.extend(row);
        }
        image.extend(vec![0u8; mask_row * size]);
        let offset = 6 + 16 * SIZES.len() + images.len();
        directory.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        directory.extend((image.len() as u32).to_le_bytes());
        directory.extend((offset as u32).to_le_bytes());
        images.extend(image);
    }
    directory.extend(images);
    directory
}
