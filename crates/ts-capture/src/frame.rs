//! Image capturée.

use std::io::{BufReader, BufWriter, Write};
use std::path::Path;
use ts_platform::{Point, Rect};

/// Image BGRA 8 bits, lignes contiguës, de haut en bas.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Position du pixel (0, 0) sur le bureau virtuel.
    pub origin: Point,
    pub bgra: Vec<u8>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame").field("width", &self.width).field("height", &self.height).field("origin", &self.origin).finish()
    }
}

impl Frame {
    /// Rectangle couvert sur le bureau virtuel.
    pub fn rect(&self) -> Rect {
        Rect::from_xywh(self.origin.x, self.origin.y, self.width, self.height)
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = ((y * self.width + x) * 4) as usize;
        self.bgra.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]])
    }

    /// Composantes (R, G, B) du pixel en coordonnées **locales**, sans contrôle
    /// de bornes autre que celui de la tranche (pour les boucles de détection).
    #[inline]
    pub fn rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.bgra[i + 2], self.bgra[i + 1], self.bgra[i]]
    }

    /// Convertit un rectangle du bureau virtuel en rectangle local, rogné à l'image.
    pub fn to_local(&self, r: Rect) -> Option<Rect> {
        let local = Rect::new(r.left - self.origin.x, r.top - self.origin.y, r.right - self.origin.x, r.bottom - self.origin.y);
        local.intersect(&Rect::from_xywh(0, 0, self.width, self.height))
    }

    /// Sous-image (coordonnées du bureau virtuel), rognée à l'image.
    pub fn crop(&self, r: Rect) -> Option<Frame> {
        let l = self.to_local(r)?;
        let (w, h) = (l.width(), l.height());
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for y in l.top..l.bottom {
            let start = ((y as u32 * self.width + l.left as u32) * 4) as usize;
            bgra.extend_from_slice(&self.bgra[start..start + (w * 4) as usize]);
        }
        Some(Frame { width: w, height: h, origin: Point::new(self.origin.x + l.left, self.origin.y + l.top), bgra })
    }

    /// Lit un PNG (gris, RGB ou RGBA ; 8 ou 16 bits), placé à `origin`.
    pub fn load_png(path: &Path, origin: Point) -> std::io::Result<Frame> {
        let mut dec = png::Decoder::new(BufReader::new(std::fs::File::open(path)?));
        dec.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = dec.read_info().map_err(std::io::Error::other)?;
        let size = reader.output_buffer_size().ok_or_else(|| std::io::Error::other("image trop grande"))?;
        let mut buf = vec![0; size];
        let info = reader.next_frame(&mut buf).map_err(std::io::Error::other)?;
        let (w, h) = (info.width, info.height);
        let channels = match info.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => return Err(std::io::Error::other("palette non développée")),
        };
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let line = &buf[y * info.line_size..y * info.line_size + w as usize * channels];
            for px in line.chunks_exact(channels) {
                let (r, g, b) = if channels < 3 { (px[0], px[0], px[0]) } else { (px[0], px[1], px[2]) };
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
        }
        Ok(Frame { width: w, height: h, origin, bgra })
    }

    /// Conversion en RGBA (pour l'export PNG ou les bibliothèques d'image).
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = self.bgra.clone();
        for px in out.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        out
    }

    /// Enregistre l'image en PNG.
    pub fn save_png(&self, path: &Path) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        let mut w = BufWriter::new(file);
        {
            let mut enc = png::Encoder::new(&mut w, self.width, self.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            let mut writer = enc.write_header().map_err(std::io::Error::other)?;
            writer.write_image_data(&self.to_rgba()).map_err(std::io::Error::other)?;
        }
        w.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_conversion_and_png_roundtrip() {
        let f = Frame { width: 2, height: 1, origin: Point::new(10, 20), bgra: vec![1, 2, 3, 255, 4, 5, 6, 255] };
        assert_eq!(f.to_rgba(), vec![3, 2, 1, 255, 6, 5, 4, 255]);
        assert_eq!(f.pixel(1, 0), Some([4, 5, 6, 255]));
        assert_eq!(f.pixel(2, 0), None);
        assert_eq!(f.rect(), Rect::new(10, 20, 12, 21));
        let path = std::env::temp_dir().join(format!("ts-capture-test-{}.png", std::process::id()));
        f.save_png(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[1..4], b"PNG");
        let back = Frame::load_png(&path, Point::new(10, 20)).unwrap();
        assert_eq!(back.bgra, f.bgra);
        assert_eq!(back.rgb(1, 0), [6, 5, 4]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn crop_in_desktop_coordinates() {
        // 3×2, valeur = indice du pixel.
        let bgra = (0..6u8).flat_map(|i| [i, i, i, 255]).collect();
        let f = Frame { width: 3, height: 2, origin: Point::new(100, 50), bgra };
        let c = f.crop(Rect::new(101, 50, 200, 51)).unwrap();
        assert_eq!((c.width, c.height, c.origin), (2, 1, Point::new(101, 50)));
        assert_eq!(c.rgb(0, 0), [1, 1, 1]);
        assert_eq!(c.rgb(1, 0), [2, 2, 2]);
        assert!(f.crop(Rect::new(0, 0, 10, 10)).is_none());
    }
}
