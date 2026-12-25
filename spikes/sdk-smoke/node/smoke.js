// signxline SDK smoke kit, Node client: the JWT grant, userinfo, the
// envelope calls of Plan 1.3 and the tab and page calls of Plan 1.4b through
// the docusign-esign SDK (MIT), run as a test client against signxline.
// Prints one final line, `SMOKE node PASS` or `SMOKE node FAIL <reason>`.
// It never prints a token or a key.
'use strict';

const fs = require('fs');
const docusign = require('docusign-esign');

const LANG = 'node';
const OAUTH_HOST = 'account-d.docusign.com';
const REST_BASE = 'https://demo.docusign.net/restapi';
const KEY_FILE = '/state/jwt/jwt.key';

function finish(result, code) {
  console.log(`SMOKE ${LANG} ${result}`);
  process.exit(code);
}

// The HTTP status and the error code of a failed call (OAuth `error` or REST
// `errorCode`), or the error's code or name; never the response body as a
// whole.
function describe(e) {
  const status = (e && (e.status || (e.response && e.response.status))) || '-';
  const body = e && e.response && (e.response.body || e.response.data);
  const code = body && typeof body === 'object' ? body.error || body.errorCode : null;
  let what = typeof code === 'string' && /^[A-Za-z_]+$/.test(code) ? code : null;
  if (!what) what = (e && e.code) || (e && e.name) || 'error';
  return `HTTP ${status} ${what}`;
}

function env(name) {
  const value = process.env[name];
  if (!value) finish(`FAIL ${name} is not set`, 1);
  return value;
}

// A one-page PDF with an empty page, with a correct cross-reference table.
function smokePdf() {
  return pdfOf([
    '<< /Type /Catalog /Pages 2 0 R >>',
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>',
  ]);
}

// A one-page PDF whose page shows the text `Sign /sn1/ here` in Helvetica
// (a standard Type1 font), so that the server's text search finds the
// anchor `/sn1/` (Plan 1.4b).
function anchorPdf() {
  const content = 'BT /F1 12 Tf 72 720 Td (Sign /sn1/ here) Tj ET';
  return pdfOf([
    '<< /Type /Catalog /Pages 2 0 R >>',
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] '
      + '/Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
    `<< /Length ${content.length} >>\nstream\n${content}\nendstream`,
  ]);
}

