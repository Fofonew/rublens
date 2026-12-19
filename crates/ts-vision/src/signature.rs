//! Empreinte rapide d'une zone d'image, pour éviter d'enregistrer ou de relire
//! deux fois la même chose.

use ts_capture::Frame;
use ts_platform::Rect;

/// Empreinte FNV-1a des pixels de `rect` (coordonnées du bureau virtuel),
/// quantifiés sur 5 bits et échantillonnés une colonne sur deux : insensible
/// aux infimes variations de rendu, sensible au moindre changement de texte.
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
