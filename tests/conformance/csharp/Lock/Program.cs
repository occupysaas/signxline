// Only for preparing a new list. Read the actual archives that restore used.
using System.Security.Cryptography;
using System.Xml.Linq;
using System.IO.Compression;

foreach (var file in Directory.EnumerateFiles("/packages", "*.nupkg", SearchOption.AllDirectories).Order(StringComparer.Ordinal))
{
    var directory = new FileInfo(file).Directory;
    var name = directory.Parent.Name;
    var version = directory.Name;
    var url = $"https://api.nuget.org/v3-flatcontainer/{name}/{version}/{name}.{version}.nupkg";
    using var input = File.OpenRead(file);
    var hash = Convert.ToHexString(SHA256.HashData(input)).ToLowerInvariant();
    using var archive = ZipFile.OpenRead(file);
    using var manifest = archive.Entries.Single(e => e.FullName.EndsWith(".nuspec") && !e.FullName.Contains('/')).Open();
    var metadata = XDocument.Load(manifest).Root.Elements().Single(e => e.Name.LocalName == "metadata");
    string Field(string key) => metadata.Elements().SingleOrDefault(e => e.Name.LocalName == key)?.Value;
    var licence = Field("license") ?? Field("licenseUrl") ?? "UNKNOWN";
    Console.WriteLine($"{hash}  {name} {version} {url} {licence.ReplaceLineEndings(" ")}");
}
