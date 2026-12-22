// SPDX-License-Identifier: GPL-3.0-or-later
using System.Buffers.Binary;
using System.Security.Cryptography;
using System.Text;

namespace Koke.AgentPanel.Generator;

/// <summary>
/// The digests in the generated file's head, by which cargo sees without .NET that it is stale:
/// panel/freshness.rs computes the same.
/// </summary>
internal static class Freshness
{
    internal const string Notice =
        "// SPDX-License-Identifier: GPL-3.0-or-later\n"
        + "// Generated from crates/kokewm-core/panel/Koke.AgentPanel by scripts/agent-panel.sh regen.\n"
        + "// Do not edit.\n";

    private const string Panel = "crates/kokewm-core/panel/";
    private const string Sdk = "policy/Koke.Policy.Sdk/";

    internal static string Stamp(string root, string body) =>
        $"{Notice}// source-sha256: {Source(root)}\n// body-sha256: {Hex(SHA256.HashData(Encoding.UTF8.GetBytes(body)))}\n{body}";

    /// <summary>Of each input in the order of its path's bytes: the path and the content, each after its length.</summary>
    internal static string Source(string root)
    {
        using var hash = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
        Span<byte> length = stackalloc byte[8];
        foreach (var path in Inputs(root).Order(StringComparer.Ordinal))
        {
            foreach (var part in (byte[][])[Encoding.UTF8.GetBytes(path), File.ReadAllBytes(Path.Combine(root, path))])
            {
                BinaryPrimitives.WriteInt64LittleEndian(length, part.LongLength);
                hash.AppendData(length);
                hash.AppendData(part);
            }
        }

        return Hex(hash.GetHashAndReset());
    }

    private static IEnumerable<string> Inputs(string root) =>
    [
        Panel + "Directory.Build.props",
        Sdk + "Animation.cs",
        .. Sources(root, Panel + "Koke.AgentPanel"),
        .. Sources(root, Panel + "Koke.AgentPanel.Generator"),
        .. Sources(root, Sdk + "Ui"),
    ];

    private static IEnumerable<string> Sources(string root, string directory) =>
        Directory.EnumerateFiles(Path.Combine(root, directory), "*", SearchOption.AllDirectories)
            .Where(file => Path.GetExtension(file) is ".cs" or ".csproj")
            .Select(file => Path.GetRelativePath(root, file).Replace('\\', '/'))
            .Where(path => !path.Split('/').Any(part => part is "bin" or "obj"));

    private static string Hex(byte[] bytes) => Convert.ToHexStringLower(bytes);
}
