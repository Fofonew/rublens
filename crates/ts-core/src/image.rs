//! Plain RGB image, shared by the image decoder, the icon store and the icon
//! comparison.

/// 8-bit RGB pixels, row by row, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbImage {
    /// `None` if `pixels` does not hold exactly `width × height` RGB triplets.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Option<RgbImage> {
        (pixels.len() == width as usize * height as usize * 3).then_some(RgbImage { width, height, pixels })
    }

    /// Pixel at `(x, y)`; the caller keeps coordinates inside the image.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (y as usize * self.width as usize + x as usize) * 3;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_must_match_the_pixels() {
        assert!(RgbImage::new(2, 1, vec![0; 6]).is_some());
        assert!(RgbImage::new(2, 2, vec![0; 6]).is_none());
        let img = RgbImage::new(2, 1, vec![1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(img.pixel(1, 0), [4, 5, 6]);
    }
}
