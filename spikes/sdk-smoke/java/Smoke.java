// signxline SDK smoke kit, Java client: the JWT grant, userinfo, the
// envelope calls of Plan 1.3 and the tab and page calls of Plan 1.4b through
// DocuSign's Java SDK (docusign-esign-java, MIT), run as a test client
// against signxline. Prints
// one final line, `SMOKE java PASS` or `SMOKE java FAIL <reason>`. It never
// prints a token or a key.

import com.docusign.esign.api.EnvelopesApi;
import com.docusign.esign.api.FoldersApi;
import com.docusign.esign.client.ApiClient;
import com.docusign.esign.client.ApiException;
import com.docusign.esign.client.auth.OAuth;
import com.docusign.esign.model.CustomFields;
import com.docusign.esign.model.Document;
import com.docusign.esign.model.Envelope;
import com.docusign.esign.model.EnvelopeDefinition;
import com.docusign.esign.model.EnvelopeFormData;
import com.docusign.esign.model.EnvelopeSummary;
import com.docusign.esign.model.EnvelopesInformation;
import com.docusign.esign.model.FoldersRequest;
import com.docusign.esign.model.FoldersResponse;
import com.docusign.esign.model.FormDataItem;
import com.docusign.esign.model.Recipients;
import com.docusign.esign.model.SignHere;
import com.docusign.esign.model.Signer;
import com.docusign.esign.model.Tabs;
import com.docusign.esign.model.Text;
import com.docusign.esign.model.TextCustomField;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.time.Instant;
import java.time.temporal.ChronoUnit;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public final class Smoke {
    private static final String LANG = "java";
    private static final String OAUTH_HOST = "account-d.docusign.com";
    private static final String KEY_FILE = "/state/jwt/jwt.key";
    private static final Pattern ERROR = Pattern.compile("\"error(?:Code)?\"\\s*:\\s*\"([A-Za-z_]+)\"");

    private Smoke() {}

    private static void finish(String result, int code) {
        System.out.println("SMOKE " + LANG + " " + result);
        System.out.flush();
        System.exit(code);
    }

    /** The HTTP status and the OAuth or REST error code of a failed call, or the
     *  exception's type and its root cause's; never the body as a whole. */
    private static String describe(Exception e) {
        if (e instanceof ApiException) {
            ApiException a = (ApiException) e;
            String body = a.getResponseBody();
            Matcher m = ERROR.matcher(body == null ? "" : body);
            return "HTTP " + a.getCode() + " " + (m.find() ? m.group(1) : "no error code");
        }
        Throwable root = e;
        while (root.getCause() != null) {
            root = root.getCause();
        }
        String text = e.getClass().getSimpleName();
        if (root != e) {
            text += " caused by " + root.getClass().getSimpleName();
        }
        return text;
    }

    private static String env(String name) {
        String value = System.getenv(name);
        if (value == null || value.isEmpty()) {
            finish("FAIL " + name + " is not set", 1);
        }
        return value;
    }

    /** A failed check of an envelope call; its text is fixed. */
    private static final class CheckFailed extends Exception {
        CheckFailed(String reason) {
            super(reason);
        }
    }

    private static void check(boolean ok, String reason) throws CheckFailed {
        if (!ok) {
            throw new CheckFailed(reason);
        }
    }

    /** A one-page PDF with an empty page, with a correct cross-reference table. */
    private static byte[] smokePdf() {
        return pdfOf(new String[] {
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>",
        });
    }

    /** A one-page PDF whose page shows the text {@code Sign /sn1/ here} in
     *  Helvetica (a standard Type1 font), so that the server's text search
     *  finds the anchor {@code /sn1/} (Plan 1.4b). */
    private static byte[] anchorPdf() {
        String content = "BT /F1 12 Tf 72 720 Td (Sign /sn1/ here) Tj ET";
        return pdfOf(new String[] {
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792]"
                    + " /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Length " + content.length() + " >>\nstream\n" + content + "\nendstream",
        });
    }

    /** A PDF of these objects, numbered from 1 (the first is the catalog),
     *  with a correct cross-reference table. The objects are ASCII. */
    private static byte[] pdfOf(String[] objects) {
        int size = objects.length + 1;
        StringBuilder pdf = new StringBuilder("%PDF-1.4\n");
        StringBuilder xref = new StringBuilder("xref\n0 " + size + "\n0000000000 65535 f \n");
        for (int i = 0; i < objects.length; i++) {
            xref.append(String.format("%010d 00000 n \n", pdf.length()));
            pdf.append(i + 1).append(" 0 obj\n").append(objects[i]).append("\nendobj\n");
        }
        int start = pdf.length();
        pdf.append(xref).append("trailer\n<< /Size ").append(size)
                .append(" /Root 1 0 R >>\nstartxref\n").append(start).append("\n%%EOF\n");
        return pdf.toString().getBytes(StandardCharsets.US_ASCII);
    }

    private static boolean listed(EnvelopesInformation list, String id) {
        if (list.getEnvelopes() != null) {
            for (Envelope e : list.getEnvelopes()) {
                if (id.equals(e.getEnvelopeId())) {
                    return true;
                }
            }
        }
        return false;
    }

    private static boolean moved(FoldersResponse answer, String id) {
        if (answer.getEnvelopes() != null) {
            for (EnvelopeSummary e : answer.getEnvelopes()) {
                if (id.equals(e.getEnvelopeId())) {
                    return true;
                }
            }
        }
        return false;
    }

    /** The calls of the Plan 1.3 spec, section 10: a draft with a PDF, sent,
     *  read, listed, its recipients, documents and custom fields, then to the
     *  recycle bin and back. */
    private static void envelopeCalls(ApiClient api, String accountId) {
        String step = "create draft";
        try {
            EnvelopesApi envelopes = new EnvelopesApi(api);
            FoldersApi folders = new FoldersApi(api);
            EnvelopesApi.ListStatusChangesOptions byDate = envelopes.new ListStatusChangesOptions();
            byDate.setFromDate(
                    Instant.now().minusSeconds(3600).truncatedTo(ChronoUnit.SECONDS).toString());
            EnvelopesApi.ListStatusChangesOptions inBin = envelopes.new ListStatusChangesOptions();
            inBin.setFolderIds("recyclebin");

            Document document = new Document();
            document.setDocumentId("1");
            document.setName("smoke.pdf");
            document.setFileExtension("pdf");
            document.setDocumentBase64(Base64.getEncoder().encodeToString(smokePdf()));
            Signer signer = new Signer();
            signer.setRecipientId("1");
            signer.setRoutingOrder("1");
            signer.setName("Smoke Signer");
            signer.setEmail("signer@example.test");
            Recipients recipients = new Recipients();
            recipients.setSigners(Arrays.asList(signer));
            TextCustomField field = new TextCustomField();
            field.setName("smokeRun");
            field.setValue(LANG);
            field.setShow("true");
            CustomFields customFields = new CustomFields();
            customFields.setTextCustomFields(Arrays.asList(field));
            EnvelopeDefinition definition = new EnvelopeDefinition();
            definition.setEmailSubject("SDK smoke");
            definition.setStatus("created");
            definition.setDocuments(Arrays.asList(document));
            definition.setRecipients(recipients);
            definition.setCustomFields(customFields);
            EnvelopeSummary draft = envelopes.createEnvelope(accountId, definition);
            String id = draft.getEnvelopeId();
            check(id != null && !id.isEmpty(), "no envelopeId");
            check("created".equals(draft.getStatus()), "status is not created");
            System.out.println("create draft: ok");

            step = "send";
            Envelope send = new Envelope();
            send.setStatus("sent");
            check(id.equals(envelopes.update(accountId, id, send).getEnvelopeId()),
                    "the answer names another envelope");
            System.out.println("send: ok");

            step = "get";
            Envelope read = envelopes.getEnvelope(accountId, id);
            check(id.equals(read.getEnvelopeId()), "the answer names another envelope");
            check("sent".equals(read.getStatus()), "status is not sent");
            System.out.println("get: ok, status sent");

            step = "list status changes";
            check(listed(envelopes.listStatusChanges(accountId, byDate), id),
                    "the envelope is not listed");
            System.out.println("list status changes from a date: ok");

            step = "list recipients";
            var signers = envelopes.listRecipients(accountId, id).getSigners();
            check(signers != null && signers.size() == 1
                    && "1".equals(signers.get(0).getRecipientId()), "not the one signer");
            check("signer@example.test".equals(signers.get(0).getEmail()), "not the email sent");
            check("sent".equals(signers.get(0).getStatus()), "the signer is not sent");
            System.out.println("list recipients: ok");

            step = "list documents";
            var documents = envelopes.listDocuments(accountId, id).getEnvelopeDocuments();
            check(documents != null && documents.size() == 1
                    && "1".equals(documents.get(0).getDocumentId()), "not the one document");
            check("smoke.pdf".equals(documents.get(0).getName()), "not the name sent");
            System.out.println("list documents: ok");

            step = "list custom fields";
            var fields = envelopes.listCustomFields(accountId, id).getTextCustomFields();
            check(fields != null && fields.size() == 1
                    && "smokeRun".equals(fields.get(0).getName())
                    && LANG.equals(fields.get(0).getValue()), "not the one field");
            System.out.println("list custom fields: ok");

            step = "move to the recycle bin";
            FoldersRequest request = new FoldersRequest();
            request.setEnvelopeIds(Arrays.asList(id));
            check(moved(folders.moveEnvelopes(accountId, "recyclebin", request), id),
                    "the answer does not name the envelope");
            check(!listed(envelopes.listStatusChanges(accountId, byDate), id),
                    "the envelope is still listed");
            check(listed(envelopes.listStatusChanges(accountId, inBin), id),
                    "the recycle bin does not list the envelope");
            System.out.println("move to the recycle bin: ok");

            step = "move back";
            check(moved(folders.moveEnvelopes(accountId, "sentitems", request), id),
                    "the answer does not name the envelope");
            check(listed(envelopes.listStatusChanges(accountId, byDate), id),
                    "the envelope is not listed again");
            // The bin voids an envelope in process, and a restore leaves it voided (D-0004).
            check("voided".equals(envelopes.getEnvelope(accountId, id).getStatus()),
                    "status is not voided");
            System.out.println("move back: ok, voided by the recycle bin (D-0004)");
        } catch (CheckFailed e) {
            finish("FAIL " + step + ": " + e.getMessage(), 1);
        } catch (Exception e) {
            finish("FAIL " + step + ": " + describe(e), 1);
        }
    }

    /** The value of the text tab, which the form data must answer. */
    private static final String TEXT_VALUE = "smoke text value";
    /** The signature every PNG file starts with. */
    private static final byte[] PNG_MAGIC = {
        (byte) 0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
    };

    private static boolean filled(String value) {
        return value != null && !value.isEmpty();
    }

    private static <T> int count(List<T> list) {
        return list == null ? 0 : list.size();
    }

    /** The calls of the Plan 1.4b spec, section 14: an envelope sent at
     *  create with a PDF that shows {@code /sn1/}, one signer with a fixed and
     *  an anchor signHere tab and a text tab; its recipients with their tabs,
     *  the signer's tabs, the form data and page 1's image. */
    private static void tabCalls(ApiClient api, String accountId) {
        String step = "create with tabs";
        try {
            EnvelopesApi envelopes = new EnvelopesApi(api);

            Document document = new Document();
            document.setDocumentId("1");
            document.setName("anchor.pdf");
            document.setFileExtension("pdf");
            document.setDocumentBase64(Base64.getEncoder().encodeToString(anchorPdf()));
            SignHere fixed = new SignHere();
            fixed.setDocumentId("1");
            fixed.setPageNumber("1");
            fixed.setXPosition("100");
            fixed.setYPosition("600");
            SignHere anchor = new SignHere();
            anchor.setAnchorString("/sn1/");
            Text text = new Text();
            text.setDocumentId("1");
            text.setPageNumber("1");
            text.setXPosition("100");
            text.setYPosition("500");
            text.setTabLabel("smokeText");
            text.setValue(TEXT_VALUE);
            Tabs tabs = new Tabs();
            tabs.setSignHereTabs(Arrays.asList(fixed, anchor));
            tabs.setTextTabs(Arrays.asList(text));
            Signer signer = new Signer();
            signer.setRecipientId("1");
            signer.setRoutingOrder("1");
            signer.setName("Smoke Signer");
            signer.setEmail("signer@example.test");
            signer.setTabs(tabs);
            Recipients recipients = new Recipients();
            recipients.setSigners(Arrays.asList(signer));
            EnvelopeDefinition definition = new EnvelopeDefinition();
            definition.setEmailSubject("SDK smoke tabs");
            definition.setStatus("sent");
            definition.setDocuments(Arrays.asList(document));
            definition.setRecipients(recipients);
            EnvelopeSummary created = envelopes.createEnvelope(accountId, definition);
            String id = created.getEnvelopeId();
            check(filled(id), "no envelopeId");
            check("sent".equals(created.getStatus()), "status is not sent");
            System.out.println("create with tabs: ok, sent");

            step = "list recipients with tabs";
            EnvelopesApi.ListRecipientsOptions withTabs = envelopes.new ListRecipientsOptions();
            withTabs.setIncludeTabs("true");
            List<Signer> signers = envelopes.listRecipients(accountId, id, withTabs).getSigners();
            check(signers != null && signers.size() == 1
                    && "1".equals(signers.get(0).getRecipientId()), "not the one signer");
            Tabs held = signers.get(0).getTabs();
            check(held != null, "no tabs");
            check(count(held.getSignHereTabs()) == 2, "not two signHere tabs");
            check(count(held.getTextTabs()) == 1, "not one text tab");
            System.out.println("list recipients with tabs: ok, 2 signHere and 1 text tab");

            step = "list tabs";
            Tabs listed = envelopes.listTabs(accountId, id, "1");
            List<SignHere> anchored = new ArrayList<>();
            if (listed.getSignHereTabs() != null) {
                for (SignHere t : listed.getSignHereTabs()) {
                    if ("/sn1/".equals(t.getAnchorString())) {
                        anchored.add(t);
                    }
                }
            }
            check(anchored.size() == 1, "not one anchor tab");
            SignHere placed = anchored.get(0);
            check(filled(placed.getPageNumber()) && filled(placed.getXPosition())
                    && filled(placed.getYPosition()), "the anchor tab has no page or position");
            System.out.println("list tabs: ok, the anchor tab is placed");

            step = "get form data";
            EnvelopeFormData form = envelopes.getFormData(accountId, id);
            boolean found = false;
            if (form.getFormData() != null) {
                for (FormDataItem item : form.getFormData()) {
                    found |= TEXT_VALUE.equals(item.getValue());
                }
            }
            check(found, "the text tab value is not in it");
            System.out.println("get form data: ok");

            step = "get page image";
            byte[] image = envelopes.getDocumentPageImage(accountId, id, "1", "1");
            check(image != null && image.length > PNG_MAGIC.length
                    && Arrays.equals(Arrays.copyOf(image, PNG_MAGIC.length), PNG_MAGIC), "not a PNG");
            System.out.println("get page image: ok, a PNG");
        } catch (CheckFailed e) {
            finish("FAIL " + step + ": " + e.getMessage(), 1);
        } catch (Exception e) {
            finish("FAIL " + step + ": " + describe(e), 1);
        }
    }

    public static void main(String[] args) {
        String clientId = env("SMOKE_CLIENT_ID");
        String userId = env("SMOKE_USER_A_ID");
        String accountId = env("SMOKE_ACCOUNT_ID");
        try {
            byte[] key = Files.readAllBytes(Paths.get(KEY_FILE));
            ApiClient api = new ApiClient("https://demo.docusign.net/restapi");
            api.setOAuthBasePath(OAUTH_HOST);

            String access = null;
            try {
                OAuth.OAuthToken token = api.requestJWTUserToken(
                        clientId, userId, Arrays.asList("signature", "impersonation"), key, 3600L);
                access = token == null ? null : token.getAccessToken();
            } catch (Exception e) {
                finish("FAIL jwt grant: " + describe(e), 1);
            }
            if (access == null || access.isEmpty()) {
                finish("FAIL jwt grant: no access_token in the answer", 1);
            }
            System.out.println("jwt grant: ok (an access token came back; not printed)");

            OAuth.UserInfo info = null;
            try {
                info = api.getUserInfo(access);
            } catch (Exception e) {
                finish("FAIL userinfo: " + describe(e), 1);
            }
            List<String> accounts = new ArrayList<>();
            if (info.getAccounts() != null) {
                for (var a : info.getAccounts()) {
                    accounts.add(a.getAccountId());
                }
            }
            if (!userId.equals(info.getSub())) {
                finish("FAIL userinfo: sub is not user A", 1);
            }
            if (!accounts.contains(accountId)) {
                finish("FAIL userinfo: the seeded account is not listed", 1);
            }
            System.out.println("userinfo: sub is user A; " + accounts.size()
                    + " account(s), the seeded one among them");

            api.addDefaultHeader("Authorization", "Bearer " + access);
            envelopeCalls(api, accountId);
            tabCalls(api, accountId);
            finish("PASS", 0);
        } catch (Exception e) {
            finish("FAIL unexpected " + describe(e), 1);
        }
    }
}
