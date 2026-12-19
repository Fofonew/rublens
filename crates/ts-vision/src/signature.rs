//! Fast fingerprint of an image area, to avoid saving or reading the same
//! thing twice.

use ts_capture::Frame;
use ts_platform::Rect;

/// FNV-1a fingerprint of the pixels of `rect` (virtual desktop coordinates),
/// quantized to 5 bits and sampled every other column: insensitive to tiny
/// rendering variations, sensitive to the slightest text change.
pub fn signature(frame: &Frame, rect: Rect) -> u64 {
    let Some(l) = frame.to_local(rect) else { return 0 };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for y in l.top as u32..l.bottom as u32 {
        for x in (l.left as u32..l.right as u32).step_by(2) {
            for c in frame.rgb(x, y) {
                h ^= u64::from(c >> 3);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    h ^ (u64::from(l.width()) << 48) ^ (u64::from(l.height()) << 32)
}
