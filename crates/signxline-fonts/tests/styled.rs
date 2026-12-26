mod common;
use sha2::{Digest, Sha256};
use signxline_core::layout::Metrics;
#[test]
fn styles_only_change_the_first_face() {
    let fonts = common::fonts();
    for (family, alias) in [("Serif", "TimesNewRoman"), ("Sans", "Arial")] {
        let mut seen = std::collections::HashSet::new();
        for (bold, italic, suffix) in [
            (false, false, "Regular"),
            (true, false, "Bold"),
            (false, true, "Italic"),
            (true, true, "BoldItalic"),
        ] {
            let styled = fonts.styled(&family.to_lowercase(), bold, italic);
            let chain = fonts.chain(alias, bold);
            assert_eq!(styled[1..], chain[1..]);
            if !italic {
                assert_eq!(styled, chain)
            }
            let data = fonts.bytes(&styled[0]);
            let digest: String = Sha256::digest(data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert!(
                include_str!("../fonts/README.md")
                    .contains(&format!("Liberation{family}-{suffix}.ttf` | `{digest}`"))
            );
            assert!(seen.insert(digest));
            let han = styled
                .iter()
                .find(|id| fonts.missing(id, "李", common::direction("李")).is_empty())
                .unwrap();
            assert_eq!(fonts.bytes(han), include_bytes!("fixtures/han.otf"));
        }
    }
}
