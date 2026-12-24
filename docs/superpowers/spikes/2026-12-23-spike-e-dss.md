# Spike E: the seal in EU DSS and pyHanko, with a revocation list

- Date: 2026-12-23
- Plan: 1.6 (completion and evidence), Task 1
- Code: `spikes/pades` (`authority.rs`, `cases.rs`), `tests/validators/`
- Toolchain: rustc 1.98.0, podman 6.2.1 as `docker`. Not run with Docker itself.
- Validators: pyHanko 0.38.2, EU DSS 6.5.2, veraPDF 1.30.4
- Sources: ETSI EN 319 142-1 (PAdES), RFC 3161 and RFC 5816 (timestamps),
  RFC 5280 (certificates and lists), RFC 5652 (CMS), DSS's published libraries
  and its default policy.

## Verdict: PASS

A file sealed as in the Plan 1.6 design (sections 6.1 to 6.3) gets a full pass
in both validators, as B-B and as B-T. **A revocation list is enough for DSS.**
Its default policy is used unchanged. One rule must be added to section 6.2:
the list must not be older than the certificate (see "What the design needs").

A full pass means:

- **pyHanko:** the bottom line is valid and trusted, and the signature covers
  the whole file. Every certificate below a trusted one needs an answer about
  its revocation (mode `require`). pyHanko names no PAdES level, so `check.py`
  derives it from the parts of the signature.
- **DSS:** `TOTAL_PASSED`, and the level is the one DSS itself names.
- **Both:** exactly one signature, exactly the level asked for, and for B-T the
  timestamp passed by itself.

The seal isn't "qualified": its authority is on no EU trusted list. That was
expected and isn't needed.

## Results

`make test-validators`, all rows as expected:

| File | `--level` | Exit | pyHanko | DSS |
|---|---|---|---|---|
| sealed, no timestamp | `B-B` | 0 | VALID, TRUSTED | TOTAL_PASSED |
| sealed, timestamp | `B-T` | 0 | VALID, TRUSTED, timestamp passed | TOTAL_PASSED, timestamp PASSED |
| sealed, no timestamp | `B-T` | 1 | level is B-B | level is B-B |
| one byte changed | `B-B` | 1 | HASH_FAILURE | TOTAL_FAILED/HASH_FAILURE |
| foreign authority | `B-B` | 1 | NO_CERTIFICATE_CHAIN_FOUND | INDETERMINATE/NO_CERTIFICATE_CHAIN_FOUND |
| leaf on the list | `B-B` | 1 | REVOKED | INDETERMINATE/REVOKED_NO_POE, "The certificate is revoked!" |
| timestamp over another hash | `B-T` | 1 | timestamp: HASH_FAILURE | timestamp: FAILED/HASH_FAILURE |
| *extra:* the authority's list is missing | `B-B` | 1 | no revocation information could be found | INDETERMINATE, "No revocation data found" |
| *extra:* list from before the certificate | `B-B` | 1 | VALID, TRUSTED | INDETERMINATE, "issued before the certificate's issuance time" |
| *extra:* list past its `nextUpdate` | `B-B` | 1 | TRY_LATER | TOTAL_PASSED |
| *extra:* list from an hour ahead | `B-B` | 1 | "CRL is too recent" | TOTAL_PASSED |

The last four rows aren't in the plan. The first of them shows that both
validators really ask for the list. In the others, each validator's own answer is
checked. If a trusted certificate or a list can't be read, neither validator
judges the file, and `validate.sh` ends with 2. The runner checks the reason of
each failure, not only the exit code.

The two passes, word for word:

```
{"validator": "pyhanko", "verdict": "pass", "level": "B-B", "timestamp": "none", "detail": "VALID, TRUSTED"}
{"validator": "dss", "verdict": "pass", "level": "B-B", "timestamp": "none", "detail": "signature: TOTAL_PASSED"}
{"validator": "pyhanko", "verdict": "pass", "level": "B-T", "timestamp": "passed", "detail": "VALID, TRUSTED"}
{"validator": "dss", "verdict": "pass", "level": "B-T", "timestamp": "passed", "detail": "signature: TOTAL_PASSED"}
```

DSS has no warning either. In a first run it had one, "The authority info access
is not present!", which didn't affect the verdict. It went away when the
certificates also named the address of their authority's certificate.

**DSS judges the timestamp apart.** For the timestamp over another hash, DSS
still says `TOTAL_PASSED` for the signature. Whoever reads only that line misses
it, so `Validate.java` also asks for each timestamp's own result.

**PDF/A-2b** (`tests/validators/verapdf.sh`): the test file with its seal and
timestamp passes, so the seal doesn't break PDF/A. A file without the metadata
fails, by rule 6.6.2.1.

## The policy

DSS runs with its own default policy, **unchanged**: `policy/constraint.xml` from
the library `dss-policy-jaxb` 6.5.2. The file isn't copied into this repository.
`tests/validators/dss/policy.sha256` holds its SHA-256, and the image build fails
if the policy in the library has another one.

## What the design needs

**The spike sets its times back.** Its certificates start one hour before now and
its lists five minutes before now (one minute in the first runs). The passes
above depend on that: with a list from a clock that is ahead, pyHanko refuses a
good file.

Apart from the rows above, these were measured with a temporary version of the
spike that could shift dates and leave out extensions. That version is not in the
repository. Its certificates didn't name the address of the authority's
certificate yet.

