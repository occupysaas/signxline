# Files made by OpenSSL

Answers of `openssl ts -reply` (OpenSSL 4.1.1, 2026-12-25 16:00:07 UTC) to one request for
the SHA-256 of `signxline`, from a throwaway authority whose keys weren't kept. They show
that `src/tsa.rs` reads what another program writes: RSA keys, an intermediate authority,
a time with a fraction, and all optional fields.

- `openssl-sha1-id.tsr`: names its certificate and the authority above it by SHA-1
  (`signing-certificate`), with accuracy, ordering and the authority's name
- `openssl-sha512.tsr`: signed over a SHA-512, names its certificate by SHA-256
  (`signing-certificate-v2`)
- `openssl-root.pem`: the authority to trust

`operator.p12` is a P-384 key with a certificate for itself, valid for 100 years, made only
for `tests/operator.rs` with `openssl pkcs12 -export` and the password `signxline`.

`openssl-pss.tsr` and `openssl-pss-root.pem` use a separate throwaway RSA
chain. OpenSSL 4.1.1 signed the intermediate with `x509 -req` and the
TSTInfo (same imprint and nonce as above) with `cms -sign -binary -nodetach
-cades -md sha256 -econtent_type 1.2.840.113549.1.9.16.1.4`. Both signatures
use `rsa_padding_mode:pss` and `rsa_pss_saltlen:digest`. The granted response
wraps that CMS token. The private keys were discarded.
