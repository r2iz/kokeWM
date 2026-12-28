// SPDX-License-Identifier: GPL-3.0-or-later
using System.Threading.Channels;

namespace Koke.Policy.Host;

/// <summary>
/// The generations of a host's source, offered to its session as they are built (m3-plan 3.29,
/// 3.31, H5). At the start: the last good source's, at once when the cache holds it, else compiled
/// again from its copy (the cache's key changed with a package update, say: A10); then the source
/// as it is now, built (compiled when the cache does not hold it), unless it is the last good one
/// or was put aside. A host that watches its source then warms the compiler up (one compilation
/// the cache holds no result of, when the start compiled nothing: the first compilation of a
/// process is the slow one, X4), and builds the source again at each save that changed it.
/// Nothing waits for them: the session answers with the policy that runs meanwhile. A source that
/// does not compile, or was put aside, is logged and reported, while the policy that runs goes on.
/// Every compile is marked (<see cref="PolicyMarkers.BeginCompile"/>, the warm-up's too): a host
/// that dies compiling a source that has not been a good generation (Roslyn's own crash, say)
/// counts the end against it, which is put aside at the marker rule's limit and then not
/// compiled again until it changes, while the last good one runs on; a death compiling the last
/// good one counts against nothing (CX3-8). At the start, the crash counts of sources other than
/// the last good one and the source as it is now are dropped (J-5859). The warm-up waits for the
/// generation that runs to prove itself as a trial does (<paramref name="runningProven"/>, the
/// session's <see cref="GenerationalPolicy.RunningProven"/>: ten seconds and an answered request):
/// a death meanwhile, with nothing compiling, counts against the generation that runs (the last
/// good one too, put aside at the third), as before the warm-up's compile was marked (J-5966). A
/// save before that is built at once, and no warm-up follows (its build warmed the compiler).
/// With <paramref name="retry"/> (the user restarted the policy: issue #65), the source as it is at
/// the start is compiled whatever the cache holds, and offered even if it was put aside. It stays
/// put aside until it passes its trial, so only another restart of the user's tries it again if it
/// fails, or if the host ends first.
/// </summary>
sealed class GenerationFeed(IGenerationSource generations, PolicyMarkers markers, string sourceDirectory, TextWriter log, string name, IPolicyReport? report = null, Task? runningProven = null, bool retry = false)
{
    // The hash of the source as it was last read, so that a save that changed nothing builds nothing.
    string? _seen;
    // What the warm-up compiles: the source as it was at the start, else the last good one.
    SourceSet? _warm;
    readonly Task? _runningProven = runningProven;

    /// <summary>Builds and offers the generations to start with; logs what fails, and never throws.</summary>
    public async Task RunAsync(Action<PolicyImage> offer, CancellationToken ct)
    {
        try
        {
            // The restart is for the source as it is now, not for a save made while the last good one compiles.
            var asked = retry ? Read()?.Hash : null;
            var lastGood = markers.LastGoodSource();
            if (lastGood is not null)
            {
                if (generations.Cached(lastGood) is { } cached) offer(cached);
                else await BuildAsync(lastGood, offer, ct, generations.BuildAsync);
            }
            var current = Read();
            _seen = current?.Hash;
            if (current is not null) markers.KeepCrashesOf([.. new[] { current.Hash, markers.State.LastGood }.OfType<string>()]);
            _warm = current is not null && !markers.State.Quarantined.Contains(current.Hash) ? current : lastGood;
            if (current is not null && current.Hash != lastGood?.Hash)
            {
                if (current.Hash == asked && current.Hash != markers.State.LastGood)
                {
                    log.WriteLine($"{name}: the policy was restarted; building its source as it is now ({current.Hash[..12]}) again");
                    await BuildAsync(current, offer, ct, generations.RebuildAsync);
                }
                else if (Usable(current))
                {
                    await BuildAsync(current, offer, ct, generations.BuildAsync);
                }
            }
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
        }
        catch (Exception e)
        {
            log.WriteLine($"{name}: building the policy failed: {e}");
        }
    }

