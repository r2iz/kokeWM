using System.Diagnostics;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using Koke.Policy.Sdk;
using Koke.Policy.Wire.V1;

namespace X4;

static class Native
{
    [DllImport("libc", SetLastError = true)]
    public static extern int socketpair(int domain, int type, int protocol, int[] sv);

    [DllImport("libc")]
    public static extern int gettid();

    [DllImport("libc", SetLastError = true)]
    public static extern int setpriority(int which, int who, int prio);

    const int AF_UNIX = 1, SOCK_STREAM = 1, SOCK_CLOEXEC = 0x80000;

    public static (Socket A, Socket B) SocketPair()
    {
        var fds = new int[2];
        if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, fds) != 0)
            throw new InvalidOperationException($"socketpair: errno {Marshal.GetLastPInvokeError()}");
        return (new Socket(new SafeSocketHandle(fds[0], true)), new Socket(new SafeSocketHandle(fds[1], true)));
    }

    // Lowers the calling thread alone (Linux: a thread is a task with its own nice value).
    public static void NiceThisThread(int nice)
    {
        if (setpriority(0, gettid(), nice) != 0)
            throw new InvalidOperationException($"setpriority: errno {Marshal.GetLastPInvokeError()}");
    }
}

/// <summary>
/// The session as the host sees it, sampled every 10 ms while something else runs: (1) the start
/// delay of a work item posted to the thread pool by a dedicated thread, from the tick's scheduled
/// time (a GC suspension that holds the ticking thread itself counts too); (2) a round trip to an
/// async host loop on the thread pool that answers with the default policy's Decide
/// (PolicySession's shape), from a dedicated "kokeWM" thread over a socketpair, or from another
/// process over the inherited descriptor X4_PEER_FD (then outside .NET's GC suspensions).
/// </summary>
sealed class Probes : IDisposable
{
    readonly record struct Sample(string Phase, double Ms);
    readonly record struct Pause(string Phase, double Ms, int Generation, bool Concurrent);

    static readonly long Period = Stopwatch.Frequency / 100;

    readonly object _lock = new();
    readonly List<Sample> _tp = new(1 << 16), _rtt = new(1 << 16);
    readonly List<Pause> _pauses = new(1 << 12);
    readonly Dictionary<string, (double PauseMs, int G0, int G1, int G2)> _gcAtStart = [];
    readonly List<string> _phases = [];
    readonly Thread _ticker;
    readonly Thread? _kokewm;
    readonly Socket? _a;
    readonly Socket _b;
    readonly List<Sample> _tpPosted = new(1 << 16);
    readonly Task _host;
    readonly IPolicy _policy;
    readonly World _world = Worlds.OneWindow();
    readonly Request _manage = Worlds.Manage();
    readonly Dictionary<string, Dictionary<string, object>> _gcByPhase = [];
    volatile string _phase = "";
    volatile bool _stop;
    long _lastGcIndex;

    public Probes(IPolicy policy)
    {
        _policy = policy;
        if (Environment.GetEnvironmentVariable("X4_PEER_FD") is { } peer)
            _b = new Socket(new SafeSocketHandle(int.Parse(peer), ownsHandle: true));
        else
        {
            (_a, _b) = Native.SocketPair();
            _kokewm = new Thread(KokeWm) { IsBackground = true, Name = "x4-kokewm" };
        }
        _host = Task.Run(HostLoopAsync);
        SetPhase("warmup");
        _ticker = new Thread(Tick) { IsBackground = true, Name = "x4-tick" };
        _ticker.Start();
        _kokewm?.Start();
    }

    public void SetPhase(string phase)
    {
        lock (_lock)
        {
            CloseGcPhase();
            _phases.Add(phase);
            _gcAtStart[phase] = (GC.GetTotalPauseDuration().TotalMilliseconds,
                GC.CollectionCount(0), GC.CollectionCount(1), GC.CollectionCount(2));
            _phase = phase;
        }
        Console.Out.WriteLine($"phase {phase}");
        Console.Out.Flush();
    }

    void CloseGcPhase()
    {
        if (_phase == "" || !_gcAtStart.TryGetValue(_phase, out var s)) return;
        _gcByPhase[_phase] = new()
        {
            ["pauseTotalMs"] = Stats.R(GC.GetTotalPauseDuration().TotalMilliseconds - s.PauseMs),
            ["gen0"] = GC.CollectionCount(0) - s.G0,
            ["gen1"] = GC.CollectionCount(1) - s.G1,
            ["gen2"] = GC.CollectionCount(2) - s.G2,
        };
    }

