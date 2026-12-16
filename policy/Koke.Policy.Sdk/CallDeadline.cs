// SPDX-License-Identifier: MIT
using System.Diagnostics;

namespace Koke.Policy.Sdk;

/// <summary>
/// The time a call of the host's (a generation's entry, its opening, a decision) has left before
/// the host's watchdog takes it for a hang (CX18-1): the host says it around each call it watches,
/// and the SDK's own long work inside the call (the GLSL helper) stays within it, so that running
/// out of time is the SDK's clean error instead of a hang. It flows with the call's execution
/// context (to the tasks it starts too, while it runs), and is none outside a watched call.
/// </summary>
static class CallDeadline
{
    static readonly AsyncLocal<Call?> Current = new();

    /// <summary>The call that runs now has <paramref name="left"/>, until the scope is disposed.</summary>
    internal static IDisposable Within(TimeSpan left)
    {
        var call = new Call(Stopwatch.GetTimestamp() + (long)(left.TotalSeconds * Stopwatch.Frequency), Current.Value);
        Current.Value = call;
        return call;
    }

    /// <summary>
    /// What the call that runs now has left (zero once it is past), or null outside a watched call:
    /// work the call started that runs after it ended (a task, a timer) is in none (CS-cs).
    /// </summary>
    internal static TimeSpan? Left
    {
        get
        {
            var call = Current.Value;
            while (call is { Ended: true }) call = call.Outer;
            if (call is null) return null;
            long ticks = call.Until - Stopwatch.GetTimestamp();
            return ticks <= 0 ? TimeSpan.Zero : TimeSpan.FromSeconds((double)ticks / Stopwatch.Frequency);
        }
    }

    // The execution contexts the call's tasks captured hold this same object, so its end reaches them.
    sealed class Call(long until, Call? outer) : IDisposable
    {
        volatile bool _ended;

        public long Until => until;
        public Call? Outer => outer;
        public bool Ended => _ended;

        public void Dispose()
        {
            _ended = true;
            Current.Value = outer;
        }
    }
}
