//! Capture GDI (`BitBlt` depuis l'écran).
//!
//! Simple et sans état. Fonctionne avec le jeu en mode fenêtré sans bordure
//! (le bureau est alors composé par DWM). Sans `CAPTUREBLT`, les fenêtres en
//! couche (« layered ») sont exclues de la capture : notre propre overlay
//! n'apparaît donc jamais dans les images analysées.

use crate::{CaptureError, Frame, ScreenCapturer, clamp_region};
use ts_platform::{Point, Rect};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDC, GetDIBits, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};

#[derive(Debug, Default)]
pub struct GdiCapturer;

impl GdiCapturer {
    pub fn new() -> Self {
        GdiCapturer
    }
}

/// Libère les ressources GDI même en cas d'erreur.
struct Guards {
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl Drop for Guards {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_invalid() {
                SelectObject(self.mem_dc, self.previous);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            if !self.mem_dc.is_invalid() {
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.screen_dc.is_invalid() {
                ReleaseDC(None::<HWND>, self.screen_dc);
            }
        }
    }
}

impl ScreenCapturer for GdiCapturer {
    fn name(&self) -> &'static str {
        "gdi"
    }

    fn capture(&mut self, region: Rect) -> Result<Frame, CaptureError> {
        let region = clamp_region(region, ts_platform::display::virtual_screen())?;
        let (w, h) = (region.width() as i32, region.height() as i32);
        unsafe {
            let mut g =
                Guards { screen_dc: HDC::default(), mem_dc: HDC::default(), bitmap: HBITMAP::default(), previous: HGDIOBJ::default() };
            g.screen_dc = GetDC(None);
            if g.screen_dc.is_invalid() {
                return Err(CaptureError::System("GetDC a échoué".into()));
            }
            g.mem_dc = CreateCompatibleDC(Some(g.screen_dc));
            if g.mem_dc.is_invalid() {
                return Err(CaptureError::System("CreateCompatibleDC a échoué".into()));
            }
            g.bitmap = CreateCompatibleBitmap(g.screen_dc, w, h);
            if g.bitmap.is_invalid() {
                return Err(CaptureError::System("CreateCompatibleBitmap a échoué".into()));
            }
            g.previous = SelectObject(g.mem_dc, g.bitmap.into());

            BitBlt(g.mem_dc, 0, 0, w, h, Some(g.screen_dc), region.left, region.top, SRCCOPY)
                .map_err(|e| CaptureError::System(format!("BitBlt : {e}")))?;

            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // négatif = lignes de haut en bas
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bgra = vec![0u8; (w * h * 4) as usize];
            // Le bitmap doit être désélectionné avant GetDIBits.
            SelectObject(g.mem_dc, g.previous);
            g.previous = HGDIOBJ::default();
            let lines = GetDIBits(g.mem_dc, g.bitmap, 0, h as u32, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            if lines != h {
                return Err(CaptureError::System(format!("GetDIBits a copié {lines} lignes sur {h}")));
            }
            // GDI laisse l'alpha à 0.
            for px in bgra.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
            Ok(Frame { width: w as u32, height: h as u32, origin: Point::new(region.left, region.top), bgra })
        }
    }
}
