//! The shape of an email address.

use std::net::Ipv4Addr;

/// The longest email address accepted, in bytes (RFC 5321 §4.5.3.1.3 less
/// the angle brackets).
pub const MAX_EMAIL_LEN: usize = 254;

/// The longest part before the `@`, in bytes (RFC 5321 §4.5.3.1.1).
const MAX_LOCAL_LEN: usize = 64;

/// The longest label of a domain, in bytes (RFC 1034 §3.5).
const MAX_LABEL_LEN: usize = 63;

/// The longest domain name, in bytes (RFC 1035 §2.3.4, less the length bytes at
/// both ends).
const MAX_DOMAIN_LEN: usize = 253;

/// Whether a mail can be sent there, as far as the text tells: a local part
/// without quotes (RFC 5322's dot-atom), one `@`, and a domain name with a
/// dot. The mail crate must take every address this does: a recipient who can't
/// be mailed is refused when the envelope is made, not when it is sent.
pub fn email_is_valid(email: &str) -> bool {
    if email.len() > MAX_EMAIL_LEN || email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let atom = |atom: &str| !atom.is_empty() && atom.chars().all(is_atom_char);
    local.len() <= MAX_LOCAL_LEN && local.split('.').all(atom) && domain_is_valid(domain)
}

/// RFC 5322's `atext`, with RFC 6531's characters outside ASCII.
fn is_atom_char(c: char) -> bool {
    !c.is_ascii() || c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(c)
}

/// A name of two labels or more. One outside ASCII is judged by its ASCII form,
/// which is the one that is looked up.
fn domain_is_valid(domain: &str) -> bool {
    let end = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let label = |label: &str| {
        label.len() <= MAX_LABEL_LEN
            && end(label.chars().next())
            && end(label.chars().last())
            && label.chars().all(is_atom_char)
    };
    let name = |name: &str| {
        name.len() <= MAX_DOMAIN_LEN && name.contains('.') && name.split('.').all(label)
    };
    if domain.is_ascii() {
        return name(domain);
    }
    // The form of a name may lose characters that have no place in one.
    if domain
        .chars()
        .any(|c| c.is_ascii() && c != '.' && !is_atom_char(c))
    {
        return false;
    }
    idna::domain_to_ascii(domain)
        .is_ok_and(|ascii| name(&ascii) && ascii.parse::<Ipv4Addr>().is_err())
}
