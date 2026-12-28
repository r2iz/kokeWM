// SPDX-License-Identifier: GPL-3.0-or-later
using System.Net.Sockets;
using System.Runtime.InteropServices;
using Google.Protobuf;
using Koke.Policy.Sdk;
using Koke.Policy.Wire;

namespace Koke.Policy.Host;

/// <summary>
/// What a host runs: its name (in Hello), the built-in policy, and, for a policy's source,
/// where it is, where the markers go, and what builds its generations. The source is used only
/// when all three are given (m3-plan 3.32: the host looks for no place itself).
/// </summary>
public sealed record HostSetup(string Name, Func<PolicyContext, IPolicy> Builtin)
{
    /// <summary>
    /// What builds the source's generations (<c>Koke.Policy.Compiler</c>), made once the host has
    /// sent Hello, off the session's thread: Hello waits for none of it.
    /// </summary>
    public Func<IGenerationSource>? Generations { get; init; }

    /// <summary>The directory of the policy's source (<c>KOKE_POLICY_SOURCE</c>).</summary>
    public string? SourceDirectory { get; init; }

    /// <summary>The private directory of the markers (<c>KOKE_POLICY_STATE</c>).</summary>
    public string? StateDirectory { get; init; }

    /// <summary>The clock of the trials.</summary>
    public TimeProvider Clock { get; init; } = TimeProvider.System;

    /// <summary>
    /// Where the policy's status goes (<c>KOKE_POLICY_STATUS</c>): what runs, and the latest
    /// problem with its diagnostics; none without it.
    /// </summary>
    public string? StatusPath { get; init; }

    /// <summary>
    /// The source is built again at each save (<c>[policy] watch</c>, on by default), and the
    /// compiler warmed up once the host serves; without it, only at the start.
    /// </summary>
    public bool Watch { get; init; } = true;

    /// <summary>
    /// The user restarted the policy (<c>KOKE_POLICY_RETRY</c>): the source is compiled again at
    /// the start, and tried even if it was put aside after it failed.
    /// </summary>
    public bool Retry { get; init; }

    /// <summary>Each problem of the source is a desktop notification too (<c>[policy] notify</c>, off by default).</summary>
    public bool Notify { get; init; }

    /// <summary>
    /// The highest version of the contract the host offers (<see cref="PolicyHost.HighestVersionVariable"/>);
    /// none: every version it speaks.
    /// </summary>
    public uint? HighestVersion { get; init; }

    /// <summary>
    /// kokeWM's default package, which every policy built with <see cref="PolicyBuilder"/> declares
    /// on a connection of stage 4 unless it opts out (<see cref="PolicyContext.DefaultPackage"/>):
    /// the launchers give <c>Koke.Policy.Defaults</c>'; none by default.
    /// </summary>
    public IDefaultPackage? DefaultPackage { get; init; }
}

/// <summary>Runs a policy as kokeWM's policy process.</summary>
public static class PolicyHost
{
    /// <summary>The environment variable that holds the inherited socket's descriptor.</summary>
    public const string SocketVariable = "KOKE_POLICY_FD";

    /// <summary>
    /// The environment variable that limits the versions of the contract the host offers to
    /// those up to it (2 or 3): a host of the second stage alone, as M5b's was, for a kokeWM
    /// whose third stage misbehaves, and for the e2e of the contract's compatibility (ADR-022's
    /// addenda of M4's stage 2 and M6's stage 3). Unset or empty: every version the host speaks.
    /// </summary>
    public const string HighestVersionVariable = "KOKE_POLICY_HIGHEST_VERSION";

    /// <summary>
    /// The exit codes (ADR-023; kokeWM's side is m3-plan H4): 0 kokeWM closed the connection, 1
    /// the connection failed or broke the protocol, 2 no usable socket, 75 (EX_TEMPFAIL) the host
    /// asks to be started again (generations it let go stay held, or it outgrew its memory limit).
    /// </summary>
    public const int ExitClosed = 0, ExitFailed = 1, ExitNoSocket = 2, ExitRestart = 75;

    /// <summary>
    /// Serves the built-in policy <paramref name="create"/> builds as <paramref name="name"/> (see
    /// <see cref="RunAsync(HostSetup)"/>).
    /// </summary>
    public static Task<int> RunAsync(Func<PolicyContext, IPolicy> create, string name) => RunAsync(new HostSetup(name, create));

