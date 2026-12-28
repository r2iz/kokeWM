// SPDX-License-Identifier: GPL-3.0-or-later
using System.Security.Cryptography;
using System.Text;

namespace Koke.Policy.Host;

/// <summary>One file of a policy's source: its name in the source's directory, and its text.</summary>
public sealed record SourceFile(string Name, string Text);

/// <summary>
/// A policy's source: the C# files of one directory (and its subdirectories, but <c>bin</c>,
/// <c>obj</c> and hidden ones, which an IDE's build fills), and the hash that names it in the
/// markers and the compile cache (m3-plan 3.31): SHA-256 of the files' names and texts, in the
/// order of their names.
/// </summary>
public sealed class SourceSet
{
    /// <summary>The <paramref name="files"/> of a source in <paramref name="directory"/>.</summary>
    public SourceSet(string directory, IEnumerable<SourceFile> files)
    {
        Directory = directory;
        Files = [.. files.OrderBy(f => f.Name, StringComparer.Ordinal)];
        Hash = HashOf(Files);
    }

    /// <summary>The directory the files are in.</summary>
    public string Directory { get; }

    /// <summary>The files, in the order of their names.</summary>
    public IReadOnlyList<SourceFile> Files { get; }

    /// <summary>The source's hash, 64 lowercase hex digits.</summary>
    public string Hash { get; }

    /// <summary>Where <paramref name="file"/> is on disk.</summary>
    public string PathOf(SourceFile file) => Path.Combine(Directory, file.Name);

    /// <summary>The source in <paramref name="directory"/> as it is now (its <c>*.cs</c> files).</summary>
    /// <exception cref="IOException">The directory or a file cannot be read.</exception>
    /// <exception cref="UnauthorizedAccessException">The directory or a file cannot be read.</exception>
    public static SourceSet Read(string directory)
    {
        var options = new EnumerationOptions { RecurseSubdirectories = true, AttributesToSkip = FileAttributes.Hidden | FileAttributes.ReparsePoint };
        var files = System.IO.Directory.EnumerateFiles(directory, "*.cs", options)
            .Select(path => Path.GetRelativePath(directory, path))
            .Where(name => !name.Split(Path.DirectorySeparatorChar).SkipLast(1).Any(IsBuildDirectory))
            .Select(name => new SourceFile(name, File.ReadAllText(Path.Combine(directory, name))))
            .ToList();
        return new SourceSet(directory, files);
    }

    static bool IsBuildDirectory(string name) => name is "bin" or "obj" || name.StartsWith('.');

    static string HashOf(IReadOnlyList<SourceFile> files)
    {
        using var sha = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
        foreach (var file in files)
        {
            // Each name and text with its length, so that no two sources hash alike by where one file ends.
            foreach (var part in new[] { file.Name, file.Text })
            {
                var bytes = Encoding.UTF8.GetBytes(part);
                sha.AppendData(BitConverter.GetBytes((long)bytes.Length));
                sha.AppendData(bytes);
            }
        }
        return Convert.ToHexStringLower(sha.GetHashAndReset());
    }
}

/// <summary>A source compiled: the assembly a generation loads (with its PDB in it).</summary>
public sealed record PolicyImage(SourceSet Source, byte[] Assembly);

/// <summary>What building a source gave: its image, or the diagnostics why it did not compile.</summary>
public sealed record GenerationBuild(SourceSet Source, PolicyImage? Image, IReadOnlyList<string> Diagnostics);

/// <summary>
/// Where the host gets the generations of a source from (m3-plan 4.5): compiled, or from a cache
/// of earlier compilations. The host knows nothing of the compiler.
/// </summary>
public interface IGenerationSource
{
    /// <summary>The image of <paramref name="source"/> the cache holds, if it holds one; never compiles.</summary>
    PolicyImage? Cached(SourceSet source);

    /// <summary>
    /// Builds <paramref name="source"/>, off the caller's thread: from the cache, else compiled.
    /// Diagnostics are lines of <c>path(line,col): error CSxxxx: message</c>.
    /// </summary>
    Task<GenerationBuild> BuildAsync(SourceSet source, CancellationToken ct = default);

    /// <summary>
    /// As <see cref="BuildAsync"/>, but compiled whatever the cache holds; what it compiled to
    /// takes the place of what the cache held.
    /// </summary>
    Task<GenerationBuild> RebuildAsync(SourceSet source, CancellationToken ct = default);

    /// <summary>
    /// Warms the compiler up with <paramref name="source"/>, off the caller's thread, when nothing
    /// was compiled yet (a cache that held everything): the next compilation, at the first save,
    /// is then a warm one (X4). Caches and offers nothing.
    /// </summary>
    Task WarmUpAsync(SourceSet source, CancellationToken ct = default);
}
