mod common;
#[allow(dead_code)]
#[path = "common/visible.rs"]
mod visible;
use common::rest::{on_both_databases, on_postgres};
on_both_databases! {mail_parts,}
async fn mail_parts() {
    let (s, _) = visible::prepared().await;
    let mails = s.mails().await;
    assert_eq!(mails.len(), 1);
    let m = &mails[0];
    let token = common::token_in(m);
    for part in [&m.text, &m.html] {
        assert!(part.contains(&token));
        assert!(!part.contains("doc1.pdf") && !part.contains("doc2.pdf"));
    }
    let wire = String::from_utf8(m.metadata_body().formatted()).unwrap();
    assert!(wire.contains("text/plain") && wire.contains("text/html"));
    assert!(!wire.contains("attachment"));
}
