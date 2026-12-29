//! Invite code: twelve characters, easy to read aloud or paste in a chat.

use crate::GroupError;
use std::fmt;

/// Crockford's alphabet: no I, L, O or U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LENGTH: usize = 12;

/// Whoever has the code is in the squad: it is a secret, never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct InviteCode([u8; LENGTH]);

impl InviteCode {
    /// New code: 60 random bits.
    pub fn random() -> Result<Self, GroupError> {
        let mut bytes = [0u8; LENGTH];
        crate::crypto::random(&mut bytes)?;
        Ok(InviteCode(bytes.map(|b| ALPHABET[usize::from(b % 32)])))
    }

    /// Reads a code as people type it: any case, spaces and dashes ignored,
    /// O for 0, I and L for 1.
    pub fn parse(text: &str) -> Option<Self> {
        let mut code = [0u8; LENGTH];
        let mut n = 0;
        for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            let b = u8::try_from(c).ok().filter(|b| ALPHABET.contains(b))?;
            *code.get_mut(n)? = b;
            n += 1;
        }
        (n == LENGTH).then_some(InviteCode(code))
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// `K7QX-M2RP-9DTB`.
impl fmt::Display for InviteCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, b) in self.0.iter().enumerate() {
            if i > 0 && i % 4 == 0 {
                f.write_str("-")?;
            }
            write!(f, "{}", char::from(*b))?;
        }
        Ok(())
    }
}

impl fmt::Debug for InviteCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InviteCode(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_survives_being_typed() {
        let code = InviteCode::parse("K7QX-M2RP-90T1").unwrap();
        assert_eq!(code.to_string(), "K7QX-M2RP-90T1");
        assert_eq!(InviteCode::parse(" k7qx m2rp 9oti\n").as_ref(), Some(&code));
        assert_eq!(format!("{code:?}"), "InviteCode(…)", "never in a log");
        for bad in ["", "K7QX-M2RP", "K7QX-M2RP-90T11", "K7QX-M2RP-90T!", "K7QX-M2RP-90TU"] {
            assert_eq!(InviteCode::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn two_random_codes_differ() {
        let (a, b) = (InviteCode::random().unwrap(), InviteCode::random().unwrap());
        assert_ne!(a, b);
        assert_eq!(InviteCode::parse(&a.to_string()), Some(a));
    }
}