    /// <summary>
    /// As <see cref="RunAsync"/>, then warms the compiler up and builds the source again each time
    /// a save changed it (<see cref="PolicySource"/>, quiet for <paramref name="debounce"/>), until
    /// <paramref name="ct"/> is cancelled. Logs what fails, and never throws.
    /// </summary>
    public async Task WatchAsync(Action<PolicyImage> offer, CancellationToken ct, TimeSpan? debounce = null)
    {
        var saves = Channel.CreateBounded<bool>(new BoundedChannelOptions(1) { FullMode = BoundedChannelFullMode.DropWrite });
        // Watched before it is read: a save in between is built too.
        using var source = new PolicySource(sourceDirectory, () => saves.Writer.TryWrite(true), debounce);
        source.Start();
        await RunAsync(offer, ct);
        try
        {
            if (_warm is { } warm)
            {
                // J-5966: the generation that runs proves itself first, nothing compiling; a save
                // meanwhile is built at once instead (its build warms the compiler).
                var proven = _runningProven ?? Task.CompletedTask;
                var saved = saves.Reader.WaitToReadAsync(ct).AsTask();
                await Task.WhenAny(proven, saved);
                if (proven.IsCompleted && (_runningProven is null || !saved.IsCompleted))
                    await OnTrial(warm, () => generations.WarmUpAsync(warm, ct));
            }
            while (await saves.Reader.WaitToReadAsync(ct))
            {
                saves.Reader.TryRead(out _);
                await RebuildAsync(offer, ct);
            }
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
        }
        catch (Exception e)
        {
            log.WriteLine($"{name}: watching the policy's source failed, saves are not built any more: {e}");
        }
    }

    // The source after a save: built and offered, unless it is as it was, or was put aside.
    async Task RebuildAsync(Action<PolicyImage> offer, CancellationToken ct)
    {
        var current = Read();
        if (current is null || current.Hash == _seen) return;
        _seen = current.Hash;
        if (!Usable(current)) return;
        log.WriteLine($"{name}: the policy's source changed ({current.Hash[..12]}); building it");
        await BuildAsync(current, offer, ct, generations.BuildAsync);
    }

    // The source as it is now, unless it cannot be read or holds no file (said).
    SourceSet? Read()
    {
        SourceSet current;
        try
        {
            current = SourceSet.Read(sourceDirectory);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            log.WriteLine($"{name}: the policy's source in {sourceDirectory} cannot be read: {e.Message}");
            return null;
        }
        if (current.Files.Count == 0)
        {
            log.WriteLine($"{name}: {sourceDirectory} holds no policy source (*.cs)");
            return null;
        }
        return current;
    }

    // Whether `source` may be built: not put aside after it failed (said, and reported), but for
    // one on trial again (the user's restart), which a save may come back to as to any on trial.
    bool Usable(SourceSet source)
    {
        var state = markers.State;
        if (!state.Quarantined.Contains(source.Hash) || state.Pending == source.Hash) return true;
        const string PutAside = "was put aside after it failed; save a change, or restart the policy (kokectl policy restart), to try it again";
        log.WriteLine($"{name}: the policy's source as it is now ({source.Hash[..12]}) {PutAside}");
        report?.Failed(source.Hash, PutAside, []);
        return false;
    }

    async Task BuildAsync(SourceSet source, Action<PolicyImage> offer, CancellationToken ct, Func<SourceSet, CancellationToken, Task<GenerationBuild>> build)
    {
        var built = await OnTrial(source, () => build(source, ct));
        if (built.Image is { } image)
        {
            offer(image);
            return;
        }
        log.WriteLine($"{name}: the policy in {source.Directory} does not compile; the one that runs goes on:");
        foreach (var diagnostic in built.Diagnostics) log.WriteLine(diagnostic);
        report?.Failed(source.Hash, "does not compile", built.Diagnostics);
    }

    // Runs `compile` of `source` with its compile marked.
    async Task<T> OnTrial<T>(SourceSet source, Func<Task<T>> compile)
    {
        markers.BeginCompile(source.Hash);
        try
        {
            return await compile();
        }
        finally
        {
            markers.EndCompile(source.Hash);
        }
    }

    Task OnTrial(SourceSet source, Func<Task> compile) => OnTrial(source, async () =>
    {
        await compile();
        return true;
    });
}
