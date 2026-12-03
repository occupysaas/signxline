//! Every file of the corpus gives the outcomes that its manifest expects.
//!
//! The example `corpus_outcomes` makes the manifest.

mod common;
mod corpus_support;

use std::collections::{BTreeMap, BTreeSet};

use corpus_support::{BUILT, Line, MUTATED, PREAMBLE};

fn manifest() -> Vec<Line> {
    corpus_support::read_manifest().expect("the manifest")
}

#[track_caller]
fn assert_none(differences: &[String]) {
    let count = differences.len();
    assert!(count == 0, "{count} files:\n{}", differences.join("\n"));
}

#[test]
fn built_and_mutated_files() {
    let files: BTreeMap<(&str, String), Vec<u8>> = [
        (BUILT, corpus_support::built::built_files()),
        (MUTATED, corpus_support::built::mutated_files()),
    ]
    .into_iter()
    .flat_map(|(set, files)| {
        let files = files.into_iter();
        files.map(move |(name, bytes)| ((set, name), bytes))
    })
    .collect();

    let mut lines = manifest();
    lines.retain(|line| !line.is_fetched());
    assert!(!lines.is_empty(), "the manifest has no such files");
    assert_none(&corpus_support::differences(&lines, |line| {
        let file = files.get(&(line.set.as_str(), line.path.clone()));
        file.cloned().ok_or_else(|| "there is no such file".into())
    }));
}

#[test]
#[ignore = "needs the fetched files, run make test-corpus"]
fn fetched_files() {
    let mut lines = manifest();
    lines.retain(Line::is_fetched);
    assert!(!lines.is_empty(), "the manifest has no such files");
    assert_none(&corpus_support::differences(
        &lines,
        corpus_support::load_fetched,
    ));
}

#[test]
fn manifest_is_large_enough() {
    let lines = manifest();
    let count = |set: &str| lines.iter().filter(|line| line.set == set).count();
    let fetched = lines.iter().filter(|line| line.is_fetched()).count();
    assert!(fetched >= 200, "{fetched} fetched files");
    assert!(count(BUILT) >= 30, "{} built files", count(BUILT));
    assert!(count(MUTATED) >= 60, "{} mutated files", count(MUTATED));
}

#[test]
fn every_manifest_line_has_a_licence() {
    for line in manifest() {
        let known = ["Apache-2.0", "MIT", "MIT OR Apache-2.0"];
        let licence = line.licence.as_str();
        assert!(known.contains(&licence), "{}: {licence:?}", line.path);
    }
}

#[test]
fn manifest_matches_the_built_files() {
    let lines = manifest();
    let sets = [
        (BUILT, corpus_support::built::built_files()),
        (MUTATED, corpus_support::built::mutated_files()),
    ];
    for (set, files) in sets {
        let made: BTreeSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(made.len(), files.len(), "two {set} files have one name");
        let listed = lines.iter().filter(|line| line.set == set);
        let listed: BTreeSet<&str> = listed.map(|line| line.path.as_str()).collect();
        let missing: Vec<_> = made.difference(&listed).collect();
        let extra: Vec<_> = listed.difference(&made).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{set}: {missing:?} are missing in the manifest, {extra:?} aren't built"
        );
    }
}

#[test]
fn mutated_files_are_always_the_same() {
    let (first, second) = (
        corpus_support::built::mutated_files(),
        corpus_support::built::mutated_files(),
    );
    for ((name, first), (_, second)) in first.iter().zip(&second) {
        assert!(first == second, "{name}");
    }
}

#[test]
fn fetched_paths_stay_inside_the_cache() {
    for line in manifest().iter().filter(|line| line.is_fetched()) {
        assert!(corpus_support::stays_inside(&line.path), "{}", line.path);
    }
    assert!(corpus_support::stays_inside("hayro/a b.pdf"));
    for path in [
        "",
        "/a.pdf",
        "../a.pdf",
        "a/../../b.pdf",
        "a/..",
        "a\\..\\b",
    ] {
        assert!(!corpus_support::stays_inside(path), "{path:?}");
    }
}

#[test]
fn bad_manifests_are_refused() {
    // The source and licence of the file's own repository, as the manifest has them.
    let sha256 = "0123456789abcdef".repeat(4);
    let source = "https://github.com/LaurenzV/hayro 99b8172b901b6138314d9f53f9d2d09cc246b74e";
    let line = |outcomes: &str| {
        format!("hayro\thayro/a.pdf\t{sha256}\t{source}\tMIT OR Apache-2.0\t{outcomes}\tnote\n")
    };
    let read = |lines: &str| corpus_support::parse_manifest(&format!("{PREAMBLE}{lines}"));

    let good = line("ok\tCannotRewrite");
    let lines = read(&good).expect("a good line");
    assert_eq!(format!("{}\n", lines[0]), good);
    assert!(read(&line("Malformed\t-")).is_ok());
    assert!(read("built\ta\t-\tbuilt\tApache-2.0\tok\tok\t\n").is_ok());
    assert_eq!(read(""), Ok(Vec::new()));

    let bad = [
        ("no header", corpus_support::parse_manifest(&good)),
        ("empty", corpus_support::parse_manifest("")),
        ("blank line", read("\n")),
        ("listed twice", read(&good.repeat(2))),
        ("a column is missing", read(&good.replace("\tnote", ""))),
        ("a column too many", read(&good.replace("note", "a\tb"))),
        ("unknown set", read(&good.replace("hayro", "other"))),
        ("path", read(&good.replace("a.pdf", "../a.pdf"))),
        ("short hash", read(&good.replace("0123", ""))),
        ("no hash", read(&good.replace(&sha256, "-"))),
        ("no source", read(&good.replace(source, ""))),
        (
            "another repository",
            read(&good.replace(source, "https://github.com/docusign/code-examples-node 079c5eb22f931932bc4480d14843071d3a3f2d01")),
        ),
        ("another commit", read(&good.replace("99b8172b901b6138314d9f53f9d2d09cc246b74e", &"0".repeat(40)))),
        ("another licence", read(&good.replace("MIT OR Apache-2.0", "MIT"))),
        ("another folder", read(&good.replace("hayro/a.pdf", "code-examples-node/a.pdf"))),
        ("unknown outcome", read(&line("fine\tok"))),
        ("panic when reading", read(&line("Internal\tok"))),
        ("panic when rewriting", read(&line("ok\tInternal"))),
        ("read, but not opened", read(&line("ok\t-"))),
        ("no outcome of reading", read(&line("-\t-"))),
    ];
    for (case, result) in bad {
        assert!(result.is_err(), "{case}");
    }
}
