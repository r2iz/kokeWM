// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Policy.Host;

/// <summary>
/// Watches the calls of the generations built from a policy's source (m3-plan 3.29): a call that
/// runs past <see cref="Limit"/> is a hang of its generation, told once to the action the host
/// gave (which puts the source aside and ends the host). kokeWM cuts a host that misses three
/// deadlines in a row (50 or 100 ms each), so the watchdog fires first; X4 measured the
/// compiler's and the collector's delays to a session at 17 ms at most, so it does not fire on
/// them. A generation's start (its entry and its opening commands) has <see cref="StartLimit"/>:
/// a cold start under a login's load may take longer than a decision may, and one strike puts a
/// source aside (J-338). The session's thread says when a call begins and ends; a thread of the
/// watchdog's own looks.
/// </summary>
sealed class Watchdog(TimeProvider clock, Action<string> hung, TimeSpan? limit = null, TimeSpan? startLimit = null) : IDisposable
{
    /// <summary>How long a call may run.</summary>
    public static readonly TimeSpan Limit = TimeSpan.FromMilliseconds(100);

    /// <summary>
    /// How long a generation's start may run: its entry, and its opening commands. kokeWM still
    /// cuts a host whose start keeps three of its requests waiting past their deadlines.
    /// </summary>
    public static readonly TimeSpan StartLimit = TimeSpan.FromSeconds(1);

    readonly TimeSpan _limit = limit ?? Limit;
    readonly TimeSpan _startLimit = startLimit ?? StartLimit;
    readonly bool _isSystemClock = ReferenceEquals(clock, TimeProvider.System);
    readonly object _sync = new();
    Thread? _thread;
    string? _hash;
    long _since;
    TimeSpan _callLimit;
    // The hash of the call caught past its limit, once one was.
    string? _caught;
    bool _stopped;
    bool _waitingIdle;
    bool _waitingTimed;
    long _waitSince;
    TimeSpan _waitFor;
    long _threadChecks;
    long _threadWakeups;

    /// <summary>How long a call may run: one that starts a generation when <paramref name="starting"/>.</summary>
    public TimeSpan LimitOf(bool starting) => starting ? _startLimit : _limit;

    /// <summary>The hash of the source whose generation's call runs now, if one does.</summary>
    public string? InFlight
    {
        get
        {
            lock (_sync) return _hash;
        }
    }

    /// <summary>
    /// Whether a host that ends now ends in a call of a source's generation: one runs, or one was
    /// caught past its limit, whose hang ends the host even after the call returned (CX5R).
    /// </summary>
    public bool EndsInACall
    {
        get
        {
            lock (_sync) return _hash is not null || _caught is not null;
        }
    }

    /// <summary>How many in-flight deadline checks the watchdog thread has performed.</summary>
    internal long ThreadChecks
    {
        get
        {
            lock (_sync) return _threadChecks;
        }
    }

    /// <summary>How many times the watchdog thread has returned from waiting.</summary>
    internal long ThreadWakeups
    {
        get
        {
            lock (_sync) return _threadWakeups;
        }
    }

    /// <summary>Whether the watchdog thread is currently parked in an unbounded idle wait.</summary>
    internal bool IsWaitingIdle
    {
        get
        {
            lock (_sync) return _waitingIdle;
        }
    }

    /// <summary>Whether the watchdog thread is currently parked in a timed wait.</summary>
    internal bool IsWaitingTimed
    {
        get
        {
            lock (_sync) return _waitingTimed;
        }
    }

    /// <summary>Waits up to <paramref name="timeout"/> for the watchdog thread (if started) to exit.</summary>
    internal bool WaitForThreadExit(TimeSpan timeout)
    {
        Thread? thread;
        lock (_sync) thread = _thread;
        return thread is null || thread.Join(timeout);
    }

    /// <summary>
    /// A call of the generation of <paramref name="hash"/> begins: one that starts it (its entry
    /// or its opening) when <paramref name="starting"/>.
    /// </summary>
    public void Enter(string hash, bool starting = false)
    {
        lock (_sync)
        {
            long now = clock.GetTimestamp();
            TimeSpan callLimit = starting ? _startLimit : _limit;
            _hash = hash;
            _since = now;
            _callLimit = callLimit;
            if (_stopped || _caught is not null) return;
            if (_waitingIdle || (_waitingTimed && _isSystemClock && IsEarlierThanWait(callLimit, now)))
                Monitor.Pulse(_sync);
        }
    }

