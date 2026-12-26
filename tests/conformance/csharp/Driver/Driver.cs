using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using DocuSign.CodeExamples.Models;
using ESignature.Examples;
using Newtonsoft.Json;
using Newtonsoft.Json.Linq;
using Newtonsoft.Json.Serialization;

sealed class Driver
{
    const string Source = "/source/launcher-csharp/";
    const string Pdf = Source + "World_Wide_Corp_lorem.pdf";
    const string Plan = Source + "World_Wide_Corp_Battle_Plan_Trafalgar.docx";
    const string Salary = Source + "World_Wide_Corp_salary.docx";

    internal static string Serialize(object result) => JsonConvert.SerializeObject(result, new JsonSerializerSettings
    {
        ContractResolver = new CamelCasePropertyNamesContractResolver(),
        NullValueHandling = NullValueHandling.Ignore
    });

    readonly JObject page;
    readonly string token, basePath, account, id;

    Driver(string text)
    {
        page = JObject.Parse(text);
        token = (string)page["token"];
        basePath = (string)page["basePath"];
        account = (string)page["account"];
        id = (string)page["envelopeId"];
    }

    object Read(object data) => new { envelopeId = id, data };

    static object View((string envelopeId, string url) result) => new { result.envelopeId, result.url };

    // GetDocuments is public, but its declaring class is internal to the launcher.
    internal static Func<string, string, string, string, EnvelopeDocuments> DocumentReader() =>
        typeof(ListEnvelopeDocuments).Assembly
            .GetType("ESignature.Examples.ListEnvelopeDocumentsHelpers", throwOnError: true)
            .GetMethod("GetDocuments")
            .CreateDelegate<Func<string, string, string, string, EnvelopeDocuments>>();

    internal static object Documents(EnvelopeDocuments list) => new
    {
        envelopeId = list.EnvelopeId,
        data = new
        {
            envelopeId = list.EnvelopeId,
            // The first two entries are download options added by the example.
            envelopeDocuments = list.Documents.Skip(2)
        }
    };

    object Download()
    {
        var documents = page["documents"].ToObject<List<GetDocumentFromEnvelope.EnvelopeDocItem>>();
        var (stream, mimetype, docName) = GetDocumentFromEnvelope.DownloadDocument(
            token, basePath, account, id, documents, (string)page["documentId"]);
        using (stream)
        using (var bytes = new MemoryStream())
        {
            stream.CopyTo(bytes);
            return Read(new { base64 = bytes.ToArray(), mimetype, docName });
        }
    }

    object Move()
    {
        var name = (string)page["folderName"];
        if (name == null)
            return Read(DeleteRestoreEnvelope.DeleteEnvelope(token, basePath, account, id));
        var folders = DeleteRestoreEnvelope.GetFolders(token, basePath, account);
        var folder = DeleteRestoreEnvelope.GetFolderByName(folders.Folders, name)
            ?? throw new Exception($"the example finds no folder {name}");
        return Read(DeleteRestoreEnvelope.MoveEnvelopeToFolder(
            token, basePath, account, id, folder.FolderId, "recyclebin"));
    }

    object Run(string scenario)
    {
        var email = (string)page["signer"]?["email"];
        var name = (string)page["signer"]?["name"];
        var ccEmail = (string)page["copy"]?["email"];
        var ccName = (string)page["copy"]?["name"];
        var returnUrl = (string)page["returnUrl"];
        string PingUrl() => new Uri(new Uri(returnUrl), "/").ToString();

        switch (scenario)
        {
            case "1":
                return View(EmbeddedSigningCeremony.SendEnvelopeForEmbeddedSigning(
                    email, name, "1000", token, basePath, account, Pdf, returnUrl, PingUrl()));
            case "2":
                return new { envelopeId = SigningViaEmail.SendEnvelopeViaEmail(
                    email, name, ccEmail, ccName, token, basePath, account, Plan, Pdf, "sent") };
            case "3":
                var sent = CreateEnvelopeWithMultipleDocumentTypes.CreateAndSendEnvelope(
                    email, name, ccEmail, ccName, Plan, Pdf, token, basePath, account);
                if (!sent.statusOk)
                    throw new Exception($"{sent.errorCode}: {sent.errorMessage ?? sent.webEx?.Message}");
                return new { sent.envelopeId };
            case "4":
                return Read(ListAccountEnvelopes.ListAllEnvelope(token, basePath, account));
            case "5":
                return Read(GetEnvelopeInformation.GetEnvelope(token, basePath, account, id));
            case "6":
                return Read(ListEnvelopeRecipients.GetRecipients(token, basePath, account, id));
            case "7":
                return Documents(DocumentReader()(token, basePath, account, id));
            case "8":
                return Download();
            case "9":
                return Read(GetEnvelopeTabData.GetEnvelopeFormData(token, basePath, account, id));
            case "10":
                return View(SetEnvelopeTabValue.CreateEnvelopeAndUpdateTabData(
                    email, name, "1000", token, basePath, account, Salary, returnUrl, PingUrl()));
            case "11":
                return new { envelopeId = RecipientAuthAccessCode.CreateEnvelopeWithRecipientUsingAccessCodeAuth(
                    email, name, token, basePath, account, (string)page["accessCode"]) };
            case "12":
                return Read(GetCustomFields.ListAllCustomFieldsForEnvelope(token, basePath, account, id));
            case "13":
                return Move();
            default:
                throw new Exception($"no driver for scenario {scenario}");
        }
    }

    public static int Main(string[] args)
    {
        var output = Console.Out;
        Console.SetOut(Console.Error);
        var suite = args[0] == "suite";
        var name = args[1];
        try
        {
            object result;
            if (suite)
            {
                new Suite().Run(name);
                result = new { name, result = "pass" };
            }
            else
            {
                result = new Driver(args[2]).Run(name);
            }
            output.WriteLine(Serialize(result));
            return 0;
        }
        catch (Exception exception)
        {
            var error = exception.GetBaseException().Message;
            output.WriteLine(JsonConvert.SerializeObject(suite ? (object)new { name, result = "fail", error } : new { error }));
            return 1;
        }
    }
}
