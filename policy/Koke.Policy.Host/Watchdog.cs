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
    readonly Lock _lock = new();
    readonly CancellationTokenSource _stop = new();
    string? _hash;
    long _since;
    TimeSpan _callLimit;
    // The hash of the call caught past its limit, once one was.
    string? _caught;

    /// <summary>How long a call may run: one that starts a generation when <paramref name="starting"/>.</summary>
    public TimeSpan LimitOf(bool starting) => starting ? _startLimit : _limit;

    /// <summary>The hash of the source whose generation's call runs now, if one does.</summary>
    public string? InFlight
    {
        get
        {
            lock (_lock) return _hash;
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
            lock (_lock) return _hash is not null || _caught is not null;
        }
    }

    /// <summary>
    /// A call of the generation of <paramref name="hash"/> begins: one that starts it (its entry
    /// or its opening) when <paramref name="starting"/>.
    /// </summary>
    public void Enter(string hash, bool starting = false)
    {
        lock (_lock)
        {
            _hash = hash;
            _since = clock.GetTimestamp();
            _callLimit = starting ? _startLimit : _limit;
        }
    }

    /// <summary>The call ended.</summary>
    public void Leave()
    {
        lock (_lock) _hash = null;
    }

    /// <summary>
    /// Tells the action of a call that has run past the limit, once in the watchdog's life (the
    /// host ends then); returns whether it did.
    /// </summary>
    public bool Check()
    {
        string hash;
        lock (_lock)
        {
            if (_caught is not null || _hash is null || clock.GetElapsedTime(_since) <= _callLimit) return false;
            hash = _caught = _hash;
        }
        hung(hash);
        return true;
    }

    /// <summary>Starts the thread that checks every <paramref name="period"/>, until the watchdog is disposed.</summary>
    public void Start(TimeSpan period)
    {
        var stop = _stop.Token;
        var thread = new Thread(() =>
        {
            while (!stop.WaitHandle.WaitOne(period)) Check();
        })
        {
            IsBackground = true,
            Name = "koke-policy-watchdog",
        };
        thread.Start();
    }

    public void Dispose() => _stop.Cancel();
}