    /// <summary>The call ended.</summary>
    public void Leave()
    {
        lock (_sync) _hash = null;
    }

    /// <summary>
    /// Tells the action of a call that has run past the limit, once in the watchdog's life (the
    /// host ends then); returns whether it did.
    /// </summary>
    public bool Check()
    {
        string hash;
        lock (_sync)
        {
            if (_caught is not null || _hash is null || clock.GetElapsedTime(_since) <= _callLimit) return false;
            hash = _caught = _hash;
            if (_waitingIdle || _waitingTimed) Monitor.PulseAll(_sync);
        }
        hung(hash);
        return true;
    }

    /// <summary>
    /// Starts the watchdog thread until the watchdog is disposed or catches a hang. While idle,
    /// the thread waits without polling; while a call is in flight, it sleeps until the call's
    /// deadline on <see cref="TimeProvider.System"/>, or every <paramref name="period"/> on a
    /// custom <see cref="TimeProvider"/>.
    /// </summary>
    public void Start(TimeSpan period)
    {
        lock (_sync)
        {
            if (_stopped || _caught is not null || _thread is not null) return;
            var thread = new Thread(() => Loop(period))
            {
                IsBackground = true,
                Name = "koke-policy-watchdog",
            };
            thread.Start();
            _thread = thread;
        }
    }

    public void Dispose()
    {
        lock (_sync)
        {
            if (_stopped) return;
            _stopped = true;
            Monitor.PulseAll(_sync);
        }
    }

    void Loop(TimeSpan period)
    {
        int periodMs = ClampWaitMs(period);
        while (true)
        {
            string? caughtHash = null;
            lock (_sync)
            {
                if (_stopped || _caught is not null) return;

                if (_hash is null)
                {
                    _waitingIdle = true;
                    try
                    {
                        Monitor.Wait(_sync);
                    }
                    finally
                    {
                        _waitingIdle = false;
                        _threadWakeups++;
                    }
                    continue;
                }

                _threadChecks++;
                long now = clock.GetTimestamp();
                TimeSpan elapsed = clock.GetElapsedTime(_since, now);
                if (elapsed > _callLimit)
                {
                    caughtHash = _caught = _hash;
                }
                else
                {
                    int waitMs = _isSystemClock
                        ? ComputeSystemWaitMs(_callLimit - (elapsed < TimeSpan.Zero ? TimeSpan.Zero : elapsed))
                        : periodMs;
                    _waitSince = now;
                    _waitFor = TimeSpan.FromMilliseconds(waitMs);
                    _waitingTimed = true;
                    try
                    {
                        Monitor.Wait(_sync, waitMs);
                    }
                    finally
                    {
                        _waitingTimed = false;
                        _threadWakeups++;
                    }
                    continue;
                }
            }

            if (caughtHash is not null)
            {
                hung(caughtHash);
                return;
            }
        }
    }

    bool IsEarlierThanWait(TimeSpan callLimit, long now)
    {
        TimeSpan waited = clock.GetElapsedTime(_waitSince, now);
        if (waited < TimeSpan.Zero) waited = TimeSpan.Zero;
        TimeSpan remainingWait = _waitFor - waited;
        return remainingWait - TimeSpan.FromMilliseconds(1) > callLimit;
    }

    static int ComputeSystemWaitMs(TimeSpan remaining)
    {
        if (remaining <= TimeSpan.Zero) return 1;
        // Wait remaining + 1 ms (rounded up) so elapsed strictly exceeds _callLimit on wakeup.
        double ms = Math.Ceiling(remaining.TotalMilliseconds) + 1.0;
        return ms >= int.MaxValue ? int.MaxValue : (int)ms;
    }

    static int ClampWaitMs(TimeSpan wait)
    {
        if (wait <= TimeSpan.Zero) return 1;
        double ms = Math.Ceiling(wait.TotalMilliseconds);
        return ms >= int.MaxValue ? int.MaxValue : (int)ms;
    }
}
