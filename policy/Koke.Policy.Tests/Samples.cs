// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;

namespace Koke.Policy.Tests;

/// <summary>A directory of the tests' own under the temporary directory (the gates' TMPDIR), removed when disposed.</summary>
sealed class TempDir : IDisposable
{
    public string Path { get; } = Directory.CreateTempSubdirectory("koke-policy-tests-").FullName;

    public string Sub(string name) => System.IO.Path.Combine(Path, name);

    public void Dispose()
    {
        try
        {
            Directory.Delete(Path, recursive: true);
        }
        catch (IOException)
        {
        }
    }
}

/// <summary>The sample policy sources (<c>Samples/</c>, copied beside the tests and not compiled into them).</summary>
static class Samples
{
    /// <summary>The text of sample <paramref name="name"/>.</summary>
    public static string Text(string name) => File.ReadAllText(System.IO.Path.Combine(AppContext.BaseDirectory, "Samples", name + ".cs"));

    /// <summary>Sample <paramref name="name"/> (a path under <c>Samples/</c> without .cs) as the source of a policy, alone in a directory of <paramref name="dir"/>.</summary>
    public static SourceSet Source(TempDir dir, string name)
    {
        var file = System.IO.Path.GetFileName(name);
        var path = dir.Sub($"source-{file}");
        Directory.CreateDirectory(path);
        File.WriteAllText(System.IO.Path.Combine(path, file + ".cs"), Text(name));
        return SourceSet.Read(path);
    }
}
