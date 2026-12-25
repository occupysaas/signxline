//! The shape of an email address, shared by recipients and `emailTabs`.

/// The longest email address accepted, in bytes (RFC 5321 §4.5.3.1.3 less
/// the angle brackets).
pub const MAX_EMAIL_LEN: usize = 254;

/// The shape rule of plan Task 9: at most [`MAX_EMAIL_LEN`] bytes, no
/// white space or control character, exactly one `@`, a local part that is
/// not empty, and a domain with a dot whose labels are not empty.
pub fn email_is_valid(email: &str) -> bool {
    if email.is_empty() || email.len() > MAX_EMAIL_LEN {
        return false;
    }
    if email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && domain.split('.').all(|label| !label.is_empty())
}
