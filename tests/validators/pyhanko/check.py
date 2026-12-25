"""Judge the one signature of a PDF with pyHanko. Prints one JSON line; exit 0
only for a full pass at exactly the level asked for, 1 for a file that fails, 2
without a line if a certificate or list can't be read.

usage: python check.py <B-B|B-T>
Reads /in/file.pdf, the trusted certificates (PEM or DER) in /in/trust and the
revocation lists (DER) in /in/crl. Nothing is fetched.

pyHanko doesn't name a PAdES level, so this script derives it from the parts of
the signature (ETSI EN 319 142-1, section 6).
"""

import asyncio
import json
import logging
import sys
from pathlib import Path

from asn1crypto import crl
from pyhanko.keys import load_certs_from_pemder
from pyhanko.pdf_utils.reader import PdfFileReader
from pyhanko.sign.validation import async_validate_pdf_signature
from pyhanko.sign.validation.status import SignatureCoverageLevel
from pyhanko_certvalidator import ValidationContext

IN = Path('/in')


def files(folder):
    return sorted(str(p) for p in (IN / folder).iterdir())


def read_inputs():
    """The trusted certificates and the lists. Raises if one can't be read."""
    certificates = []
    for path in files('trust'):
        found = list(load_certs_from_pemder([path]))
        if not found:
            raise ValueError(f'no certificate in {path}')
        certificates += found
    lists = [crl.CertificateList.load(Path(p).read_bytes(), strict=True) for p in files('crl')]
    for item in [*certificates, *lists]:
        item.native  # the parser is lazy: this reads all of it
    return certificates, lists


def context(certificates, lists):
    # 'require': a certificate without an answer about its revocation fails,
    # also if it names no list. The trusted certificates themselves are exempt.
    return ValidationContext(
        trust_roots=certificates,
        crls=lists,
        revocation_mode='require',
        allow_fetching=False,
    )


def level_of(reader, sig):
    """The PAdES level, or what is missing for one."""
    signed = {a['type'].native for a in sig.signer_info['signed_attrs']}
    unsigned = [a for a in sig.signer_info['unsigned_attrs'] or []]
    stamps = [a for a in unsigned if a['type'].native == 'signature_time_stamp_token']
    wrong = [f'no {a}' for a in ('content_type', 'message_digest', 'signing_certificate_v2') if a not in signed]
    if 'signing_time' in signed:
        wrong.append('has signing_time')
    if sig.sig_object.get('/SubFilter') != '/ETSI.CAdES.detached':
        wrong.append('wrong /SubFilter')
    if '/M' not in sig.sig_object:
        wrong.append('no /M')
    if wrong:
        return 'none (' + ', '.join(wrong) + ')'
    if '/DSS' in reader.root:
        return 'B-LT or higher'
    return 'B-T' if stamps else 'B-B'


def problem_of(status):
    """Why a signature or timestamp isn't valid and trusted, or None."""
    if not status.intact:
        return 'HASH_FAILURE'
    if not status.valid:
        return 'SIG_CRYPTO_FAILURE'
    if status.revocation_details is not None:
        return 'REVOKED'
    if not status.trusted:
        indication = status.trust_problem_indic
        return indication.name if indication else 'not trusted'
    return None


async def judge(want, certificates, lists):
    result = {'validator': 'pyhanko', 'verdict': 'fail', 'level': 'none', 'timestamp': 'none', 'detail': ''}
    with open(IN / 'file.pdf', 'rb') as f:
        reader = PdfFileReader(f)
        signatures = reader.embedded_signatures
        if len(signatures) != 1:
            result['detail'] = f'{len(signatures)} signatures, wanted 1'
            return result
        sig = signatures[0]
        result['level'] = level_of(reader, sig)
        status = await async_validate_pdf_signature(sig, context(certificates, lists), context(certificates, lists))

        problems = []
        if problem := problem_of(status):
            problems.append(f'signature: {problem}')
        if status.timestamp_validity is not None:
            problem = problem_of(status.timestamp_validity)
            result['timestamp'] = 'failed' if problem else 'passed'
            if problem:
                problems.append(f'timestamp: {problem}')
        if status.coverage != SignatureCoverageLevel.ENTIRE_FILE:
            problems.append(f'covers only {status.coverage.name}')
        if not status.bottom_line and not problems:
            problems.append('the bottom line is INVALID')
        if result['level'] != want:
            problems.append(f'level is {result["level"]}, wanted {want}')
        if want == 'B-T' and status.timestamp_validity is None:
            problems.append('no timestamp was checked')
        result['detail'] = '; '.join(problems) or 'VALID, TRUSTED'
        if not problems:
            result['verdict'] = 'pass'
    return result


class Notes(logging.Handler):
    """Keeps what pyHanko logs, which says more than its result, without the stack traces."""

    def __init__(self):
        super().__init__(logging.WARNING)
        self.lines = []

    def emit(self, record):
        self.lines.append(record.getMessage())


def main():
    notes = Notes()
    logging.basicConfig(handlers=[notes])
    try:
        inputs = read_inputs()
    except Exception as e:
        print(f"can't read the certificates and lists: {type(e).__name__}: {e}", file=sys.stderr)
        sys.exit(2)
    try:
        result = asyncio.run(judge(sys.argv[1], *inputs))
    except Exception as e:
        # A file that can't be read is a failed file, with the reason.
        result = {'validator': 'pyhanko', 'verdict': 'fail', 'level': 'none', 'timestamp': 'none'}
        result['detail'] = f'{type(e).__name__}: {e}'
    result['detail'] = '; '.join([result['detail'], *notes.lines])
    print(json.dumps(result))
    sys.exit(0 if result['verdict'] == 'pass' else 1)


main()