// A PDF of these objects, numbered from 1 (the first is the catalog), with a
// correct cross-reference table. The objects are ASCII.
function pdfOf(objects) {
  let pdf = '%PDF-1.4\n';
  let xref = `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
  objects.forEach((object, i) => {
    xref += `${String(pdf.length).padStart(10, '0')} 00000 n \n`;
    pdf += `${i + 1} 0 obj\n${object}\nendobj\n`;
  });
  const start = pdf.length;
  pdf += `${xref}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${start}\n%%EOF\n`;
  return Buffer.from(pdf, 'latin1');
}

// A failed check of an envelope call; its text is fixed.
class CheckFailed extends Error {}

function check(ok, reason) {
  if (!ok) throw new CheckFailed(reason);
}

// The calls of the Plan 1.3 spec, section 10: a draft with a PDF, sent, read,
// listed, its recipients, documents and custom fields, then to the recycle
// bin and back.
async function envelopeCalls(api, accountId) {
  const envelopes = new docusign.EnvelopesApi(api);
  const folders = new docusign.FoldersApi(api);
  const fromDate = new Date(Date.now() - 3600 * 1000).toISOString();
  const has = (list, id) => ((list && list.envelopes) || []).some((e) => e.envelopeId === id);
  let step = 'create draft';
  try {
    const draft = await envelopes.createEnvelope(accountId, {
      envelopeDefinition: {
        emailSubject: 'SDK smoke',
        status: 'created',
        documents: [{
          documentId: '1',
          name: 'smoke.pdf',
          fileExtension: 'pdf',
          documentBase64: smokePdf().toString('base64'),
        }],
        recipients: {
          signers: [{
            recipientId: '1', routingOrder: '1', name: 'Smoke Signer', email: 'signer@example.test',
          }],
        },
        customFields: { textCustomFields: [{ name: 'smokeRun', value: LANG, show: 'true' }] },
      },
    });
    const id = draft && draft.envelopeId;
    check(id, 'no envelopeId');
    check(draft.status === 'created', 'status is not created');
    console.log('create draft: ok');

    step = 'send';
    const sent = await envelopes.update(accountId, id, { envelope: { status: 'sent' } });
    check(sent.envelopeId === id, 'the answer names another envelope');
    console.log('send: ok');

    step = 'get';
    const read = await envelopes.getEnvelope(accountId, id);
    check(read.envelopeId === id, 'the answer names another envelope');
    check(read.status === 'sent', 'status is not sent');
    console.log('get: ok, status sent');

    step = 'list status changes';
    check(has(await envelopes.listStatusChanges(accountId, { fromDate }), id), 'the envelope is not listed');
    console.log('list status changes from a date: ok');

    step = 'list recipients';
    const signers = (await envelopes.listRecipients(accountId, id)).signers || [];
    check(signers.length === 1 && signers[0].recipientId === '1', 'not the one signer');
    check(signers[0].email === 'signer@example.test', 'not the email sent');
    check(signers[0].status === 'sent', 'the signer is not sent');
    console.log('list recipients: ok');

    step = 'list documents';
    const documents = (await envelopes.listDocuments(accountId, id)).envelopeDocuments || [];
    check(documents.length === 1 && documents[0].documentId === '1', 'not the one document');
    check(documents[0].name === 'smoke.pdf', 'not the name sent');
    console.log('list documents: ok');

    step = 'list custom fields';
    const fields = (await envelopes.listCustomFields(accountId, id)).textCustomFields || [];
    check(fields.length === 1 && fields[0].name === 'smokeRun' && fields[0].value === LANG,
      'not the one field');
    console.log('list custom fields: ok');

    step = 'move to the recycle bin';
    const binned = await folders.moveEnvelopes(accountId, 'recyclebin', { foldersRequest: { envelopeIds: [id] } });
    check(has(binned, id), 'the answer does not name the envelope');
    check(!has(await envelopes.listStatusChanges(accountId, { fromDate }), id), 'the envelope is still listed');
    check(has(await envelopes.listStatusChanges(accountId, { folderIds: 'recyclebin' }), id),
      'the recycle bin does not list the envelope');
    console.log('move to the recycle bin: ok');

    step = 'move back';
    const restored = await folders.moveEnvelopes(accountId, 'sentitems', { foldersRequest: { envelopeIds: [id] } });
    check(has(restored, id), 'the answer does not name the envelope');
    check(has(await envelopes.listStatusChanges(accountId, { fromDate }), id), 'the envelope is not listed again');
    // The bin voids an envelope in process, and a restore leaves it voided (D-0004).
    check((await envelopes.getEnvelope(accountId, id)).status === 'voided', 'status is not voided');
    console.log('move back: ok, voided by the recycle bin (D-0004)');
  } catch (e) {
    finish(`FAIL ${step}: ${e instanceof CheckFailed ? e.message : describe(e)}`, 1);
  }
}

// The value of the text tab, which the form data must answer.
const TEXT_VALUE = 'smoke text value';
// The signature every PNG file starts with.
const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
// The same signature as the SDK answers it when it decodes the PNG as UTF-8.
const PNG_TEXT_MAGIC = '\uFFFDPNG\r\n\x1a\n';

// The bytes of a binary answer: a Buffer, a typed array or an ArrayBuffer as
// they are, a string as the SDK's binary (latin1) text.
function bytesOf(answer) {
  if (Buffer.isBuffer(answer)) return answer;
  if (answer instanceof ArrayBuffer) return Buffer.from(answer);
  if (ArrayBuffer.isView(answer)) return Buffer.from(answer.buffer, answer.byteOffset, answer.byteLength);
  if (typeof answer === 'string') return Buffer.from(answer, 'binary');
  return Buffer.alloc(0);
}

// The calls of the Plan 1.4b spec, section 14: an envelope sent at create
// with a PDF that shows `/sn1/`, one signer with a fixed and an anchor
// signHere tab and a text tab; its recipients with their tabs, the signer's
// tabs, the form data and page 1's image.
async function tabCalls(api, accountId) {
  const envelopes = new docusign.EnvelopesApi(api);
  let step = 'create with tabs';
  try {
    const created = await envelopes.createEnvelope(accountId, {
      envelopeDefinition: {
        emailSubject: 'SDK smoke tabs',
        status: 'sent',
        documents: [{
          documentId: '1',
          name: 'anchor.pdf',
          fileExtension: 'pdf',
          documentBase64: anchorPdf().toString('base64'),
        }],
        recipients: {
          signers: [{
            recipientId: '1',
            routingOrder: '1',
            name: 'Smoke Signer',
            email: 'signer@example.test',
            tabs: {
              signHereTabs: [
                { documentId: '1', pageNumber: '1', xPosition: '100', yPosition: '600' },
                { anchorString: '/sn1/' },
              ],
              textTabs: [{
                documentId: '1',
                pageNumber: '1',
                xPosition: '100',
                yPosition: '500',
                tabLabel: 'smokeText',
                value: TEXT_VALUE,
              }],
            },
          }],
        },
      },
    });
    const id = created && created.envelopeId;
    check(id, 'no envelopeId');
    check(created.status === 'sent', 'status is not sent');
    console.log('create with tabs: ok, sent');

    step = 'list recipients with tabs';
    const recipients = await envelopes.listRecipients(accountId, id, { includeTabs: 'true' });
    const signers = (recipients && recipients.signers) || [];
    check(signers.length === 1 && signers[0].recipientId === '1', 'not the one signer');
    const tabs = signers[0].tabs || {};
    check((tabs.signHereTabs || []).length === 2, 'not two signHere tabs');
    check((tabs.textTabs || []).length === 1, 'not one text tab');
    console.log('list recipients with tabs: ok, 2 signHere and 1 text tab');

    step = 'list tabs';
    const listed = await envelopes.listTabs(accountId, id, '1');
    const anchored = ((listed && listed.signHereTabs) || []).filter((t) => t.anchorString === '/sn1/');
    check(anchored.length === 1, 'not one anchor tab');
    check(anchored[0].pageNumber && anchored[0].xPosition && anchored[0].yPosition,
      'the anchor tab has no page or position');
    console.log('list tabs: ok, the anchor tab is placed');

    step = 'get form data';
    const form = await envelopes.getFormData(accountId, id);
    check(((form && form.formData) || []).some((item) => item.value === TEXT_VALUE),
      'the text tab value is not in it');
    console.log('get form data: ok');

    step = 'get page image';
    const answer = await envelopes.getDocumentPageImage(accountId, id, '1', '1');
    if (typeof answer === 'string') {
      // docusign-esign 8.5.0 asks axios for a stream only for application/pdf,
      // so an image/png answer reaches us decoded as UTF-8 text: the first
      // byte of the signature, 0x89, is not valid UTF-8 and comes back as
      // U+FFFD. The rest of the signature is ASCII and checked as it is.
      check(answer.length > PNG_TEXT_MAGIC.length && answer.startsWith(PNG_TEXT_MAGIC),
        'not a PNG (as text)');
      console.log('get page image: ok, a PNG (the SDK answers it as UTF-8 text)');
    } else {
      const image = bytesOf(answer);
      check(image.length > PNG_MAGIC.length && image.subarray(0, PNG_MAGIC.length).equals(PNG_MAGIC),
        'not a PNG');
      console.log('get page image: ok, a PNG');
    }
  } catch (e) {
    finish(`FAIL ${step}: ${e instanceof CheckFailed ? e.message : describe(e)}`, 1);
  }
}

async function main() {
  const clientId = env('SMOKE_CLIENT_ID');
  const userId = env('SMOKE_USER_A_ID');
  const accountId = env('SMOKE_ACCOUNT_ID');
  const key = fs.readFileSync(KEY_FILE);

  const api = new docusign.ApiClient();
  api.setOAuthBasePath(OAUTH_HOST);

  let token;
  try {
    const res = await api.requestJWTUserToken(
      clientId, userId, ['signature', 'impersonation'], key, 3600);
    token = res && res.body && res.body.access_token;
  } catch (e) {
    finish(`FAIL jwt grant: ${describe(e)}`, 1);
  }
  if (!token) finish('FAIL jwt grant: no access_token in the answer', 1);
  console.log('jwt grant: ok (an access token came back; not printed)');

  let info;
  try {
    info = await api.getUserInfo(token);
  } catch (e) {
    finish(`FAIL userinfo: ${describe(e)}`, 1);
  }
  const sub = info && info.sub;
  const accounts = ((info && info.accounts) || []).map((a) => a && (a.accountId || a.account_id));
  if (sub !== userId) finish('FAIL userinfo: sub is not user A', 1);
  if (!accounts.includes(accountId)) finish('FAIL userinfo: the seeded account is not listed', 1);
  console.log(`userinfo: sub is user A; ${accounts.length} account(s), the seeded one among them`);

  api.setBasePath(REST_BASE);
  api.addDefaultHeader('Authorization', `Bearer ${token}`);
  await envelopeCalls(api, accountId);
  await tabCalls(api, accountId);
  finish('PASS', 0);
}

main().catch((e) => finish(`FAIL unexpected ${(e && e.name) || 'error'}`, 1));