| Change | pyHanko | DSS |
|---|---|---|
| List made before the certificate's `notBefore` | pass | **fail:** "The revocation data has been issued before the certificate's issuance time!" |
| List past its `nextUpdate` | **fail:** TRY_LATER | pass |
| List newer than the seal | pass | pass |
| List of the timestamp authority missing (B-T) | **fail** | **fail** |
| No list address in the certificates, lists given as files | pass | pass, one more warning |
| No authority key identifier in the certificate | pass | pass, one more warning |
| Timestamp certificate's extended usage not critical | pass | pass |
| Certificate revoked after the timestamp (B-T) | **fail:** REVOKED | pass |

For section 6.2 of the design:

1. **Sign a new list whenever a seal certificate is issued**, not only with the
   authority, at a revocation and weekly. Its `thisUpdate` must not be before
   the certificate's `notBefore`. Without this, DSS refuses the seals of a new
   account until the next weekly list, for up to a week. It must not be ahead of the
   validator's clock either, or pyHanko refuses it. So certificates and lists
   need to be set back, by different amounts.
2. Renewing in time matters: pyHanko refuses a list past its `nextUpdate`.
3. The authority's certificate, as tested: basic constraints (CA, path length
   0) and key usage `keyCertSign` and `cRLSign`, both critical, and a subject
   key identifier. By its policy file, DSS fails an intermediate authority
   without that identifier (read there, not tried).
4. The seal certificate, as tested: key usage `digitalSignature` and
   `nonRepudiation` (pyHanko's default asks for the second, and DSS's policy
   warns without it; read there, not tried), an authority key identifier, and the
   addresses of the list and of the authority's certificate.
5. The list, as tested: version 2, `thisUpdate`, `nextUpdate`, an authority key
   identifier and a list number.
6. A revocation doesn't end the same way for all files. DSS still passes a B-T
   file that was stamped before the revocation; pyHanko, as it is run here,
   doesn't. A B-B file can't show when it was sealed, so it loses its pass.
   `keys rotate seal --revoke` should say so.
7. An empty `seal.public_url` works, as the design says, when the lists are
   given as files.

For section 6.3:

1. A full pass at B-T also needs the current list (or another answer about
   revocation) of the timestamp authority.
2. Neither validator noticed an extended usage that isn't critical. The check
   in the design must be the server's own.

Section 6.1 needs no change.

## How it works

- `validate.sh` and `verapdf.sh` run each validator with `--network none`. DSS
  has no online source for certificates, lists or OCSP; pyHanko fetches nothing.
- Images are built when needed. The base images are pinned by digest, the
  Python packages by hash (`requirements.txt`), the Java libraries by SHA-256
  (`jars.lock`). The tag of an image is a hash of its folder.
- `pades cases <dir>` writes the test files. It makes all keys and
  certificates at run time, with dates relative to now. The timestamp authority
  is part of the spike.

## Versions and licences

| What | Version | Licence |
|---|---|---|
| EU DSS (28 libraries) | 6.5.2 | LGPL-2.1 or later |
| PDFBox, Commons (codec, collections, io, lang, logging) | see `jars.lock` | Apache-2.0 |
| Bouncy Castle | 1.87 | MIT (the Bouncy Castle licence) |
| JAXB, istack, Jakarta activation | see `jars.lock` | BSD-3-Clause (EDL 1.0) |
| SLF4J | 2.0.20 | MIT |
| pyHanko, pyhanko-certvalidator | 0.38.2, 0.33.1 | MIT |
| asn1crypto, attrs, cffi, oscrypto, tzlocal, uritools | see `requirements.txt` | MIT |
| idna, lxml, pycparser | see `requirements.txt` | BSD-3-Clause |
| cryptography | 51.0.1 | Apache-2.0 or BSD-3-Clause |
| aiohttp | 3.14.5 | Apache-2.0 and MIT |
| aiosignal, frozenlist, multidict, propcache, yarl | see `requirements.txt` | Apache-2.0 |
| certifi | 2026.11.20 | MPL-2.0 |
| **aiohappyeyeballs** (needed by aiohttp) | 2.7.1 | **PSF-2.0, not on the approved list** |
| veraPDF | 1.30.4 | GPL-3.0 or later, or MPL-2.0 or later |
| `time` (Rust, was already in the lock file) | 0.3.55 | MIT or Apache-2.0 |

The base images bring Python (PSF-2.0), OpenJDK (GPL-2.0 with the Classpath
exception) and a Linux system. `CLEAN_ROOM.md` doesn't list those licences
either. The images are test tools and are never published. Whether
they may be used is a question for the maintainer.

| Base image | Digest |
|---|---|
| `python:3.14.9-slim-trixie` | `sha256:35caba83af2fe6da9a5d922f9b0156f21d1246a48278c58a08bd253303ba42e8` |
| `eclipse-temurin:25.0.5.1_2-jdk-noble` | `sha256:4b8048a40721206a8880e8cd3a6a699fb3d94be4afb5c8ff587bbd8b303149a1` |
| `eclipse-temurin:25.0.5.1_2-jre-noble` | `sha256:e1f573688f5faf6da5726c0edc3a52bfd8b160f512532ba3aa5a37a79d5c9ffb` |
| `verapdf/cli:v1.30.4` | `sha256:63368707c56282f201d51c04b6697e0f25ba80fae48a855955cecb31512f2d88` |

## Limits

- One small test page. Real documents follow in later tasks of the plan.
- The seal key and authority are ECDSA P-256. P-384 wasn't tried.
- The timestamp comes from the spike's own authority, not from a real service.

## Reproduce

```bash
make test-validators
# one file
tests/validators/validate.sh file.pdf --trust <dir> --crl <dir> --level B-T
tests/validators/verapdf.sh file.pdf
```
