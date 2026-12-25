import com.google.gson.JsonObject;
import java.io.PrintStream;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.stream.Collectors;
import org.junit.platform.engine.TestExecutionResult;
import org.junit.platform.engine.discovery.DiscoverySelectors;
import org.junit.platform.engine.support.descriptor.MethodSource;
import org.junit.platform.launcher.TestExecutionListener;
import org.junit.platform.launcher.TestIdentifier;
import org.junit.platform.launcher.core.LauncherDiscoveryRequestBuilder;
import org.junit.platform.launcher.core.LauncherFactory;

/**
 * For suite.sh: runs the tests of one class whose names follow it, with JUnit,
 * and prints a line for each. The status is 0 only if all of these passed and
 * nothing else was told.
 */
public final class Suite implements TestExecutionListener {
    private final PrintStream out;
    private final List<String> passed = new ArrayList<>();
    private boolean failed;

    private Suite(PrintStream out) {
        this.out = out;
    }

    private void tell(TestIdentifier test, String message, String stack) {
        // What fails around the tests, such as a whole class, has no method.
        String name = test.getSource().filter(MethodSource.class::isInstance).map(MethodSource.class::cast)
                .map(MethodSource::getMethodName).orElse(test.getUniqueId());
        JsonObject line = new JsonObject();
        line.addProperty("name", name);
        line.addProperty("result", message == null ? "pass" : "fail");
        if (message == null) {
            passed.add(name);
        } else {
            failed = true;
            JsonObject error = new JsonObject();
            error.addProperty("message", message);
            error.addProperty("stack", stack);
            line.add("error", error);
        }
        out.println(line);
    }

    @Override
    public void executionSkipped(TestIdentifier test, String reason) {
        tell(test, "skipped: " + reason, null);
    }

    @Override
    public void executionFinished(TestIdentifier test, TestExecutionResult result) {
        if (result.getStatus() != TestExecutionResult.Status.SUCCESSFUL) {
            StringWriter stack = new StringWriter();
            result.getThrowable().ifPresent((error) -> error.printStackTrace(new PrintWriter(stack)));
            tell(test, result.getThrowable().map(Throwable::toString).orElse(result.getStatus().toString()), stack.toString());
        } else if (test.isTest()) {
            tell(test, null, null);
        }
    }

    public static void main(String[] args) {
        Suite suite = new Suite(System.out);
        System.setOut(System.err);
        List<String> wanted = Arrays.asList(args).subList(1, args.length);
        LauncherFactory.create().execute(LauncherDiscoveryRequestBuilder.request().selectors(wanted.stream()
                .map((name) -> DiscoverySelectors.selectMethod("tests.eSignature." + args[0] + "#" + name))
                .collect(Collectors.toList())).build(), suite);
        suite.passed.sort(null);
        System.exit(!suite.failed && suite.passed.equals(wanted.stream().sorted().collect(Collectors.toList())) ? 0 : 1);
    }
}
