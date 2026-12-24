import eu.europa.esig.dss.enumerations.Indication;
import eu.europa.esig.dss.jaxb.object.Message;
import eu.europa.esig.dss.model.FileDocument;
import eu.europa.esig.dss.model.x509.CertificateToken;
import eu.europa.esig.dss.simplereport.SimpleReport;
import eu.europa.esig.dss.simplereport.jaxb.XmlMessage;
import eu.europa.esig.dss.simplereport.jaxb.XmlTimestamp;
import eu.europa.esig.dss.spi.validation.CommonCertificateVerifier;
import eu.europa.esig.dss.spi.x509.CommonTrustedCertificateSource;
import eu.europa.esig.dss.spi.x509.revocation.crl.ExternalResourcesCRLSource;
import eu.europa.esig.dss.validation.SignedDocumentValidator;
import eu.europa.esig.dss.validation.reports.Reports;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.nio.file.Files;
import java.security.cert.Certificate;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.List;

/**
 * Judges the one signature of a PDF with the EU DSS library. Prints one JSON
 * line; exit 0 only for a full pass at exactly the level asked for, 1 for a file
 * that fails, 2 without a line if a certificate or list can't be read.
 *
 * usage: Validate B-B|B-T
 * Reads /in/file.pdf, the trusted certificates (PEM or DER) in /in/trust, the
 * revocation lists (DER) in /in/crl and the policy /app/policy.xml. Nothing is
 * fetched. With --report as second argument, DSS's detailed report goes to
 * standard error.
 */
public final class Validate {
    private static final File IN = new File("/in");

    private String level = "none";
    private String timestamp = "none";
    private final List<String> problems = new ArrayList<>();
    private final List<String> notes = new ArrayList<>();

    public static void main(String[] args) {
        CommonCertificateVerifier verifier = null;
        try {
            verifier = verifier();
        } catch (Exception e) {
            System.err.println("can't read the certificates and lists: " + e);
            System.exit(2);
        }
        Validate run = new Validate();
        try {
            run.judge(verifier, args[0], args.length > 1 && args[1].equals("--report"));
        } catch (Exception e) {
            // A file that can't be read is a failed file, with the reason.
            run.problems.add(e.getClass().getSimpleName() + ": " + e.getMessage());
        }
        boolean pass = run.problems.isEmpty();
        List<String> detail = new ArrayList<>(run.problems);
        detail.addAll(run.notes);
        System.out.println("{\"validator\": \"dss\", \"verdict\": \"" + (pass ? "pass" : "fail")
                + "\", \"level\": " + json(run.level) + ", \"timestamp\": " + json(run.timestamp)
                + ", \"detail\": " + json(String.join("; ", detail)) + "}");
        System.exit(pass ? 0 : 1);
    }

    /** What to judge the file by: the trusted certificates and the lists. */
    private static CommonCertificateVerifier verifier() throws Exception {
        CommonTrustedCertificateSource trusted = new CommonTrustedCertificateSource();
        CertificateFactory x509 = CertificateFactory.getInstance("X.509");
        for (File file : files("trust")) {
            try (InputStream in = new FileInputStream(file)) {
                Collection<? extends Certificate> certificates = x509.generateCertificates(in);
                if (certificates.isEmpty()) {
                    throw new IllegalStateException("no certificate in " + file);
                }
                for (Certificate certificate : certificates) {
                    trusted.addCertificate(new CertificateToken((X509Certificate) certificate));
                }
            }
        }
        List<InputStream> lists = new ArrayList<>();
        for (File file : files("crl")) {
            byte[] list = Files.readAllBytes(file.toPath());
            // DSS itself would pass over a list that is cut off.
            x509.generateCRL(new ByteArrayInputStream(list));
            lists.add(new ByteArrayInputStream(list));
        }

        CommonCertificateVerifier verifier = new CommonCertificateVerifier();
        verifier.setTrustedCertSources(trusted);
        verifier.setCrlSource(new ExternalResourcesCRLSource(lists.toArray(new InputStream[0])));
        // No online sources: no certificates from issuers' addresses, no OCSP.
        verifier.setAIASource(null);
        verifier.setOcspSource(null);
        return verifier;
    }

    private void judge(CommonCertificateVerifier verifier, String want, boolean printReport) throws Exception {
        SignedDocumentValidator validator =
                SignedDocumentValidator.fromDocument(new FileDocument(new File(IN, "file.pdf")));
        validator.setCertificateVerifier(verifier);
        Reports reports = validator.validateDocument(new File("/app/policy.xml"));
        if (printReport) {
            System.err.println(reports.getXmlDetailedReport());
        }

        SimpleReport report = reports.getSimpleReport();
        List<String> ids = report.getSignatureIdList();
        if (ids.size() != 1) {
            problems.add(ids.size() + " signatures, wanted 1");
            return;
        }
        String id = ids.get(0);
        level = String.valueOf(report.getSignatureFormat(id)).replace("PAdES-BASELINE-", "B-");

        Indication indication = report.getIndication(id);
        String verdict = "signature: " + indication;
        if (report.getSubIndication(id) != null) {
            verdict += "/" + report.getSubIndication(id);
        }
        (indication == Indication.TOTAL_PASSED ? notes : problems).add(verdict);
        for (Message m : report.getAdESValidationErrors(id)) {
            notes.add("error: " + m.getValue());
        }
        for (Message m : report.getAdESValidationWarnings(id)) {
            notes.add("warning: " + m.getValue());
        }

        List<XmlTimestamp> stamps = report.getSignatureTimestamps(id);
        for (XmlTimestamp stamp : stamps) {
            boolean passed = stamp.getIndication() == Indication.PASSED;
            if (!timestamp.equals("failed")) {
                timestamp = passed ? "passed" : "failed";
            }
            if (!passed) {
                problems.add("timestamp: " + stamp.getIndication() + "/" + stamp.getSubIndication());
            }
            if (stamp.getAdESValidationDetails() != null) {
                for (XmlMessage m : stamp.getAdESValidationDetails().getError()) {
                    notes.add("timestamp error: " + m.getValue());
                }
                for (XmlMessage m : stamp.getAdESValidationDetails().getWarning()) {
                    notes.add("timestamp warning: " + m.getValue());
                }
            }
        }

        if (!level.equals(want)) {
            problems.add("level is " + level + ", wanted " + want);
        }
        if (want.equals("B-T") && stamps.isEmpty()) {
            problems.add("no timestamp was checked");
        }
    }

    private static File[] files(String folder) {
        File[] files = new File(IN, folder).listFiles();
        if (files == null) {
            throw new IllegalStateException("no folder " + folder);
        }
        Arrays.sort(files);
        return files;
    }

    private static String json(String s) {
        StringBuilder out = new StringBuilder("\"");
        for (char c : s.toCharArray()) {
            if (c == '"' || c == '\\') {
                out.append('\\').append(c);
            } else if (c < 0x20) {
                out.append(String.format("\\u%04x", (int) c));
            } else {
                out.append(c);
            }
        }
        return out.append('"').toString();
    }
}