    static void SleepUntil(long t)
    {
        double ms = Clock.Ms(Clock.Now(), t);
        if (ms >= 1) Thread.Sleep((int)ms);
        while (Clock.Now() < t) Thread.SpinWait(50);
    }

    void Tick()
    {
        long next = Clock.Now();
        while (!_stop)
        {
            // No catching up by skipping: a tick held past its time is measured from its time.
            next += Period;
            SleepUntil(next);
            string phase = _phase;
            long scheduled = next;
            long posted = Clock.Now();
            ThreadPool.UnsafeQueueUserWorkItem(_ =>
            {
                long start = Clock.Now();
                lock (_lock)
                {
                    _tp.Add(new Sample(phase, Clock.Ms(scheduled, start)));
                    _tpPosted.Add(new Sample(phase, Clock.Ms(posted, start)));
                }
            }, null);
            var info = GC.GetGCMemoryInfo(GCKind.Any);
            if (info.Index != _lastGcIndex)
            {
                _lastGcIndex = info.Index;
                double pause = 0;
                foreach (var p in info.PauseDurations) pause += p.TotalMilliseconds;
                lock (_lock) _pauses.Add(new Pause(phase, pause, info.Generation, info.Concurrent));
            }
        }
    }

    void KokeWm()
    {
        var request = new byte[64];
        var answer = new byte[40];
        long next = Clock.Now();
        try
        {
            while (!_stop)
            {
                next += Period;
                if (Clock.Now() - next > Period) next = Clock.Now();
                SleepUntil(next);
                string phase = _phase;
                long t0 = Clock.Now();
                _a!.Send(request);
                int got = 0;
                while (got < answer.Length)
                {
                    int n = _a.Receive(answer, got, answer.Length - got, SocketFlags.None);
                    if (n == 0) return;
                    got += n;
                }
                double rtt = Clock.MsSince(t0);
                lock (_lock) _rtt.Add(new Sample(phase, rtt));
            }
        }
        catch (SocketException) when (_stop)
        {
        }
        catch (ObjectDisposedException) when (_stop)
        {
        }
    }

    async Task HostLoopAsync()
    {
        using var stream = new NetworkStream(_b, ownsSocket: false);
        var request = new byte[64];
        var answer = new byte[40];
        try
        {
            while (true)
            {
                await stream.ReadExactlyAsync(request);
                _policy.Decide(_world, _manage);
                await stream.WriteAsync(answer);
            }
        }
        catch (Exception e) when (e is EndOfStreamException or IOException or ObjectDisposedException)
        {
        }
    }

    /// <summary>Per phase: the pool delay and round trip statistics and the GC seen.</summary>
    public Dictionary<string, object> Report()
    {
        lock (_lock)
        {
            CloseGcPhase();
            var report = new Dictionary<string, object>();
            foreach (var phase in _phases.Distinct())
            {
                var pauses = _pauses.Where(p => p.Phase == phase).ToList();
                report[phase] = new Dictionary<string, object>
                {
                    ["poolDelayMs"] = Stats.Of(_tp.Where(s => s.Phase == phase).Select(s => s.Ms)),
                    ["poolDelayFromPostMs"] = Stats.Of(_tpPosted.Where(s => s.Phase == phase).Select(s => s.Ms)),
                    ["roundTripMs"] = Stats.Of(_rtt.Where(s => s.Phase == phase).Select(s => s.Ms)),
                    ["gc"] = _gcByPhase.GetValueOrDefault(phase) ?? new Dictionary<string, object>(),
                    ["gcSeen"] = new Dictionary<string, object>
                    {
                        ["n"] = pauses.Count,
                        ["maxPauseMs"] = Stats.R(pauses.Count == 0 ? 0 : pauses.Max(p => p.Ms)),
                        ["gen2"] = pauses.Count(p => p.Generation == 2),
                        ["background"] = pauses.Count(p => p.Concurrent),
                    },
                };
            }
            return report;
        }
    }

    public void Dispose()
    {
        _stop = true;
        _kokewm?.Join(500);
        _ticker.Join(500);
        if (_a is not null)
        {
            _a.Shutdown(SocketShutdown.Both);
            _a.Dispose();
        }
        else _b.Shutdown(SocketShutdown.Both);
        _host.Wait(500);
        _b.Dispose();
    }
}
