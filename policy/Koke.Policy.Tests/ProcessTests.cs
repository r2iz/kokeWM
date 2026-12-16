// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using Koke.Policy.Host;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>The hosts' executables, started the way kokeWM starts them.</summary>
[Collection(InheritedDescriptors.Name)]
public class ProcessTests
{
    static readonly TimeSpan Patience = TimeSpan.FromSeconds(20);

    const int O_CLOEXEC = 0x80000;

    // The open flags of `fd` in process `pid`, from /proc (fdinfo prints them in octal).
    static int OpenFlags(int pid, int fd) =>
        Convert.ToInt32(File.ReadLines($"/proc/{pid}/fdinfo/{fd}").First(l => l.StartsWith("flags:"))["flags:".Length..].Trim(), 8);

    [Fact]
    public async Task TheDefaultPolicyServesAnInheritedSocketAndExitsWhenKokeWmCloses()
    {
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        var start = new ProcessStartInfo(Path.Combine(AppContext.BaseDirectory, "Koke.Policy.Default"))
        {
            UseShellExecute = false,
            RedirectStandardError = true,
        };
        start.Environment[PolicyHost.SocketVariable] = theirs.ToString();
        using var host = Process.Start(start)!;
        TestNative.Close(theirs);
        try
        {
            Assert.Equal("koke-policy-default", (await kokewm.ReceiveAsync())?.Hello?.HostName);
            Assert.NotEqual(0, OpenFlags(host.Id, theirs) & O_CLOEXEC);

            await WelcomeAsync(kokewm);
            Assert.Contains("Alt+Tab", await NextBindingsAsync(kokewm));
            await kokewm.SendAsync(new ToPolicy { Ping = new Ping { Nonce = 5 } });
            Assert.Equal(5UL, (await kokewm.ReceiveAsync())?.Pong?.Nonce);
            await kokewm.SendAsync(new ToPolicy
            {
                Request = new Request { Seq = 1, BudgetMs = 100, Manage = new Manage { Id = new PolicyWindowId { Index = 1 } } },
            });
            Assert.Equal(1UL, (await kokewm.ReceiveAsync())?.Answer?.Seq);
            kokewm.Close();

            using var exited = new CancellationTokenSource(Patience);
            await host.WaitForExitAsync(exited.Token);
            Assert.Equal(0, host.ExitCode);
            Assert.Equal("", await host.StandardError.ReadToEndAsync());
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    // `program` (beside the tests) started as kokeWM starts a host, its socket's end in `theirs`.
    static Process Start(string program, int theirs, IReadOnlyDictionary<string, string>? environment = null)
    {
        var start = new ProcessStartInfo(Path.Combine(AppContext.BaseDirectory, program))
        {
            UseShellExecute = false,
            RedirectStandardError = true,
        };
        start.Environment[PolicyHost.SocketVariable] = theirs.ToString();
        foreach (var (name, value) in environment ?? new Dictionary<string, string>()) start.Environment[name] = value;
        var host = Process.Start(start)!;
        TestNative.Close(theirs);
        return host;
    }

    // The next commands message that declares bindings, and their keys.
    // Welcomes the host in the second stage, the lowest it speaks (k = 2), with the whole world
    // that stage sends right after the Welcome.
    static async Task WelcomeAsync(KokeWmEnd kokewm)
    {
        await kokewm.SendAsync(new ToPolicy { Welcome = new Welcome { ProtocolVersion = 2 } });
        await kokewm.SendAsync(new ToPolicy { FullState = new World { Serial = 1, KeyboardOwnerKind = OwnerKind.None } });
    }

    // The key bindings of the next generation's opening (from stage 2 a ResetDeclarations and its
    // declarations in one batch): none when it binds no key.
    static async Task<List<string>> NextBindingsAsync(KokeWmEnd kokewm)
    {
        while (true)
        {
            var message = await kokewm.ReceiveAsync() ?? throw new InvalidOperationException("the host closed the connection");
            if (message.Commands?.Commands_ is not { Count: > 0 } commands || commands[0].KindCase != Command.KindOneofCase.ResetDeclarations)
                continue;
            var declared = commands.FirstOrDefault(c => c.KindCase == Command.KindOneofCase.SetBindings);
            return declared is null ? [] : [.. declared.SetBindings.Bindings.Select(b => b.Spec)];
        }
    }

    static async Task EndAsync(Process host, KokeWmEnd kokewm)
    {
        kokewm.Close();
        using var exited = new CancellationTokenSource(Patience);
        await host.WaitForExitAsync(exited.Token);
        Assert.Equal(0, host.ExitCode);
    }

    /// <summary>Without the places kokeWM passes, the launcher serves the built-in default policy and says so once (m3-plan 3.32).</summary>
    [Fact]
    public async Task TheLauncherWithoutItsPlacesServesTheBuiltInPolicy()
    {
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = Start("Koke.Policy.Launcher", theirs);
        try
        {
            Assert.Equal("koke-policy", (await kokewm.ReceiveAsync())?.Hello?.HostName);
            await WelcomeAsync(kokewm);
            Assert.Contains("Alt+Tab", await NextBindingsAsync(kokewm));
            await EndAsync(host, kokewm);
            var said = (await host.StandardError.ReadToEndAsync()).Split('\n', StringSplitOptions.RemoveEmptyEntries);
            Assert.Contains("are not all set", Assert.Single(said));
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    // The launcher started with a policy's source, its state and its cache in `dir` (and the
    // `more` variables the source reads).
    static Process StartLauncher(TempDir dir, SourceSet source, int theirs, IReadOnlyDictionary<string, string>? more = null) =>
        Start("Koke.Policy.Launcher", theirs, new Dictionary<string, string>(more ?? new Dictionary<string, string>())
        {
            ["KOKE_POLICY_SOURCE"] = source.Directory,
            ["KOKE_POLICY_STATE"] = dir.Sub("state"),
            ["KOKE_POLICY_CACHE"] = dir.Sub("cache"),
        });

    /// <summary>
    /// H4, A16 at a logout: SIGTERM between two calls (the session's end takes the host with it)
    /// ends the run well, and the source on trial is tried again at the next start, not put aside.
    /// </summary>
    [Fact]
    public async Task ASigtermBetweenCallsEndsTheRunWell()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartLauncher(dir, source, theirs);
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            var declared = await NextBindingsAsync(kokewm);
            if (declared.Contains("Alt+Tab")) declared = await NextBindingsAsync(kokewm);
            Assert.Equal(["Mod+1", "Mod+2"], declared);
            Assert.Equal(source.Hash, MarkerFile.Read(dir.Sub("state")).Running);

            TestNative.Signal(host.Id, TestNative.SIGTERM);
            using var exited = new CancellationTokenSource(Patience);
            await host.WaitForExitAsync(exited.Token);
            Assert.Null(MarkerFile.Read(dir.Sub("state")).Running);
            Assert.Equal(source.Hash, MarkerFile.Read(dir.Sub("state")).Pending);
            Assert.DoesNotContain(source.Hash, PolicyMarkers.Open(dir.Sub("state")).State.Quarantined);
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    // The markers in `dir` as a run that made `source` the last good one and ended well left them.
    static void PromotedBefore(TempDir dir, SourceSet source)
    {
        var markers = PolicyMarkers.Open(dir.Sub("state"));
        markers.Promote(source);
        markers.EndWell();
    }

    // Brings the launcher to where `source`'s generation runs (it binds Mod+1 and Mod+2), between
    // two calls.
    static async Task RunsAsync(KokeWmEnd kokewm, TempDir dir, SourceSet source)
    {
        Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
        await WelcomeAsync(kokewm);
        var declared = await NextBindingsAsync(kokewm);
        if (declared.Contains("Alt+Tab")) declared = await NextBindingsAsync(kokewm);
        Assert.Equal(["Mod+1", "Mod+2"], declared);
        Assert.Equal(source.Hash, MarkerFile.Read(dir.Sub("state")).Running);
    }

    // Sends `signals` back to back to `host` through `held`, its pidfd. The host must not have
    // been handed them ignored or blocked (a runner under nohup, say): it would then not take
    // them as kokeWM's do.
    static void SendSignals(Process host, TestNative.PidFd held, int[] signals)
    {
        foreach (var signal in signals)
            Assert.False(TestNative.IgnoresOrBlocks(host.Id, signal),
                $"the tests' runner hands signal {signal} down ignored or blocked; run them with it at its default (env --default-signal)");
        held.Signal(signals);
    }

    // Ends `host` through `held`, its pidfd, if it still runs, and waits for it: it writes nothing
    // in the test's directory after the test.
    static async Task KillAsync(Process host, TestNative.PidFd held)
    {
        if (host.HasExited) return;
        held.Kill();
        using var exited = new CancellationTokenSource(Patience);
        await host.WaitForExitAsync(exited.Token);
    }

    // One session of the launcher with `source`, which a logout ends: once the source's
    // generation runs, between two calls, the host gets `signals` back to back, and one of them
    // ends it, as kokeWM sees (CX5's reader, I2).
    static async Task LogOutAsync(TempDir dir, SourceSet source, int[] signals)
    {
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartLauncher(dir, source, theirs);
        using var held = TestNative.OpenPidFd(host);
        try
        {
            await RunsAsync(kokewm, dir, source);
            SendSignals(host, held, signals);
            using var exited = new CancellationTokenSource(Patience);
            await host.WaitForExitAsync(exited.Token);
            Assert.Contains(host.ExitCode, signals.Select(signal => 128 + signal));
        }
        finally
        {
            await KillAsync(host, held);
        }
    }

    /// <summary>
    /// H4, A16 at a logout (daily-use fix 5): SIGHUP between two calls (the logout's hangup)
    /// ends the run well as SIGTERM does, and the source on trial is tried again at the next
    /// start, not put aside.
    /// </summary>
    [Fact]
    public async Task ASighupBetweenCallsEndsTheRunWell()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        await LogOutAsync(dir, source, [TestNative.SIGHUP]);
        Assert.Null(MarkerFile.Read(dir.Sub("state")).Running);
        Assert.Equal(source.Hash, MarkerFile.Read(dir.Sub("state")).Pending);
        Assert.DoesNotContain(source.Hash, PolicyMarkers.Open(dir.Sub("state")).State.Quarantined);
    }

    /// <summary>
    /// A16 at a logout (daily-use fix 5): SIGHUP alone, and the pair a logout sends (SIGTERM and
    /// SIGHUP sent back to back, in either order), between two calls of the last good one end its
    /// run well: the next start counts no end against it, and it stays the last good one. The
    /// pairs are smoke tests of the order the signals are sent in, not of the order their
    /// handlers run in, which the test does not choose: the kernel hands two pending signals over
    /// lowest first, and .NET runs SIGTERM's handler on a thread of its own, SIGHUP's on the pool
    /// (CX5 M2).
    /// </summary>
    [Theory]
    [InlineData(new[] { TestNative.SIGHUP })]
    [InlineData(new[] { TestNative.SIGHUP, TestNative.SIGTERM })]
    [InlineData(new[] { TestNative.SIGTERM, TestNative.SIGHUP })]
    public async Task ALogoutBetweenCallsOfTheLastGoodEndsItsRunWell(int[] signals)
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        PromotedBefore(dir, source);
        await LogOutAsync(dir, source, signals);
        Assert.Null(MarkerFile.Read(dir.Sub("state")).Running);
        var next = PolicyMarkers.Open(dir.Sub("state")).State;
        Assert.Equal(source.Hash, next.LastGood);
        Assert.False(next.Crashes.ContainsKey(source.Hash), $"the next start counted {next.Crashes.GetValueOrDefault(source.Hash)} bad ends");
    }

    /// <summary>
    /// A16 (daily-use fix 5): as many logouts in a row as would put a source aside leave the last
    /// good one where it was. Each sends SIGHUP alone, whose default action ended the host before
    /// any handler ran (CX5 M2: what a pair would add is the order's smoke test above).
    /// </summary>
    [Fact]
    public async Task LogoutsInARowDoNotPutTheLastGoodAside()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        PromotedBefore(dir, source);
        for (int logout = 0; logout < MarkerRules.CrashesToQuarantine; logout++)
            await LogOutAsync(dir, source, [TestNative.SIGHUP]);
        var state = PolicyMarkers.Open(dir.Sub("state")).State;
        Assert.DoesNotContain(source.Hash, state.Quarantined);
        Assert.Equal(source.Hash, state.LastGood);
        Assert.Empty(state.Crashes);
    }

    // The running marker in `dir` once it is no longer `hash`, or after `wait` if it stays.
    static async Task<string?> RunningAfterAsync(TempDir dir, string hash, TimeSpan wait)
    {
        var since = Stopwatch.StartNew();
        while (true)
        {
            var running = MarkerFile.Read(dir.Sub("state")).Running;
            if (running != hash || since.Elapsed >= wait) return running;
            await Task.Delay(20);
        }
    }

    /// <summary>
    /// CX5 M1: a SIGHUP the policy cancels (with a handler of its own, which .NET runs before the
    /// host's, registered earlier) does not end the host, so it ends no run either: the markers
    /// still say what runs, and a crash after it still counts at the next start.
    /// </summary>
    [Fact]
    public async Task ASighupThePolicyCancelsEndsNoRun()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "CancelsHangups");
        var hungUp = dir.Sub("hung-up");
        PromotedBefore(dir, source);
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartLauncher(dir, source, theirs, new Dictionary<string, string> { ["KOKE_TEST_HUNG_UP"] = hungUp });
        using var held = TestNative.OpenPidFd(host);
        try
        {
            await RunsAsync(kokewm, dir, source);
            SendSignals(host, held, [TestNative.SIGHUP]);
            // The policy's handler says it ran; the host's runs next on the same thread, and one
            // that ends the run clears the marker within milliseconds (CX5R).
            using (var seen = new CancellationTokenSource(Patience))
                while (!File.Exists(hungUp)) await Task.Delay(10, seen.Token);
            Assert.Equal(source.Hash, await RunningAfterAsync(dir, source.Hash, TimeSpan.FromSeconds(2)));
            Assert.False(host.HasExited);
            await kokewm.SendAsync(new ToPolicy { Ping = new Ping { Nonce = 7 } });
            FromPolicy? reply;
            do reply = await kokewm.ReceiveAsync(); while (reply is { Pong: null });
            Assert.Equal(7UL, reply?.Pong?.Nonce);

            held.Kill();
            using var exited = new CancellationTokenSource(Patience);
            await host.WaitForExitAsync(exited.Token);
            Assert.Equal(source.Hash, MarkerFile.Read(dir.Sub("state")).Running);
            Assert.Equal(1, PolicyMarkers.Open(dir.Sub("state")).State.Crashes.GetValueOrDefault(source.Hash));
        }
        finally
        {
            await KillAsync(host, held);
        }
    }

    /// <summary>
    /// H4, A16 (CX5 M3): SIGHUP during a call of the source (its entry, which says it runs and
    /// never returns) leaves the markers as they were, so that the next start judges the
    /// generation: the source on trial is put aside. The signal ends the host, before the
    /// watchdog would (a second for a start).
    /// </summary>
    [Fact]
    public async Task ASighupDuringACallLeavesTheRunToTheNextStart()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "SaysItHangsAsItStarts");
        var inCall = dir.Sub("in-call");
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartLauncher(dir, source, theirs, new Dictionary<string, string> { ["KOKE_TEST_IN_CALL"] = inCall });
        using var held = TestNative.OpenPidFd(host);
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            using (var called = new CancellationTokenSource(Patience))
                while (!File.Exists(inCall)) await Task.Delay(10, called.Token);
            SendSignals(host, held, [TestNative.SIGHUP]);
            using var exited = new CancellationTokenSource(Patience);
            await host.WaitForExitAsync(exited.Token);
            Assert.Equal(128 + TestNative.SIGHUP, host.ExitCode);
            var left = MarkerFile.Read(dir.Sub("state"));
            Assert.Equal(Generation.Builtin, left.Running);
            Assert.Equal(source.Hash, left.Pending);
            Assert.Contains(source.Hash, PolicyMarkers.Open(dir.Sub("state")).State.Quarantined);
        }
        finally
        {
            await KillAsync(host, held);
        }
    }

    /// <summary>
    /// H4: a source whose entry never returns is caught by the watchdog: it is put aside and the
    /// host ends at once (it fails fast), so that the next host starts without it.
    /// </summary>
    [Fact]
    public async Task ASourceThatHangsIsPutAsideAndTheHostEnds()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "HangsAsItStarts");
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartLauncher(dir, source, theirs);
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            using var exited = new CancellationTokenSource(Patience);
            await host.WaitForExitAsync(exited.Token);
            Assert.NotEqual(0, host.ExitCode);
            var state = MarkerFile.Read(dir.Sub("state"));
            Assert.Contains(source.Hash, state.Quarantined);
            Assert.Null(state.Running);
            Assert.Null(state.Pending);
            Assert.Contains("put aside", await host.StandardError.ReadToEndAsync());
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    /// <summary>
    /// H4 and CP-M3-1b: a host that a source took past its memory limit as it was swapped in ends
    /// with 75 (it asks to be started again), and the source failed its trial: it is put aside, so
    /// that the next host does not swap it in again.
    /// </summary>
    [Fact]
    public async Task AHostThatASourceTookPastItsMemoryEndsWith75AndPutsItAside()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Hog");
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartLauncher(dir, source, theirs);
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            using var exited = new CancellationTokenSource(Patience);
            await host.WaitForExitAsync(exited.Token);
            var said = await host.StandardError.ReadToEndAsync();
            Assert.True(host.ExitCode == PolicyHost.ExitRestart, $"exit {host.ExitCode}: {said}");
            Assert.Contains("asks to be restarted", said);
            var state = PolicyMarkers.Open(dir.Sub("state")).State;
            Assert.Contains(source.Hash, state.Quarantined);
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    /// <summary>
    /// CP-M3-1b's E3-01: a host that a source took past its memory limit before it threw as it
    /// started ends with 75 too, and the source is put aside, so that the next host does not try
    /// it again.
    /// </summary>
    [Fact]
    public async Task AHostThatAFailedStartTookPastItsMemoryEndsWith75AndPutsItAside()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "HogsAndThrows");
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartLauncher(dir, source, theirs);
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            using var exited = new CancellationTokenSource(Patience);
            await host.WaitForExitAsync(exited.Token);
            var said = await host.StandardError.ReadToEndAsync();
            Assert.True(host.ExitCode == PolicyHost.ExitRestart, $"exit {host.ExitCode}: {said}");
            Assert.Contains("the sample throws after it took 400 MiB", said);
            var state = MarkerFile.Read(dir.Sub("state"));
            Assert.Contains(source.Hash, state.Quarantined);
            Assert.Null(state.Pending);
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    /// <summary>
    /// With them, it serves the built-in policy at once, compiles the source and swaps it in; the
    /// source is on trial (pending) until it has run ten seconds, and stays so after a session
    /// kokeWM closed (A16); the running marker goes with that end; the compiled source is cached.
    /// </summary>
    [Fact]
    public async Task TheLauncherCompilesThePolicysSourceAndSwapsItIn()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = Start("Koke.Policy.Launcher", theirs, new Dictionary<string, string>
        {
            ["KOKE_POLICY_SOURCE"] = source.Directory,
            ["KOKE_POLICY_STATE"] = dir.Sub("state"),
            ["KOKE_POLICY_CACHE"] = dir.Sub("cache"),
        });
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            var declared = await NextBindingsAsync(kokewm);
            if (declared.Contains("Alt+Tab")) declared = await NextBindingsAsync(kokewm);
            Assert.Equal(["Mod+1", "Mod+2"], declared);
            Assert.Equal(source.Hash, MarkerFile.Read(dir.Sub("state")).Running);
            await EndAsync(host, kokewm);
            Assert.Null(MarkerFile.Read(dir.Sub("state")).Running);
            Assert.Equal(source.Hash, MarkerFile.Read(dir.Sub("state")).Pending);
            Assert.Single(Directory.EnumerateDirectories(dir.Sub("cache")));
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    // The launcher started with a source, its state and its cache in `dir`, its status in
    // `dir/status/policy-status.json`, and `more` of kokeWM's variables.
    static Process StartWatched(TempDir dir, SourceSet source, int theirs, IReadOnlyDictionary<string, string>? more = null)
    {
        var environment = new Dictionary<string, string>
        {
            ["KOKE_POLICY_SOURCE"] = source.Directory,
            ["KOKE_POLICY_STATE"] = dir.Sub("state"),
            ["KOKE_POLICY_CACHE"] = dir.Sub("cache"),
            ["KOKE_POLICY_STATUS"] = Path.Combine(dir.Sub("status"), "policy-status.json"),
        };
        foreach (var (name, value) in more ?? new Dictionary<string, string>()) environment[name] = value;
        return Start("Koke.Policy.Launcher", theirs, environment);
    }

    static System.Text.Json.JsonElement? Status(TempDir dir)
    {
        var path = Path.Combine(dir.Sub("status"), "policy-status.json");
        return File.Exists(path) ? System.Text.Json.JsonDocument.Parse(File.ReadAllText(path)).RootElement : null;
    }

    /// <summary>
    /// H5: the launcher builds a saved source again and swaps it in (its bindings declared anew),
    /// says in its status file what runs and why a save that does not compile does not, and goes
    /// on with the policy that runs.
    /// </summary>
    [Fact]
    public async Task TheLauncherBuildsEachSaveAndSaysHowItFares()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        var file = source.PathOf(source.Files.Single());
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartWatched(dir, source, theirs);
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            var declared = await NextBindingsAsync(kokewm);
            if (declared.Contains("Alt+Tab")) declared = await NextBindingsAsync(kokewm);
            Assert.Equal(["Mod+1", "Mod+2"], declared);
            Assert.Equal(source.Hash, Status(dir)?.GetProperty("policy").GetString());

            File.WriteAllText(file, Samples.Text("DoesNotCompile"));
            var broken = SourceSet.Read(source.Directory).Hash;
            var clock = Stopwatch.StartNew();
            while (Status(dir)?.GetProperty("problem") is not { ValueKind: System.Text.Json.JsonValueKind.Object } problem
                   || problem.GetProperty("policy").GetString() != broken)
            {
                Assert.True(clock.Elapsed < Patience, "the save that does not compile was not said");
                await Task.Delay(20);
            }
            Assert.Equal(source.Hash, Status(dir)?.GetProperty("policy").GetString());

            File.WriteAllText(file, Samples.Text("BindsNothing"));
            Assert.Empty(await NextBindingsAsync(kokewm));
            Assert.Equal(SourceSet.Read(source.Directory).Hash, Status(dir)?.GetProperty("policy").GetString());
            await EndAsync(host, kokewm);
            Assert.Contains("error CS0117", await host.StandardError.ReadToEndAsync());
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    /// <summary>H5: with KOKE_POLICY_WATCH=0 ([policy] watch = false), a save is not built: the source is built at the start only.</summary>
    [Fact]
    public async Task WithoutWatchingASaveIsNotBuilt()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Binds");
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = StartWatched(dir, source, theirs, new Dictionary<string, string> { ["KOKE_POLICY_WATCH"] = "0" });
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            var declared = await NextBindingsAsync(kokewm);
            if (declared.Contains("Alt+Tab")) declared = await NextBindingsAsync(kokewm);
            Assert.Equal(["Mod+1", "Mod+2"], declared);

            File.WriteAllText(source.PathOf(source.Files.Single()), Samples.Text("BindsNothing"));
            await Task.Delay(TimeSpan.FromSeconds(2));
            await EndAsync(host, kokewm);
            Assert.Equal(source.Hash, Status(dir)?.GetProperty("policy").GetString());
            Assert.Single(Directory.EnumerateDirectories(dir.Sub("cache")));
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }

    /// <summary>
    /// H5 (m3-plan 3.32): without the places kokeWM passes, the launcher looks for none: a policy
    /// under its XDG_CONFIG_HOME is not built (the host serves the built-in policy alone), and it
    /// writes nothing under its XDG_STATE_HOME or XDG_CACHE_HOME.
    /// </summary>
    [Fact]
    public async Task TheLauncherWithoutItsPlacesReadsNoneOfTheUsers()
    {
        using var dir = new TempDir();
        var users = Path.Combine(dir.Sub("config"), "kokewm", "policy");
        Directory.CreateDirectory(users);
        File.WriteAllText(Path.Combine(users, "Binds.cs"), Samples.Text("Binds"));
        var (ours, theirs) = TestNative.InheritablePair();
        TestNative.SetCloseOnExec(ours);
        using var kokewm = new KokeWmEnd(ours);
        using var host = Start("Koke.Policy.Launcher", theirs, new Dictionary<string, string>
        {
            ["HOME"] = dir.Sub("home"),
            ["XDG_CONFIG_HOME"] = dir.Sub("config"),
            ["XDG_STATE_HOME"] = dir.Sub("state"),
            ["XDG_CACHE_HOME"] = dir.Sub("cache"),
        });
        try
        {
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            Assert.Contains("Alt+Tab", await NextBindingsAsync(kokewm));
            await Task.Delay(TimeSpan.FromSeconds(2));
            await kokewm.SendAsync(new ToPolicy { Ping = new Ping { Nonce = 9 } });
            var next = await kokewm.ReceiveAsync();
            Assert.Equal(9UL, next?.Pong?.Nonce);
            await EndAsync(host, kokewm);
            Assert.False(Directory.Exists(dir.Sub("state")), "the host wrote under XDG_STATE_HOME");
            Assert.False(Directory.Exists(dir.Sub("cache")), "the host wrote under XDG_CACHE_HOME");
        }
        finally
        {
            if (!host.HasExited) host.Kill();
        }
    }
}
