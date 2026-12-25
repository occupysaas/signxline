//! Checking a signer's access code, and the proof that it was checked.

use argon2::{Argon2, PasswordVerifier};

use crate::Secret;

/// Whether `password` matches the PHC string `hash`. A malformed hash
/// matches nothing. Slow on purpose: async callers run it on the blocking
/// pool, never while a store transaction is open.
pub fn verify_password(hash: &Secret, password: &str) -> bool {
    Argon2::default()
        .verify_password(password.as_bytes(), hash.expose())
        .is_ok()
}

/// What became of comparing a code with a hash. Only [`check_code`] makes one,
/// so whoever takes it needn't believe its caller that a code was right.
#[derive(Debug)]
pub struct CodeCheck {
    right: bool,
    hash: Secret,
}

/// Compares `code`, as the signer typed it, with `hash`. As slow as
/// [`verify_password`].
///
/// Codes are not case-sensitive (D-0152). One from before that was so is
/// stored as it was typed.
pub fn check_code(hash: &Secret, code: &Secret) -> CodeCheck {
    let (typed, lower) = (code.expose(), code.expose().to_lowercase());
    let right = verify_password(hash, typed) || lower != typed && verify_password(hash, &lower);
    CodeCheck {
        right,
        hash: hash.clone(),
    }
}

impl CodeCheck {
    pub fn is_right(&self) -> bool {
        self.right
    }

    /// Whether the code was compared with this hash.
    pub fn is_against(&self, hash: &str) -> bool {
        self.hash.expose() == hash
    }
}
