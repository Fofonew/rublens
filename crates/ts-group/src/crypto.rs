//! Topic and key derived from the invite code, and authenticated encryption,
//! with the Windows cryptography (CNG).

use crate::{GroupError, InviteCode};
use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::Security::Cryptography::{
    BCRYPT_AES_GCM_ALG_HANDLE, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_FLAGS,
    BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptDecrypt, BCryptDeriveKeyPBKDF2,
    BCryptDestroyKey, BCryptEncrypt, BCryptGenRandom, BCryptGenerateSymmetricKey,
};

/// Makes guessing codes from a topic slow. Changing it, or the salt, separates
/// the squads of the two versions.
const ITERATIONS: u64 = 200_000;
const SALT: &[u8] = b"rublens squad v1";
const NONCE: usize = 12;
const TAG: usize = 16;

fn check(status: NTSTATUS) -> Result<(), GroupError> {
    status.ok().map_err(|e| GroupError::Crypto(e.to_string()))
}

pub(crate) fn random(out: &mut [u8]) -> Result<(), GroupError> {
    check(unsafe { BCryptGenRandom(None, out, BCRYPT_USE_SYSTEM_PREFERRED_RNG) })
}

/// Random identifier of a squad member.
pub fn random_id() -> Result<String, GroupError> {
    let mut b = [0u8; 8];
    random(&mut b)?;
    Ok(hex(&b))
}

/// What a squad shares.
pub struct Keys {
    topic: String,
    key: Key,
}

/// Owned CNG key.
struct Key(BCRYPT_KEY_HANDLE);

// SAFETY: CNG keys can be used from several threads at once; the handle is
// only destroyed with its owner.
unsafe impl Send for Key {}
unsafe impl Sync for Key {}

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

impl Keys {
    /// Slow on purpose (tens of milliseconds): not for the interface thread.
    pub fn derive(code: &InviteCode) -> Result<Keys, GroupError> {
        let mut out = [0u8; 48];
        check(unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(code.bytes()), Some(SALT), ITERATIONS, &mut out, 0) })?;
        let mut key = BCRYPT_KEY_HANDLE::default();
        check(unsafe { BCryptGenerateSymmetricKey(BCRYPT_AES_GCM_ALG_HANDLE, &mut key, None, &out[16..], 0) })?;
        Ok(Keys { topic: format!("rublens-{}", hex(&out[..16])), key: Key(key) })
    }

    /// Address of the squad on the relay. It does not give the code.
    pub fn topic(&self) -> &str {
        &self.topic
    }

    /// Encrypts, as text.
    pub fn seal(&self, plain: &[u8]) -> Result<String, GroupError> {
        let mut nonce = [0u8; NONCE];
        random(&mut nonce)?;
        let mut tag = [0u8; TAG];
        let mut out = vec![0u8; plain.len()];
        let mut written = 0;
        let info = self.info(&mut nonce, &mut tag);
        check(unsafe {
            BCryptEncrypt(self.key.0, Some(plain), Some((&raw const info).cast()), None, Some(&mut out), &mut written, BCRYPT_FLAGS(0))
        })?;
        Ok([hex(&nonce), hex(&out), hex(&tag)].concat())
    }

    /// Decrypts what [`seal`](Self::seal) wrote with the same code. Anything
    /// else, altered or foreign, is refused.
    pub fn open(&self, text: &str) -> Result<Vec<u8>, GroupError> {
        let mut bytes = unhex(text.trim()).filter(|b| b.len() > NONCE + TAG).ok_or(GroupError::Refused)?;
        let mut tag: [u8; TAG] = bytes.split_off(bytes.len() - TAG).try_into().map_err(|_| GroupError::Refused)?;
        let sealed = bytes.split_off(NONCE);
        let mut nonce: [u8; NONCE] = bytes.try_into().map_err(|_| GroupError::Refused)?;
        let mut out = vec![0u8; sealed.len()];
        let mut written = 0;
        let info = self.info(&mut nonce, &mut tag);
        let status = unsafe {
            BCryptDecrypt(self.key.0, Some(&sealed), Some((&raw const info).cast()), None, Some(&mut out), &mut written, BCRYPT_FLAGS(0))
        };
        check(status).map_err(|_| GroupError::Refused)?;
        Ok(out)
    }

    /// The caller keeps `nonce` and `tag` alive as long as the result.
    fn info(&self, nonce: &mut [u8; NONCE], tag: &mut [u8; TAG]) -> BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce.as_mut_ptr(),
            cbNonce: NONCE as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: TAG as u32,
            ..Default::default()
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| char::from(b).to_digit(16).map(|d| d as u8);
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    rest.is_empty().then(|| pairs.iter().map(|[a, b]| Some(digit(*a)? << 4 | digit(*b)?)).collect())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(code: &str) -> Keys {
        Keys::derive(&InviteCode::parse(code).unwrap()).unwrap()
    }

    #[test]
    fn the_same_code_opens_and_another_does_not() {
        let (a, b, other) = (keys("K7QX-M2RP-90T1"), keys("k7qxm2rp90t1"), keys("K7QX-M2RP-90T2"));
        assert_eq!(a.topic(), b.topic());
        assert_ne!(a.topic(), other.topic());
        assert!(!a.topic().to_uppercase().contains("K7QX"), "the topic does not give the code");
        assert_eq!(a.topic().len(), "rublens-".len() + 32);

        let sealed = a.seal(b"hello").unwrap();
        assert_ne!(sealed, a.seal(b"hello").unwrap(), "never twice the same bytes");
        assert_eq!(b.open(&sealed).unwrap(), b"hello");
        assert!(other.open(&sealed).is_err());
    }

    #[test]
    fn altered_messages_are_refused() {
        let k = keys("K7QX-M2RP-90T1");
        let sealed = k.seal(b"hello").unwrap();
        for i in [0, 26, sealed.len() - 1] {
            let mut bytes = sealed.clone().into_bytes();
            bytes[i] = if bytes[i] == b'0' { b'1' } else { b'0' };
            assert!(k.open(std::str::from_utf8(&bytes).unwrap()).is_err(), "character {i}");
        }
        for bad in ["", "zz", "abc", "héé", &sealed[..40]] {
            assert!(k.open(bad).is_err());
        }
    }

    /// Published vector (RFC 7914, section 11), to be sure the derivation is
    /// PBKDF2-HMAC-SHA256 and stays so.
    #[test]
    fn the_derivation_is_the_standard_one() {
        let mut out = [0u8; 8];
        check(unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(b"passwd"), Some(b"salt"), 1, &mut out, 0) }).unwrap();
        assert_eq!(hex(&out), "55ac046e56e3089f");
    }
}
