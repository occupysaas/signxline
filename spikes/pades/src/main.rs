//! `pades seal <in.pdf> <out.pdf> <ca.pem> [placeholder_bytes]`
//!
//! Generates a fresh test CA and seal key, seals `in.pdf` into `out.pdf` and
//! writes the CA certificate to `ca.pem` for the validator's trust root.
//!
//! `pades cases <dir>`
//!
//! Writes the test files of `tests/validators/run-table.sh` (Plan 1.6), each
//! with the authorities and revocation lists to judge it by.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "cases" {
        pades::cases::write_all(args[2].as_ref()).expect("write the cases");
        return;
    }
    if args.len() < 5 || args[1] != "seal" {
        eprintln!("usage: pades seal <in.pdf> <out.pdf> <ca.pem> [placeholder_bytes]\n       pades cases <dir>");
        std::process::exit(2);
    }
    let placeholder = args.get(5).map(|s| s.parse().expect("placeholder_bytes")).unwrap_or(16384);
    let input = std::fs::read(&args[2]).expect("read input");
    let (ca_pem, key) = pades::test_ca_and_seal_key();
    match pades::seal(&input, &key, placeholder) {
        Ok(out) => {
            std::fs::write(&args[3], out).expect("write output");
            std::fs::write(&args[4], ca_pem).expect("write CA");
            eprintln!("sealed {} -> {} (CA: {})", args[2], args[3], args[4]);
        }
        Err(e) => {
            eprintln!("seal failed: {e}");
            std::process::exit(1);
        }
    }
}
