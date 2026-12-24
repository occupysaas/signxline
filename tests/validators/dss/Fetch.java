import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.HexFormat;

/**
 * Fetches the libraries of a lock file from Maven Central and checks them.
 * Used only while the image is built, which has no curl.
 *
 * usage: Fetch <lock file> <folder>
 */
public final class Fetch {
    public static void main(String[] args) throws Exception {
        try (HttpClient client = HttpClient.newHttpClient()) {
            for (String line : Files.readAllLines(Path.of(args[0]))) {
                String[] entry = line.split("  ");
                URI uri = URI.create("https://repo1.maven.org/maven2/" + entry[1]);
                HttpResponse<byte[]> answer =
                        client.send(HttpRequest.newBuilder(uri).build(), HttpResponse.BodyHandlers.ofByteArray());
                String sum = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(answer.body()));
                if (answer.statusCode() != 200 || !sum.equals(entry[0])) {
                    throw new IllegalStateException(uri + ": status " + answer.statusCode() + ", SHA-256 " + sum);
                }
                Files.write(Path.of(args[1], Path.of(entry[1]).getFileName().toString()), answer.body());
            }
        }
    }
}
