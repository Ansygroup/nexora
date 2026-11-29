//! Password hashing: argon2id (m=19456 KiB, t=2, p=1) + legacy PBKDF2-SHA256 verification (NX-007).
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// Live NEXORA: PBKDF2-SHA256, 100,000 iterations, 32-byte key, hex salt & hash.
pub const LEGACY_PBKDF2_ITERATIONS: u32 = 100_000;

fn argon() -> Argon2<'static> {
    let params = Params::new(19_456, 2, 1, None).expect("valid argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    argon()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("argon2: {e}"))
}

pub fn verify_password(password: &str, phc: &str) -> bool {
    match PasswordHash::new(phc) {
        Ok(h) => argon().verify_password(password.as_bytes(), &h).is_ok(),
        Err(_) => false,
    }
}

/// Constant-time check of a live-NEXORA PBKDF2 hash. `salt_hex` is used as the hex-decoded bytes
/// when it decodes, otherwise as its UTF-8 bytes (the live Worker stores hex strings).
pub fn verify_legacy_pbkdf2(password: &str, hash_hex: &str, salt_hex: &str) -> bool {
    let Ok(expected) = hex::decode(hash_hex.trim()) else {
        return false;
    };
    if expected.len() != 32 {
        return false;
    }
    let salt = hex::decode(salt_hex.trim()).unwrap_or_else(|_| salt_hex.as_bytes().to_vec());
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, LEGACY_PBKDF2_ITERATIONS, &mut out);
    out.ct_eq(&expected[..]).into()
}

/// Test/migration helper: produce a legacy hash the same way the live Worker does.
pub fn legacy_pbkdf2_hex(password: &str, salt_hex: &str) -> String {
    let salt = hex::decode(salt_hex).unwrap_or_else(|_| salt_hex.as_bytes().to_vec());
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, LEGACY_PBKDF2_ITERATIONS, &mut out);
    hex::encode(out)
}

/// Small built-in list of the most common passwords. The blueprint asks for the top-10k list;
/// load it with `COMMON_PASSWORDS_FILE` (one per line) — see STATUS.md.
const COMMON: &[&str] = &[
    "1234567890",
    "12345678910",
    "123456789a",
    "qwertyuiop",
    "1q2w3e4r5t",
    "password123",
    "password1234",
    "passw0rd123",
    "iloveyou12",
    "qwerty1234",
    "abcdefghij",
    "1111111111",
    "0000000000",
    "aaaaaaaaaa",
    "abc1234567",
    "welcome123",
    "admin12345",
    "letmein123",
    "football12",
    "princess12",
    "1qaz2wsx3edc",
    "qwerty123456",
    "123123123123",
    "9876543210",
    "zxcvbnm123",
    "computer12",
    "superman12",
    "sunshine12",
];

pub fn password_policy(password: &str) -> Result<(), &'static str> {
    let n = password.chars().count();
    if n < 10 {
        return Err("password must be at least 10 characters");
    }
    if n > 200 {
        return Err("password must be at most 200 characters");
    }
    let lower = password.to_lowercase();
    if COMMON.contains(&lower.as_str()) || common_file_contains(&lower) {
        return Err("password is too common");
    }
    Ok(())
}

fn common_file_contains(p: &str) -> bool {
    use std::sync::OnceLock;
    static LIST: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    LIST.get_or_init(|| {
        std::env::var("COMMON_PASSWORDS_FILE")
            .ok()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|s| {
                s.lines()
                    .map(|l| l.trim().to_lowercase())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    })
    .contains(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argon2id_roundtrip_and_params() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(h.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert!(verify_password("correct horse battery", &h));
        assert!(!verify_password("wrong horse battery", &h));
    }

    #[test]
    fn legacy_pbkdf2_matches_live_algorithm() {
        // Known-answer: PBKDF2-HMAC-SHA256("password", "salt", 100000, 32)
        let salt_hex = hex::encode("salt");
        assert_eq!(
            legacy_pbkdf2_hex("password", &salt_hex),
            "0394a2ede332c9a13eb82e9b24631604c31df978b4e2f0fbd2c549944f9d79a5"
        );
        let h = legacy_pbkdf2_hex("old-password-1", "a1b2c3d4e5f60718");
        assert!(verify_legacy_pbkdf2("old-password-1", &h, "a1b2c3d4e5f60718"));
        assert!(!verify_legacy_pbkdf2("old-password-2", &h, "a1b2c3d4e5f60718"));
    }

    #[test]
    fn policy() {
        assert!(password_policy("short").is_err());
        assert!(password_policy("1234567890").is_err());
        assert!(password_policy("a-long-unique-phrase").is_ok());
    }
}
