//! Image decoding with the Windows Imaging Component (JPEG, PNG, BMP…), which
//! ships with Windows: no codec is bundled with the application.

use ts_core::RgbImage;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat24bppBGR, IWICImagingFactory, WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};

/// Largest decoded image accepted (pixels per side): item icons are a few
/// hundred pixels at most.
const MAX_SIDE: u32 = 4096;

/// Decodes an encoded image into RGB. Errors are returned as text, for the
/// log.
pub fn decode(bytes: &[u8]) -> Result<RgbImage, String> {
    // COM is needed by WIC; balanced below when this call initialised it.
    let initialised = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = decode_inner(bytes).map_err(|e| e.to_string());
    if initialised {
        unsafe { CoUninitialize() };
    }
    result.and_then(|(w, h, bgr)| {
        let mut rgb = bgr;
        for px in rgb.as_chunks_mut::<3>().0 {
            px.swap(0, 2);
        }
        RgbImage::new(w, h, rgb).ok_or_else(|| "decoded size mismatch".to_owned())
    })
}

fn decode_inner(bytes: &[u8]) -> windows::core::Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let bgr = WICConvertBitmapSource(&GUID_WICPixelFormat24bppBGR, &frame)?;
        let (mut w, mut h) = (0u32, 0u32);
        bgr.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
            return Err(windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, "image size out of range"));
        }
        let stride = w * 3;
        let mut buf = vec![0u8; (stride * h) as usize];
        bgr.CopyPixels(std::ptr::null(), stride, &mut buf)?;
        Ok((w, h, buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2×1 BMP: a red pixel then a blue one. BMP keeps the test free of any
    /// encoder; the WIC path is the same as for JPEG.
    fn bmp_2x1() -> Vec<u8> {
        let row = [0u8, 0, 255, 255, 0, 0, 0, 0]; // BGR red, BGR blue, padding to 4 bytes
        let mut b = Vec::new();
        b.extend_from_slice(b"BM");
        b.extend_from_slice(&(54u32 + row.len() as u32).to_le_bytes());
        b.extend_from_slice(&[0; 4]);
        b.extend_from_slice(&54u32.to_le_bytes());
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&2i32.to_le_bytes());
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&24u16.to_le_bytes());
        b.extend_from_slice(&[0; 24]);
        b.extend_from_slice(&row);
        b
    }

    #[test]
    fn decodes_to_rgb() {
        let img = decode(&bmp_2x1()).expect("WIC decodes a BMP");
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(img.pixel(0, 0), [255, 0, 0]);
        assert_eq!(img.pixel(1, 0), [0, 0, 255]);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(decode(b"not an image").is_err());
        assert!(decode(&[]).is_err());
    }
}