    /// <summary>
    /// Serves <paramref name="setup"/>'s policy on the socket kokeWM passed in
    /// <see cref="SocketVariable"/> until kokeWM closes it, and returns the exit code. The
    /// variable is read and cleared, and the socket marked close-on-exec, before any policy is
    /// built (M2's Codex review B9-03): a policy that starts a process as it is built does not
    /// hand it the connection.
    /// </summary>
    public static async Task<int> RunAsync(HostSetup setup)
    {
        string? value = Environment.GetEnvironmentVariable(SocketVariable);
        Environment.SetEnvironmentVariable(SocketVariable, null);
        if (InheritedSocket.ParseFd(value) is not { } fd)
        {
            Console.Error.WriteLine($"{setup.Name}: {SocketVariable} names no descriptor; kokeWM starts this program");
            return ExitNoSocket;
        }
        string? limit = Environment.GetEnvironmentVariable(HighestVersionVariable);
        if (!TryParseHighestVersion(limit, out uint? highest))
        {
            Console.Error.WriteLine($"{setup.Name}: {HighestVersionVariable}={limit} is no version this host speaks ({PolicySession.Speaks})");
            return ExitFailed;
        }
        return await ServeAsync(fd, highest is { } h ? setup with { HighestVersion = h } : setup);
    }

    /// <summary>
    /// The highest version <paramref name="value"/> of <see cref="HighestVersionVariable"/> asks
    /// for (<c>null</c> when unset or empty); false if it is no version the host speaks.
    /// </summary>
    internal static bool TryParseHighestVersion(string? value, out uint? highest)
    {
        highest = null;
        if (string.IsNullOrEmpty(value)) return true;
        if (!uint.TryParse(value, System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out uint version)
            || !PolicySession.Speaks.Contains(version))
            return false;
        highest = version;
        return true;
    }

    // The descriptor's part of RunAsync: takes the socket, warms up, then serves the session.
    internal static async Task<int> ServeAsync(int fd, HostSetup setup)
    {
        string name = setup.Name;
        Socket socket;
        try
        {
            socket = InheritedSocket.Take(fd);
        }
        catch (SocketException e)
        {
            Console.Error.WriteLine($"{name}: descriptor {fd} is no usable socket: {e.Message}");
            return ExitNoSocket;
        }
        bool restarting = false;
        try
        {
            try
            {
                await Warmup.RunAsync();
                var markers = Markers(setup);
                var report = Reports.Of(
                    setup.StatusPath is { } status ? new StatusReport(status, name, markers is null ? null : setup.SourceDirectory, Console.Error) : null,
                    setup.Notify && markers is not null ? new DesktopNotifier(DesktopNotifier.Command, Console.Error, name) : null);
                // Only a source's generations are watched, and they come with the markers.
                using var watchdog = markers is null ? null : new Watchdog(TimeProvider.System, hash => Hung(name, markers, report, hash));
                watchdog?.Start(WatchdogPeriod);
                // At a logout the host got SIGHUP with kokeWM's SIGTERM, either first (daily-use
                // fix 5). Registered before any generation's, these run last (.NET runs the newest
                // first): a policy's handler that cancels the signal has done so (CX5 M1).
                using var terminated = markers is null
                    ? null
                    : PosixSignalRegistration.Create(PosixSignal.SIGTERM, signal => Terminated(name, markers, watchdog, signal));
                using var hungUp = markers is null
                    ? null
                    : PosixSignalRegistration.Create(PosixSignal.SIGHUP, signal => Terminated(name, markers, watchdog, signal));
                var policy = new GenerationalPolicy(setup.Builtin, new GenerationLoader(), markers, setup.Clock, Console.Error, name, watchdog: watchdog, report: report, defaultPackage: setup.DefaultPackage);
                using var stream = new NetworkStream(socket, ownsSocket: false);
                var versions = setup.HighestVersion is { } highest
                    ? new ProtocolVersions(PolicySession.MinProtocolVersion, highest)
                    : (ProtocolVersions?)null;
                var session = new PolicySession(stream, stream, policy, name, versions);
                // Not disposed: the feed may still look at it as the session ends.
                var stopFeed = new CancellationTokenSource();
                if (markers is not null) _ = Task.Run(() => FeedAsync(setup, markers, report, session.Offer, policy.RunningProven, stopFeed.Token));
                var end = await session.RunAsync();
                stopFeed.Cancel();
                // Only these two ends clear the running marker: not ProcessExit or a finally,
                // which an Environment.Exit in the policy's code runs too (m3-plan 3.29, F10).
                markers?.EndWell();
                if (end == SessionEnd.Closed) return ExitClosed;
                restarting = true;
                return ExitRestart;
            }
            catch (Exception e) when (e is SessionException or WireException or InvalidProtocolBufferException
                                          or IOException or SocketException)
            {
                Console.Error.WriteLine($"{name}: {e.Message}");
                return ExitFailed;
            }
        }
        finally
        {
            if (restarting) HeldUntilExit = socket;
            else socket.Dispose();
        }
    }

