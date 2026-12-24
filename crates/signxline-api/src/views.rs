//! Recipient views (Plan 1.5 spec §5.2): where the browser goes at the end.
//! The operation that makes a view comes with Task 8.

use signxline_store::RecipientViewRow;
use url::form_urlencoded;

/// The view's `returnUrl` with `event` set. The rest of the query and the
/// fragment stay as they were given; an `event` that was there is replaced.
pub fn return_to(row: &RecipientViewRow, event: &str) -> String {
    let (url, fragment) = match row.return_url.split_once('#') {
        Some((url, fragment)) => (url, Some(fragment)),
        None => (row.return_url.as_str(), None),
    };
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut to = format!("{base}?");
    for pair in query.split('&') {
        if !pair.is_empty() && !names_event(pair) {
            to.push_str(pair);
            to.push('&');
        }
    }
    to.push_str("event=");
    to.push_str(event);
    if let Some(fragment) = fragment {
        to.push('#');
        to.push_str(fragment);
    }
    to
}

/// Whether a pair of a query is one that the receiver reads as `event`, also
/// with a letter that is percent-encoded.
fn names_event(pair: &str) -> bool {
    let mut pairs = form_urlencoded::parse(pair.as_bytes());
    pairs.next().is_some_and(|(name, _)| name == "event")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use signxline_core::RecipientIdGuid;
    use time::OffsetDateTime;

    use super::*;

    #[test]
    fn event_keeps_the_query() {
        for (url, wanted) in [
            (
                "https://a.test/x?s=1#f",
                "https://a.test/x?s=1&event=signing_complete#f",
            ),
            ("https://a.test", "https://a.test?event=signing_complete"),
            ("https://a.test/?", "https://a.test/?event=signing_complete"),
            (
                "https://a.test/#/route?s=1",
                "https://a.test/?event=signing_complete#/route?s=1",
            ),
            (
                "https://a.test/x?event=x&s=1&event=y",
                "https://a.test/x?s=1&event=signing_complete",
            ),
            (
                "https://a.test/x?%65vent=x&events=1&a=event",
                "https://a.test/x?events=1&a=event&event=signing_complete",
            ),
            // As it was given: the sender's app may compare it.
            (
                "https://a.test/x?q=a+b%20c%2f&k",
                "https://a.test/x?q=a+b%20c%2f&k&event=signing_complete",
            ),
        ] {
            let now = OffsetDateTime::UNIX_EPOCH;
            let row = RecipientViewRow {
                token_hash: [0; 32],
                guid: RecipientIdGuid::new(),
                auth_version: 1,
                return_url: url.to_owned(),
                frame_ancestors: Vec::new(),
                authentication: json!({}),
                created_at: now,
                expires_at: now,
                used_at: None,
            };
            assert_eq!(return_to(&row, "signing_complete"), wanted);
        }
    }
}
