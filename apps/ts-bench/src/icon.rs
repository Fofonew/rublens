//! Application icon files, drawn by the overlay engine like the notification
//! icon: a single drawing for the taskbar, the Start menu and the installer.

use anyhow::{Context, Result};
use std::path::Path;
use ts_overlay::{Style, app_icon};

/// Sizes Windows picks from, from the small icons at 100 % to the large ones.
const ICON_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];
/// Small picture of the installer, at the top right of its pages: 100 % to
/// 200 % scaling.
const SMALL_SIZES: [u32; 3] = [58, 87, 116];
/// Large picture, on the last page: 100 % to 200 % scaling.
const LARGE_SIZES: [(u32, u32); 3] = [(164, 314), (246, 471), (328, 628)];
/// Background of the large picture (the one of the cards).
const BACKGROUND: [u8; 3] = [0x0D, 0x0F, 0x10];

pub fn write(out: &Path) -> Result<()> {
    let style = Style::default();
    let draw = |size: u32| app_icon(size, &style).with_context(|| format!("icon of {size} px"));
    std::fs::create_dir_all(out)?;
    let images = ICON_SIZES.iter().map(|&s| Ok((s, draw(s)?))).collect::<Result<Vec<_>>>()?;
    std::fs::write(out.join("rublens.ico"), ico(&images)?)?;
    for size in SMALL_SIZES {
        std::fs::write(out.join(format!("setup-small-{size}.png")), png(size, size, &draw(size)?)?)?;
    }
    for (w, h) in LARGE_SIZES {
        let size = w / 2;
        std::fs::write(out.join(format!("setup-large-{w}.png")), png(w, h, &centered(w, h, size, &draw(size)?))?)?;
    }
    println!("icon written to {}", out.display());
    Ok(())
}

/// `icon` (`size` × `size`, RGBA) in the middle of an opaque `w` × `h` picture.
fn centered(w: u32, h: u32, size: u32, icon: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = (0..w * h).flat_map(|_| [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 255]).collect();
    let (left, top) = ((w - size) / 2, (h - size) / 2);
    for (i, src) in icon.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (left + i as u32 % size, top + i as u32 / size);
        let dst = &mut out[((y * w + x) * 4) as usize..][..3];
        let a = u32::from(src[3]);
        for (d, &s) in dst.iter_mut().zip(src) {
            *d = ((u32::from(s) * a + u32::from(*d) * (255 - a) + 127) / 255) as u8;
        }
    }
    out
}

fn png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgba)?;
    Ok(out)
}

/// `.ico` file. 256 px is stored as PNG (as Windows expects), the others as
/// plain bitmaps, which every tool reads.
fn ico(images: &[(u32, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut entries = Vec::new();
    for (size, rgba) in images {
        entries.push((*size, if *size >= 256 { png(*size, *size, rgba)? } else { bitmap(*size, rgba) }));
    }
    let mut out = Vec::new();
    for v in [0u16, 1, entries.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    let mut offset = 6 + 16 * entries.len() as u32;
    for (size, data) in &entries {
        // 0 stands for 256.
        let side = u8::try_from(*size).unwrap_or(0);
        out.extend([side, side, 0, 0]);
        out.extend(1u16.to_le_bytes()); // planes
        out.extend(32u16.to_le_bytes()); // bits per pixel
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in entries {
        out.extend(data);
    }
    Ok(out)
}

/// Icon bitmap: header, BGRA rows from the bottom, then the 1-bit mask (empty,
/// the alpha channel is used).
fn bitmap(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mask_stride = size.div_ceil(32) * 4;
    let mut out = Vec::new();
    // Twice the height: colors, then mask.
    for v in [40, size, size * 2] {
        out.extend(v.to_le_bytes());
    }
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    for v in [0, size * size * 4 + mask_stride * size, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for row in rgba.chunks_exact(size as usize * 4).rev() {
        for px in row.as_chunks::<4>().0 {
            out.extend([px[2], px[1], px[0], px[3]]);
        }
    }
    out.resize(out.len() + (mask_stride * size) as usize, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_entries_point_at_their_images() {
        let images: Vec<_> = [16u32, 256].map(|s| (s, vec![0x80; (s * s * 4) as usize])).into();
        let data = ico(&images).unwrap();
        let u32_at = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!(&data[..6], &[0, 0, 1, 0, 2, 0]);
        let (len, offset) = (u32_at(6 + 8), u32_at(6 + 12));
        assert_eq!((data[6], offset, u32_at(offset), u32_at(offset + 8)), (16, 38, 40, 32));
        assert_eq!(len, 40 + 16 * 16 * 4 + 16 * 4);
        let (len, offset) = (u32_at(22 + 8), u32_at(22 + 12));
        assert_eq!(data[22], 0, "256 is written 0");
        assert!(data[offset..].starts_with(b"\x89PNG"));
        assert_eq!(offset + len, data.len());
    }
}
