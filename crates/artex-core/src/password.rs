use crate::error::{AppError, AppResult};
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// Hashes a password with bcrypt (cost 10, compatible with Go `x/crypto/bcrypt` DefaultCost).
/// Enforces bcrypt's 72-byte input limit explicitly.
pub fn hash_password(password: &str) -> AppResult<String> {
    if password.len() > 72 {
        return Err(AppError::BadRequest(
            "password must not exceed 72 bytes".to_string(),
        ));
    }
    bcrypt::hash(password, 10)
        .map_err(|e| AppError::Internal(format!("bcrypt hash error: {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    if password.len() > 72 || hash.is_empty() {
        return false;
    }
    bcrypt::verify(password, hash).unwrap_or(false)
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.ct_eq(b).into()
}

pub fn random_token_hex(bytes_len: usize) -> String {
    let mut buf = vec![0u8; bytes_len];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcrypt_roundtrip() {
        let h = hash_password("Sup3rS3cret!").expect("hash");
        assert!(verify_password("Sup3rS3cret!", &h));
        assert!(!verify_password("wrong", &h));
    }

    #[test]
    fn password_limit_enforced() {
        let long = "a".repeat(73);
        assert!(hash_password(&long).is_err());
    }

    #[test]
    fn sha256_and_ct_eq() {
        assert_eq!(
            sha256_hex(b"hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"ab", b"abc"));
    }
}
