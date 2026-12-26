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
                HttpResponse<byte[]> answer = get(client, uri);
                String sum = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(answer.body()));
                if (answer.statusCode() != 200 || !sum.equals(entry[0])) {
                    throw new IllegalStateException(uri + ": status " + answer.statusCode() + ", SHA-256 " + sum);
                }
                Files.write(Path.of(args[1], Path.of(entry[1]).getFileName().toString()), answer.body());
            }
        }
    }

    /**
     * Asks again, up to 8 times in all within about 4 minutes, after any answer but 200. Maven Central limits requests per address, and has
     * said 404 for a file it has. The lock file names only files that exist.
     */
    private static HttpResponse<byte[]> get(HttpClient client, URI uri) throws Exception {
        for (int wait = 2; ; wait *= 2) {
            HttpResponse<byte[]> answer =
                    client.send(HttpRequest.newBuilder(uri).build(), HttpResponse.BodyHandlers.ofByteArray());
            int status = answer.statusCode();
            if (status == 200 || wait > 128) {
                return answer;
            }
            System.err.println(uri + ": status " + status + ", again in " + wait + " s");
            Thread.sleep(wait * 1000L);
        }
    }
}
