// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;

namespace Koke.Policy.Tests;

/// <summary>
/// The watch on a policy's source (m3-plan 4.5, H5): a save is said once its writes have been
/// quiet for the debounce; an IDE's build and an editor's files are no change; a directory made
/// again in its place, and a link to the directory pointed elsewhere, are watched there (the
/// hole M2's Codex review found in the configuration's watch, B5-09).
/// </summary>
public class PolicySourceTests
{
    static readonly TimeSpan Debounce = TimeSpan.FromMilliseconds(100);
    static readonly TimeSpan Patience = TimeSpan.FromSeconds(10);

    /// <summary>The changes a watch said, counted.</summary>
    sealed class Changes
    {
        int _count;
        readonly SemaphoreSlim _said = new(0);

        public void Said()
        {
            Interlocked.Increment(ref _count);
            _said.Release();
        }

        public int Count => Volatile.Read(ref _count);

        /// <summary>Waits for the next change; false when none came within the patience.</summary>
        public bool Next() => _said.Wait(Patience);

        /// <summary>Whether no change comes within a few debounces.</summary>
        public bool NoneFor() => !_said.Wait(Debounce * 5);
    }

    static (PolicySource, Changes) Watch(string directory)
    {
        var changes = new Changes();
        var source = new PolicySource(directory, changes.Said, Debounce);
        source.Start();
        return (source, changes);
    }

    [Fact]
    public void ASaveIsSaidOnceItsWritesAreQuiet()
    {
        using var dir = new TempDir();
        var source = dir.Sub("policy");
        Directory.CreateDirectory(source);
        var (watch, changes) = Watch(source);
        using (watch)
        {
            File.WriteAllText(Path.Combine(source, "Policy.cs"), "// one");
            File.WriteAllText(Path.Combine(source, "Policy.cs"), "// two");
            Assert.True(changes.Next());
            Assert.True(changes.NoneFor());
            Assert.Equal(1, changes.Count);

            Directory.CreateDirectory(Path.Combine(source, "Rules"));
            File.WriteAllText(Path.Combine(source, "Rules", "Mine.cs"), "// three");
            Assert.True(changes.Next(), "a file of a subdirectory");
        }
    }

    /// <summary>An editor's temporary files and an IDE's build (bin, obj, hidden directories) are no change.</summary>
    [Fact]
    public void AnIdesBuildAndAnEditorsFilesAreNoChange()
    {
        using var dir = new TempDir();
        var source = dir.Sub("policy");
        Directory.CreateDirectory(source);
        var (watch, changes) = Watch(source);
        using (watch)
        {
            foreach (var sub in new[] { "bin", "obj", ".vs" })
            {
                Directory.CreateDirectory(Path.Combine(source, sub));
                File.WriteAllText(Path.Combine(source, sub, "Generated.cs"), "// built");
            }
            File.WriteAllText(Path.Combine(source, ".Policy.cs.swp"), "swap");
            File.WriteAllText(Path.Combine(source, "Policy.cs~"), "backup");
            File.WriteAllText(Path.Combine(source, "notes.txt"), "notes");
            Assert.True(changes.NoneFor());
        }
    }

    /// <summary>
    /// CP-M3-1b's E3-04: a subdirectory whose name has a dot in it (<c>Rules.v2</c>), moved in,
    /// renamed and moved out whole, is a change: its C# files are the source's, and inotify says
    /// nothing of them, only of the directory.
    /// </summary>
    [Fact]
    public void ADottedSubdirectoryMovedInRenamedOrMovedOutIsAChange()
    {
        using var dir = new TempDir();
        var source = dir.Sub("policy");
        Directory.CreateDirectory(source);
        var outside = dir.Sub("Rules.v2");
        Directory.CreateDirectory(outside);
        File.WriteAllText(Path.Combine(outside, "Mine.cs"), "// mine");
        var (watch, changes) = Watch(source);
        using (watch)
        {
            Directory.Move(outside, Path.Combine(source, "Rules.v2"));
            Assert.True(changes.Next(), "moved in");
            Assert.True(changes.NoneFor());
            Directory.Move(Path.Combine(source, "Rules.v2"), Path.Combine(source, "Rules.v3"));
            Assert.True(changes.Next(), "renamed");
            Assert.True(changes.NoneFor());
            Directory.Move(Path.Combine(source, "Rules.v3"), dir.Sub("gone.v3"));
            Assert.True(changes.Next(), "moved out");
        }
    }

