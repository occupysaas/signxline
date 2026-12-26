using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using DocuSign.CodeExamples.Models;
using Newtonsoft.Json.Linq;
using Xunit;
using Xunit.Abstractions;

// Run just one discovered case. A skip, an error after the test, or no
// result at all must never be reported as a pass.
#pragma warning disable xUnit3000 // That is about app domains, which .NET 8 has none of.
sealed class Suite : IMessageSink
{
    readonly List<ITestCase> found = new();
    readonly ManualResetEventSlim discovered = new();
    readonly ManualResetEventSlim finished = new();
    readonly List<string> errors = new();
    int passed;

    public bool OnMessage(IMessageSinkMessage message)
    {
        lock (found)
        {
            switch (message)
            {
                case ITestCaseDiscoveryMessage item:
                    found.Add(item.TestCase);
                    break;
                case IDiscoveryCompleteMessage:
                    discovered.Set();
                    break;
                case ITestPassed:
                    passed++;
                    break;
                case ITestSkipped skip:
                    errors.Add("skipped: " + skip.Reason);
                    break;
                case IFailureInformation failure:
                    errors.AddRange(failure.Messages);
                    break;
                case ITestAssemblyFinished end:
                    if (end.TestsRun != 1 || end.TestsFailed != 0 || end.TestsSkipped != 0)
                        errors.Add("expected one successful test");
                    finished.Set();
                    break;
            }
        }
        return true;
    }

    public void Run(string name)
    {
        using var runner = new XunitFrontController(AppDomainSupport.Denied, typeof(Suite).Assembly.Location, shadowCopy: false);
        runner.Find(false, this, TestFrameworkOptions.ForDiscovery());
        discovered.Wait();
        var selected = found.Where(test => test.TestMethod.Method.Name == name).ToArray();
        if (selected.Length != 1)
            throw new Exception($"found {selected.Length} tests named {name}");
        runner.RunTests(selected, this, TestFrameworkOptions.ForExecution());
        finished.Wait();
        if (errors.Count != 0)
            throw new Exception(string.Join("\n", errors));
        if (passed != 1)
            throw new Exception($"expected one pass, got {passed}");
    }
}

// Only the harness's own tests select these.
public class RunnerChecks
{
    [Fact] public void Passed() { }
    [Fact(Skip = "deliberate")] public void Skipped() { }

    [Fact]
    public void DocumentList()
    {
        // Resolve the internal method without making a request.
        Assert.NotNull(Driver.DocumentReader());
        var list = new EnvelopeDocuments
        {
            EnvelopeId = "env",
            Documents = new()
            {
                new() { DocumentId = "combined" },
                new() { DocumentId = "archive" },
                new() { DocumentId = "2", Name = "First", Type = "content" },
                new() { DocumentId = "1", Name = "Second", Type = "content" }
            }
        };
        var result = JObject.Parse(Driver.Serialize(Driver.Documents(list)));
        Assert.Equal("env", (string)result["data"]["envelopeId"]);
        var docs = result["data"]["envelopeDocuments"];
        Assert.Equal(new[] { "2", "1" }, docs.Select(doc => (string)doc["documentId"]));
        Assert.Equal("First", (string)docs[0]["name"]);
        Assert.Equal("content", (string)docs[0]["type"]);
    }
}
