// SPDX-License-Identifier: GPL-3.0-or-later
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using Koke.Policy.Host;
using Microsoft.CodeAnalysis.CSharp;

namespace Koke.Policy.Compiler;

/// <summary>What else than the source a compilation depends on (m3-plan 3.31).</summary>
/// <param name="SdkMvid">The SDK the host loaded.</param>
/// <param name="WireMvid">The wire types the host loaded.</param>
/// <param name="DefaultsMvid">The default package the host loaded.</param>
/// <param name="TranslatorMvid">The translator the host's compiles run (m7-plan 4.3).</param>
/// <param name="Roslyn">Roslyn's version.</param>
/// <param name="Language">The C# version.</param>
/// <param name="Defines">The symbols defined.</param>
/// <param name="References">Where the framework's references came from (<see cref="ReferenceSet.Kind"/>).</param>
sealed record CompileIdentity(Guid SdkMvid, Guid WireMvid, Guid DefaultsMvid, Guid TranslatorMvid, string Roslyn, string Language, string Defines, string References)
{
    /// <summary>What <paramref name="compiler"/> compiles against and with, in this process.</summary>
    public static CompileIdentity Of(PolicyCompiler compiler, ReferenceSet references, GeneratorSet generators) => new(
        references.SdkMvid,
        references.WireMvid,
        references.DefaultsMvid,
        generators.TranslatorMvid,
        typeof(CSharpCompilation).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion
            ?? typeof(CSharpCompilation).Assembly.GetName().Version?.ToString() ?? "",
        compiler.Language,
        compiler.Defines,
        references.Kind);
}

/// <summary>
/// The key a compiled source is cached under (m3-plan 3.31): SHA-256 of the source's hash and
/// what else the compilation depends on, so that a package update (another SDK or default
/// package, another Roslyn) does not hand a host an assembly built for another, which would fail
/// later with a
/// MissingMethodException.
/// </summary>
static class CacheKey
{
    public static string Of(string sourceHash, CompileIdentity identity)
    {
        var text = string.Join('\n',
            "kokewm-policy-cache 2", sourceHash, identity.SdkMvid.ToString("N"), identity.WireMvid.ToString("N"),
            identity.DefaultsMvid.ToString("N"), identity.TranslatorMvid.ToString("N"), identity.Roslyn, identity.Language, identity.Defines, identity.References);
        return Convert.ToHexStringLower(SHA256.HashData(Encoding.UTF8.GetBytes(text)));
    }
}

/// <summary>
/// The compiled sources (<c>KOKE_POLICY_CACHE</c>): each in <c>KEY/policy.dll</c> of a private
/// directory (<see cref="PrivateDirectory"/>), which is checked again before every read: a host
/// runs what it reads there.
/// </summary>
sealed class CompileCache
{
    const string FileName = "policy.dll";

    readonly string _directory;

    /// <exception cref="UnsafeDirectoryException">The directory is not private.</exception>
    /// <exception cref="IOException">It cannot be made or looked at.</exception>
    public CompileCache(string directory)
    {
        _directory = PrivateDirectory.Ensure(directory);
    }

    /// <summary>The assembly cached under <paramref name="key"/>, if there is one.</summary>
    /// <exception cref="UnsafeDirectoryException">The directory is not private any more.</exception>
    public byte[]? Read(string key)
    {
        PrivateDirectory.Check(_directory);
        var entry = Path.Combine(_directory, key);
        if (!Directory.Exists(entry)) return null;
        PrivateDirectory.Check(entry);
        var file = Path.Combine(entry, FileName);
        return File.Exists(file) ? File.ReadAllBytes(file) : null;
    }

    /// <summary>Caches <paramref name="assembly"/> under <paramref name="key"/>, whole or not at all.</summary>
    /// <exception cref="IOException">It cannot be written.</exception>
    public void Write(string key, byte[] assembly)
    {
        var entry = Path.Combine(_directory, key);
        if (Directory.Exists(entry)) return;
        var making = PrivateDirectory.Ensure(Path.Combine(_directory, $".{key}.{Environment.ProcessId}.{Guid.NewGuid():N}"));
        try
        {
            using (var stream = new FileStream(Path.Combine(making, FileName), FileMode.CreateNew, FileAccess.Write))
            {
                stream.Write(assembly);
                stream.Flush(flushToDisk: true);
            }
            Directory.Move(making, entry);
        }
        catch (IOException) when (Directory.Exists(entry))
        {
            // Another host cached it meanwhile.
        }
        finally
        {
            if (Directory.Exists(making)) Directory.Delete(making, recursive: true);
        }
    }

    /// <summary>
    /// Caches <paramref name="assembly"/> under <paramref name="key"/> in place of what is there:
    /// a reader finds the old one or the new one, whole.
    /// </summary>
    /// <exception cref="UnsafeDirectoryException">The directory is not private any more.</exception>
    /// <exception cref="IOException">It cannot be written.</exception>
    public void Replace(string key, byte[] assembly)
    {
        PrivateDirectory.Check(_directory);
        var entry = Path.Combine(_directory, key);
        if (!Directory.Exists(entry))
        {
            Write(key, assembly);
            return;
        }
        PrivateDirectory.Check(entry);
        var making = Path.Combine(entry, $".{FileName}.{Environment.ProcessId}.{Guid.NewGuid():N}");
        try
        {
            using (var stream = new FileStream(making, FileMode.CreateNew, FileAccess.Write))
            {
                stream.Write(assembly);
                stream.Flush(flushToDisk: true);
            }
            File.Move(making, Path.Combine(entry, FileName), overwrite: true);
        }
        finally
        {
            File.Delete(making);
        }
    }
}
