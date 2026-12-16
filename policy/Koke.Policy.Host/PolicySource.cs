// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Policy.Host;

/// <summary>
/// Watches a policy's source directory (m3-plan 4.5, H5) and says that it may have changed once
/// its writes have been quiet for the debounce: a save of an editor is a burst of writes and
/// renames. The files of an IDE's build (<c>bin</c>, <c>obj</c>, hidden directories) and an
/// editor's own (hidden, or not C#) are no change, as <see cref="SourceSet"/> does not read them;
/// a directory that appears or any entry that goes away is one (it may hold C# files).
/// The directory's name is watched in its parent too, so that a directory made again in its place
/// (a rename, a removal and a mkdir) and a link to the directory pointed elsewhere (a dotfiles
/// checkout) are watched where they are now (the hole of M2's Codex review B5-09); a directory
/// not made yet is watched from its parent. A parent that goes away ends the watch. Whoever hears
/// of a change reads the source again: a change that changed nothing is cheap.
/// </summary>
sealed class PolicySource(string directory, Action changed, TimeSpan? debounce = null) : IDisposable
{
    /// <summary>How long the writes of a save must be quiet before it is said.</summary>
    public static readonly TimeSpan Debounce = TimeSpan.FromMilliseconds(200);

    readonly string _directory = Path.TrimEndingDirectorySeparator(Path.GetFullPath(directory));
    readonly TimeSpan _debounce = debounce ?? Debounce;
    readonly Lock _lock = new();
    FileSystemWatcher? _parent;
    FileSystemWatcher? _inner;
    Timer? _quiet;
    bool _disposed;

    /// <summary>Starts watching; a parent directory that is not there is not watched.</summary>
    public void Start()
    {
        lock (_lock)
        {
            if (_disposed || _parent is not null) return;
            _quiet = new Timer(_ => Said());
            var parent = Path.GetDirectoryName(_directory);
            if (parent is null || !Directory.Exists(parent)) return;
            var watcher = new FileSystemWatcher(parent)
            {
                IncludeSubdirectories = false,
                NotifyFilter = NotifyFilters.FileName | NotifyFilters.DirectoryName,
            };
            watcher.Created += (_, e) => OnParent(e.Name);
            watcher.Deleted += (_, e) => OnParent(e.Name);
            watcher.Changed += (_, e) => OnParent(e.Name);
            watcher.Renamed += (_, e) =>
            {
                OnParent(e.OldName);
                OnParent(e.Name);
            };
            watcher.Error += (_, _) => Rearm();
            watcher.EnableRaisingEvents = true;
            _parent = watcher;
            ArmInner();
        }
    }

    public void Dispose()
    {
        lock (_lock)
        {
            _disposed = true;
            _parent?.Dispose();
            _parent = null;
            _inner?.Dispose();
            _inner = null;
            _quiet?.Dispose();
            _quiet = null;
        }
    }

    // An entry of the parent changed: one of the directory's name is the directory replaced, made,
    // removed or a link to it pointed elsewhere.
    void OnParent(string? name)
    {
        if (name != Path.GetFileName(_directory)) return;
        Rearm();
    }

    // Watches the directory as it is now, and says the change.
    void Rearm()
    {
        lock (_lock)
        {
            if (_disposed) return;
            ArmInner();
            Poke();
        }
    }

    // Watches the directory (where a link to it points now), if it is there. Under the lock.
    void ArmInner()
    {
        _inner?.Dispose();
        _inner = null;
        if (!Directory.Exists(_directory)) return;
        try
        {
            var watcher = new FileSystemWatcher(_directory)
            {
                IncludeSubdirectories = true,
                NotifyFilter = NotifyFilters.FileName | NotifyFilters.DirectoryName | NotifyFilters.LastWrite | NotifyFilters.Size,
            };
            watcher.Created += (_, e) => OnInner(Appeared(e.FullPath));
            watcher.Deleted += (_, e) => OnInner(Vanished(e.FullPath));
            watcher.Changed += (_, e) => OnInner(Written(e.FullPath));
            watcher.Renamed += (_, e) => OnInner(Vanished(e.OldFullPath) || Appeared(e.FullPath));
            watcher.Error += (_, _) => Rearm();
            watcher.EnableRaisingEvents = true;
            _inner = watcher;
        }
        catch (Exception e) when (e is IOException or ArgumentException or UnauthorizedAccessException)
        {
            // Gone again meanwhile: the parent's watch says when it is back.
        }
    }

    void OnInner(bool mayChangeTheSource)
    {
        if (!mayChangeTheSource) return;
        lock (_lock)
        {
            if (!_disposed) Poke();
        }
    }

    // An entry that appeared (made, or renamed or moved in): a C# file, or a directory, whatever
    // its name (`Rules.v2`): inotify says nothing of the files of a directory moved in whole.
    bool Appeared(string path) => InSourceTree(path) && (IsCSharp(path) || Directory.Exists(path));

    // An entry that went away (removed, or renamed or moved out) is no longer there to tell a
    // file from a directory: any of the tree's may have held C# files.
    bool Vanished(string path) => InSourceTree(path);

    // A write: only to a C# file.
    bool Written(string path) => InSourceTree(path) && IsCSharp(path);

    static bool IsCSharp(string path) => path.EndsWith(".cs", StringComparison.Ordinal);

    // Whether `path`, under the watched directory, is in the part of it that SourceSet reads:
    // outside the directories an IDE's build fills and the hidden ones.
    bool InSourceTree(string path)
    {
        var watched = _inner?.Path ?? _directory;
        var parts = Path.GetRelativePath(watched, path).Split(Path.DirectorySeparatorChar);
        return !parts.Any(part => part.StartsWith('.') || part is "bin" or "obj");
    }

    // Under the lock: the change is said once the writes have been quiet for the debounce.
    void Poke() => _quiet?.Change(_debounce, Timeout.InfiniteTimeSpan);

    void Said()
    {
        lock (_lock)
        {
            if (_disposed) return;
        }
        changed();
    }
}
