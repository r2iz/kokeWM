// SPDX-License-Identifier: GPL-3.0-or-later
using System.Reflection;
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Microsoft.CodeAnalysis;

namespace Koke.Policy.Compiler;

/// <summary>
/// What a policy's source is compiled against (m3-plan 3.30): the framework's reference
/// assemblies from the installed targeting pack of the running runtime's version, else the
/// running runtime's own assemblies (said once: their types are not always where the reference
/// assemblies have them); and the SDK and the default package (m6-plan K6) as the host loaded
/// them, from the bytes of their files read at the host's start, so that a package updated under
/// a running host does not change what its compilations see.
/// </summary>
sealed class ReferenceSet
{
    const string PackName = "Microsoft.NETCore.App.Ref";

    ReferenceSet(string kind, IReadOnlyList<MetadataReference> references, Guid sdkMvid, Guid wireMvid, Guid defaultsMvid)
    {
        Kind = kind;
        References = references;
        SdkMvid = sdkMvid;
        WireMvid = wireMvid;
        DefaultsMvid = defaultsMvid;
    }

    /// <summary>Where the framework's references came from: <c>targeting pack VERSION</c> or <c>runtime VERSION</c>.</summary>
    public string Kind { get; }

    /// <summary>The framework's references, the SDK's and the default package's.</summary>
    public IReadOnlyList<MetadataReference> References { get; }

    /// <summary>The SDK the host loaded (its module's MVID).</summary>
    public Guid SdkMvid { get; }

    /// <summary>The wire types the host loaded (its module's MVID).</summary>
    public Guid WireMvid { get; }

    /// <summary>The default package the host loaded (its module's MVID).</summary>
    public Guid DefaultsMvid { get; }

    /// <summary>
    /// The references for the runtime in <paramref name="runtimeDirectory"/> (by default the
    /// running one: <c>DOTNET_ROOT/shared/Microsoft.NETCore.App/VERSION</c>), whose targeting
    /// pack is looked for in <c>DOTNET_ROOT/packs</c>.
    /// </summary>
    public static ReferenceSet Load(TextWriter log, string? runtimeDirectory = null)
    {
        var running = Path.GetDirectoryName(typeof(object).Assembly.Location)!;
        var runtime = Path.TrimEndingDirectorySeparator(runtimeDirectory ?? running);
        string version = Path.GetFileName(runtime);
        var root = Path.GetFullPath(Path.Combine(runtime, "..", "..", ".."));
        string kind;
        List<MetadataReference> references;
        if (Pack(root, version) is { } pack)
        {
            kind = $"targeting pack {Path.GetFileName(Path.GetDirectoryName(Path.GetDirectoryName(pack)))}";
            references = [.. Directory.EnumerateFiles(pack, "*.dll").Order(StringComparer.Ordinal).Select(f => MetadataReference.CreateFromFile(f))];
        }
        else
        {
            kind = $"runtime {Path.GetFileName(running)}";
            log.WriteLine($"koke-policy: no targeting pack {PackName} {version} in {Path.Combine(root, "packs")}; " +
                "policies compile against the running runtime's assemblies, whose types are not always where the reference assemblies have them");
            references = [.. Trusted(running).Select(f => MetadataReference.CreateFromFile(f))];
        }
        var sdk = typeof(IPolicy).Assembly;
        var defaults = typeof(DefaultDecoration).Assembly;
        foreach (var loaded in (ReadOnlySpan<Assembly>)[sdk, defaults])
            references.Add(MetadataReference.CreateFromImage(File.ReadAllBytes(loaded.Location), filePath: loaded.Location));
        var wire = typeof(Koke.Policy.Wire.FrameReader).Assembly;
        return new ReferenceSet(kind, references, sdk.ManifestModule.ModuleVersionId, wire.ManifestModule.ModuleVersionId,
            defaults.ManifestModule.ModuleVersionId);
    }

    // The reference assemblies of the newest pack of `version`'s major and minor, if one is installed.
    static string? Pack(string root, string version)
    {
        if (!Version.TryParse(version, out var runtime)) return null;
        var packs = Path.Combine(root, "packs", PackName);
        if (!Directory.Exists(packs)) return null;
        return Directory.EnumerateDirectories(packs)
            .Select(dir => (Dir: dir, Version: Version.TryParse(Path.GetFileName(dir), out var v) ? v : null))
            .Where(p => p.Version is { } v && v.Major == runtime.Major && v.Minor == runtime.Minor)
            .OrderByDescending(p => p.Version)
            .Select(p => Path.Combine(p.Dir, "ref", $"net{runtime.Major}.{runtime.Minor}"))
            .FirstOrDefault(dir => Directory.Exists(dir) && Directory.EnumerateFiles(dir, "*.dll").Any());
    }

    // The running runtime's assemblies the host trusts (TRUSTED_PLATFORM_ASSEMBLIES) in `directory`.
    static IEnumerable<string> Trusted(string directory) =>
        ((AppContext.GetData("TRUSTED_PLATFORM_ASSEMBLIES") as string) ?? "")
            .Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries)
            .Where(f => Path.GetDirectoryName(f) == directory && IsManaged(f))
            .Order(StringComparer.Ordinal);

    static bool IsManaged(string path)
    {
        try
        {
            AssemblyName.GetAssemblyName(path);
            return true;
        }
        catch (BadImageFormatException)
        {
            return false;
        }
    }
}