    /// <summary>The directory renamed away and another made in its place: the new one is watched.</summary>
    [Fact]
    public void ADirectoryMadeAgainInItsPlaceIsWatched()
    {
        using var dir = new TempDir();
        var source = dir.Sub("policy");
        Directory.CreateDirectory(source);
        var (watch, changes) = Watch(source);
        using (watch)
        {
            Directory.Move(source, dir.Sub("policy.old"));
            var made = dir.Sub("policy.new");
            Directory.CreateDirectory(made);
            File.WriteAllText(Path.Combine(made, "Policy.cs"), "// new");
            Directory.Move(made, source);
            Assert.True(changes.Next(), "the replacement");
            Assert.True(changes.NoneFor());

            File.WriteAllText(Path.Combine(source, "Policy.cs"), "// saved");
            Assert.True(changes.Next(), "a save in the new directory");
            File.WriteAllText(Path.Combine(dir.Sub("policy.old"), "Old.cs"), "// old");
            Assert.True(changes.NoneFor(), "the old directory is not watched");
        }
    }

    [Fact]
    public void ARemovedDirectoryMadeAgainIsWatched()
    {
        using var dir = new TempDir();
        var source = dir.Sub("policy");
        Directory.CreateDirectory(source);
        File.WriteAllText(Path.Combine(source, "Policy.cs"), "// first");
        var (watch, changes) = Watch(source);
        using (watch)
        {
            Directory.Delete(source, recursive: true);
            Assert.True(changes.Next(), "the removal");
            Directory.CreateDirectory(source);
            Assert.True(changes.Next(), "the directory made again");
            Assert.True(changes.NoneFor());
            File.WriteAllText(Path.Combine(source, "Policy.cs"), "// again");
            Assert.True(changes.Next(), "a save in the directory made again");
        }
    }

    /// <summary>The source's directory is a link (a dotfiles checkout), pointed elsewhere: it is watched where it points.</summary>
    [Fact]
    public void ALinkedDirectoryPointedElsewhereIsFollowedThere()
    {
        using var dir = new TempDir();
        var first = dir.Sub("first");
        var second = dir.Sub("second");
        Directory.CreateDirectory(first);
        Directory.CreateDirectory(second);
        var source = dir.Sub("policy");
        Directory.CreateSymbolicLink(source, first);
        var (watch, changes) = Watch(source);
        using (watch)
        {
            File.WriteAllText(Path.Combine(first, "Policy.cs"), "// first");
            Assert.True(changes.Next(), "a save where the link points");

            // As `ln -sfn` does: a new link renamed over the old one.
            var link = dir.Sub("policy.tmp");
            Directory.CreateSymbolicLink(link, second);
            TestNative.Rename(link, source);
            Assert.True(changes.Next(), "the link pointed elsewhere");
            Assert.True(changes.NoneFor());

            File.WriteAllText(Path.Combine(second, "Policy.cs"), "// second");
            Assert.True(changes.Next(), "a save where the link points now");
            File.WriteAllText(Path.Combine(first, "Policy.cs"), "// not any more");
            Assert.True(changes.NoneFor(), "where it pointed before is not watched");
        }
    }

    /// <summary>A source whose directory is not there yet is watched from its parent: made, it is a change.</summary>
    [Fact]
    public void ADirectoryMadeLaterIsWatched()
    {
        using var dir = new TempDir();
        var source = dir.Sub("policy");
        var (watch, changes) = Watch(source);
        using (watch)
        {
            Directory.CreateDirectory(source);
            Assert.True(changes.Next());
            Assert.True(changes.NoneFor());
            File.WriteAllText(Path.Combine(source, "Policy.cs"), "// made");
            Assert.True(changes.Next());
        }
    }
}