    // The connection of a host that asks to be restarted, which closes only as the process exits:
    // closed before, kokeWM could hear of it while the process still ends, take it for a lost
    // connection and end the process with SIGTERM, whose exit code would hide the 75 (ADR-020's
    // addendum of M3's H4).
    static Socket? HeldUntilExit;

    /// <summary>Fallback check period for a non-system clock (the real clock waits for each call's deadline).</summary>
    static readonly TimeSpan WatchdogPeriod = TimeSpan.FromMilliseconds(10);

    // The watchdog caught a call of the generation of `hash` that hung (on its thread): the source
    // is put aside, and the host ends at once, as the call cannot be stopped; kokeWM starts the
    // next host, which runs without it (m3-plan 3.29).
    static void Hung(string name, PolicyMarkers markers, IPolicyReport? report, string hash)
    {
        string message = $"{name}: a call of the policy {hash[..Math.Min(12, hash.Length)]} ran past its limit ({Watchdog.Limit.TotalMilliseconds} ms, {Watchdog.StartLimit.TotalMilliseconds} ms to start); its source is put aside and the host ends";
        Console.Error.WriteLine(message);
        try
        {
            markers.Hang(hash);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            Console.Error.WriteLine($"{name}: the markers cannot be written: {e.Message}");
        }
        report?.Failed(hash, "hung (a call ran past its limit) and is put aside; the host ended", []);
        Environment.FailFast(message);
    }

    // The host got SIGTERM or SIGHUP (on a signal's thread): the markers say how the run ended
    // (in a call, the watchdog's caught one too, or between two), then the signal ends the host
    // as it would have. Of the two a logout sends, the one whose handler takes the markers' lock
    // first makes their last change. A signal the policy cancelled ends neither the host nor the
    // run: the markers go on as before (CX5 M1).
    static void Terminated(string name, PolicyMarkers markers, Watchdog? watchdog, PosixSignalContext signal)
    {
        if (signal.Cancel) return;
        try
        {
            markers.Terminated(callInFlight: watchdog?.EndsInACall ?? false);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            Console.Error.WriteLine($"{name}: the markers cannot be written: {e.Message}");
        }
    }

    // The markers when the setup has a source to build, else none: the built-in policy alone,
    // said once.
    static PolicyMarkers? Markers(HostSetup setup)
    {
        if (setup.Generations is null || setup.SourceDirectory is null || setup.StateDirectory is null)
        {
            if (setup.Generations is not null || setup.SourceDirectory is not null || setup.StateDirectory is not null)
                Console.Error.WriteLine($"{setup.Name}: the policy's source, its state or its builder is not given; the built-in policy runs alone");
            return null;
        }
        try
        {
            return PolicyMarkers.Open(setup.StateDirectory);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            Console.Error.WriteLine($"{setup.Name}: the policy's state cannot be used, so the built-in policy runs alone: {e.Message}");
            return null;
        }
    }

    // Makes what builds the source, off the session's thread so that Hello does not wait for
    // Roslyn to load (m3-plan 3.29), and offers the generations to start with, then each save's
    // when the setup watches the source (H5); the warm-up waits for `runningProven` (J-5966).
    // Never throws.
    static async Task FeedAsync(HostSetup setup, PolicyMarkers markers, IPolicyReport? report, Action<PolicyImage> offer, Task runningProven, CancellationToken ct)
    {
        IGenerationSource generations;
        try
        {
            generations = setup.Generations!();
        }
        catch (Exception e)
        {
            Console.Error.WriteLine($"{setup.Name}: the policy's cache or compiler cannot be used, so the built-in policy runs alone: {e.Message}");
            return;
        }
        var feed = new GenerationFeed(generations, markers, setup.SourceDirectory!, Console.Error, setup.Name, report, runningProven, setup.Retry);
        if (setup.Watch) await feed.WatchAsync(offer, ct);
        else await feed.RunAsync(offer, ct);
    }
}
