//! Synthetic OCR noise, to evaluate the fuzzy search before having real
//! captures.

/// Minimal, reproducible pseudo-random generator (xorshift64*).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    pub fn chance(&mut self, p: f64) -> bool {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }
}

/// Typical OCR confusions on a condensed font.
fn confusable(c: char) -> Option<&'static str> {
    Some(match c {
        'l' => "I",
        'I' => "l",
        'i' => "l",
        '1' => "l",
        'O' => "0",
        'o' => "0",
        '0' => "O",
        'm' => "rn",
        'e' => "c",
        'c' => "e",
        'S' => "5",
        '5' => "S",
        'B' => "8",
        '8' => "B",
        'é' => "e",
        'è' => "e",
        ',' => ".",
        '.' => ",",
        'u' => "v",
        'n' => "m",
        _ => return None,
    })
}

/// Applies, character by character with probability `p`, a confusion, a
/// deletion or a stray space; sometimes truncates the name with "...".
pub fn corrupt(s: &str, p: f64, rng: &mut Rng) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if !rng.chance(p) {
            out.push(c);
            continue;
        }
        match rng.below(4) {
            0 | 1 => match confusable(c) {
                Some(r) => out.push_str(r),
                None => out.push(c),
            },
            2 => {} // character lost
            _ => {
                out.push(c);
                out.push(' ');
            }
        }
    }
    // 10 % of long names are truncated by the interface.
    let len = out.chars().count();
    if len > 30 && rng.chance(0.10) {
        let keep = 20 + rng.below(len - 25);
        out = out.chars().take(keep).collect::<String>() + "...";
    }
    out
}
