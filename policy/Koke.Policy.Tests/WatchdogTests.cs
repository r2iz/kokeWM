// SPDX-License-Identifier: GPL-3.0-or-later
using System.Collections.Concurrent;
using Koke.Policy.Host;

namespace Koke.Policy.Tests;

/// <summary>
/// The watchdog of the policy's calls (m3-plan 3.29): a call of a source's generation that runs
/// past the limit is a hang of that generation, caught below kokeWM's cut.
/// </summary>
public class WatchdogTests
{
    const string P = "2222222222222222222222222222222222222222222222222222222222222222";
    const string L = "1111111111111111111111111111111111111111111111111111111111111111";

    [Fact]
    public void TheLimitIsBelowKokeWmsCut()
    {
        // kokeWM cuts a host after three missed deadlines in a row, of 50 to 100 ms each.
        Assert.Equal(TimeSpan.FromMilliseconds(100), Watchdog.Limit);
    }

    [Fact]
    public void ACallPastTheLimitIsAHangOfItsGenerationOnce()
    {
        var clock = new ManualClock();
        var hung = new List<string>();
        using var watchdog = new Watchdog(clock, hung.Add);
        watchdog.Enter(P);
        Assert.Equal(P, watchdog.InFlight);
        clock.Advance(Watchdog.Limit);
        Assert.False(watchdog.Check());
        Assert.Empty(hung);
        clock.Advance(TimeSpan.FromMilliseconds(1));
        Assert.True(watchdog.Check());
        Assert.Equal([P], hung);
        Assert.False(watchdog.Check());
        Assert.Equal([P], hung);
    }

    /// <summary>
    /// A host ending now ends in a call while one runs, and not between two; CX5R (CX5 m1): once
    /// the watchdog caught a call past its limit, it ends in that call even after the call
    /// returned and the next one ran: the hang ends the host, so a signal meanwhile does not take
    /// the run for one that ended between two calls.
    /// </summary>
    [Fact]
    public void AHostEndsInACallTheWatchdogCaughtAfterItReturns()
    {
        var clock = new ManualClock();
        using var watchdog = new Watchdog(clock, _ => { });
        Assert.False(watchdog.EndsInACall);
        watchdog.Enter(P);
        Assert.True(watchdog.EndsInACall);
        watchdog.Leave();
        Assert.False(watchdog.EndsInACall);
        watchdog.Enter(P);
        clock.Advance(Watchdog.Limit + TimeSpan.FromMilliseconds(1));
        Assert.True(watchdog.Check());
        watchdog.Leave();
        Assert.Null(watchdog.InFlight);
        Assert.True(watchdog.EndsInACall);
        watchdog.Enter(L);
        watchdog.Leave();
        Assert.True(watchdog.EndsInACall);
    }

    [Fact]
    public void ACallThatReturnedIsNoHang()
    {
        var clock = new ManualClock();
        var hung = new List<string>();
        using var watchdog = new Watchdog(clock, hung.Add);
        watchdog.Enter(P);
        clock.Advance(TimeSpan.FromMilliseconds(50));
        watchdog.Leave();
        Assert.Null(watchdog.InFlight);
        clock.Advance(TimeSpan.FromSeconds(1));
        Assert.False(watchdog.Check());
        watchdog.Enter(P);
        clock.Advance(TimeSpan.FromMilliseconds(60));
        Assert.False(watchdog.Check(), "each call has the limit of its own");
        Assert.Empty(hung);
    }

    /// <summary>
    /// J-338: a generation's start (its entry and its opening) has a longer limit of its own, so
    /// that a cold start under a login's load is no hang; one that never returns still is.
    /// </summary>
    [Fact]
    public void AStartHasALongerLimitOfItsOwn()
    {
        Assert.Equal(TimeSpan.FromSeconds(1), Watchdog.StartLimit);
        var clock = new ManualClock();
        var hung = new List<string>();
        using var watchdog = new Watchdog(clock, hung.Add);
        watchdog.Enter(P, starting: true);
        clock.Advance(Watchdog.StartLimit);
        Assert.False(watchdog.Check());
        clock.Advance(TimeSpan.FromMilliseconds(1));
        Assert.True(watchdog.Check());
        Assert.Equal([P], hung);
    }

    [Fact]
    public void ItsThreadCatchesAHang()
    {
        var hung = new BlockingCollection<string>();
        using var watchdog = new Watchdog(TimeProvider.System, hung.Add, TimeSpan.FromMilliseconds(30));
        watchdog.Start(TimeSpan.FromMilliseconds(5));
        watchdog.Enter(P);
        Assert.True(hung.TryTake(out var hash, TimeSpan.FromSeconds(10)));
        Assert.Equal(P, hash);
    }

    [Fact]
    public void ItsThreadDoesNotPollWhileIdle()
    {
        var hung = new BlockingCollection<string>();
        using var watchdog = new Watchdog(TimeProvider.System, hung.Add, TimeSpan.FromMilliseconds(30));
        watchdog.Start(TimeSpan.FromMilliseconds(5));
        Assert.True(SpinWait.SpinUntil(() => watchdog.IsWaitingIdle, TimeSpan.FromSeconds(5)));

        Thread.Sleep(80);
        Assert.Equal(0, watchdog.ThreadChecks);
        Assert.Equal(0, watchdog.ThreadWakeups);
        Assert.True(watchdog.IsWaitingIdle);
        Assert.Empty(hung);

        // After a brief call finishes, the thread returns to idle waiting with 0 wakeups.
        long wakeupsBefore = watchdog.ThreadWakeups;
        watchdog.Enter(P);
        watchdog.Leave();
        Assert.True(SpinWait.SpinUntil(
            () => watchdog.ThreadWakeups > wakeupsBefore && watchdog.IsWaitingIdle,
            TimeSpan.FromSeconds(5)));

        long checksAfterReturn = watchdog.ThreadChecks;
        long wakeupsAfterReturn = watchdog.ThreadWakeups;
        Thread.Sleep(80);
        Assert.Equal(checksAfterReturn, watchdog.ThreadChecks);
        Assert.Equal(wakeupsAfterReturn, watchdog.ThreadWakeups);
        Assert.True(watchdog.IsWaitingIdle);
        Assert.Empty(hung);

        watchdog.Dispose();
        Assert.True(watchdog.WaitForThreadExit(TimeSpan.FromSeconds(5)));
    }

    [Fact]
    public void ShorterCallAfterLongerStartCallStillCatchesHangPromptly()
    {
        var hung = new BlockingCollection<string>();
        using var watchdog = new Watchdog(
            TimeProvider.System,
            hung.Add,
            limit: TimeSpan.FromMilliseconds(40),
            startLimit: TimeSpan.FromSeconds(10));
        watchdog.Start(TimeSpan.FromMilliseconds(5));

        watchdog.Enter(P, starting: true);
        Assert.True(SpinWait.SpinUntil(() => watchdog.IsWaitingTimed, TimeSpan.FromSeconds(5)));
        watchdog.Leave();

        watchdog.Enter(L, starting: false);
        Assert.True(hung.TryTake(out var hash, TimeSpan.FromSeconds(2)));
        Assert.Equal(L, hash);
        Assert.True(watchdog.WaitForThreadExit(TimeSpan.FromSeconds(5)));
    }

    [Fact]
    public void CleanDisposeFromIdleExitsThreadPromptly()
    {
        using var watchdog = new Watchdog(TimeProvider.System, _ => { });
        watchdog.Start(TimeSpan.FromMilliseconds(5));
        Assert.True(SpinWait.SpinUntil(() => watchdog.IsWaitingIdle, TimeSpan.FromSeconds(5)));

        watchdog.Dispose();
        Assert.True(watchdog.WaitForThreadExit(TimeSpan.FromSeconds(5)));
        // Idempotent second dispose.
        watchdog.Dispose();

        // Enter/Leave after Dispose preserves state queries without throwing.
        watchdog.Enter(P);
        Assert.Equal(P, watchdog.InFlight);
        Assert.True(watchdog.EndsInACall);
        watchdog.Leave();
        Assert.Null(watchdog.InFlight);
        Assert.False(watchdog.EndsInACall);

        // Disposing before Start must not spawn or leak a thread.
        using var disposedFirst = new Watchdog(TimeProvider.System, _ => { });
        disposedFirst.Dispose();
        disposedFirst.Start(TimeSpan.FromMilliseconds(5));
        Assert.False(disposedFirst.IsWaitingIdle);
        Assert.True(disposedFirst.WaitForThreadExit(TimeSpan.FromSeconds(1)));
    }

    [Fact]
    public void CleanDisposeFromActiveTimedWaitExitsThreadPromptly()
    {
        using var watchdog = new Watchdog(TimeProvider.System, _ => { }, limit: TimeSpan.FromSeconds(30));
        watchdog.Start(TimeSpan.FromMilliseconds(5));
        watchdog.Enter(P);
        Assert.True(SpinWait.SpinUntil(() => watchdog.IsWaitingTimed, TimeSpan.FromSeconds(5)));

        watchdog.Dispose();
        Assert.True(watchdog.WaitForThreadExit(TimeSpan.FromSeconds(2)));

        // Extreme timeout values (TimeSpan.MaxValue limit and zero period) clamp safely.
        using var extreme = new Watchdog(TimeProvider.System, _ => { }, limit: TimeSpan.MaxValue);
        extreme.Start(TimeSpan.Zero);
        extreme.Enter(P);
        Assert.True(SpinWait.SpinUntil(() => extreme.IsWaitingTimed, TimeSpan.FromSeconds(5)));
        extreme.Dispose();
        Assert.True(extreme.WaitForThreadExit(TimeSpan.FromSeconds(2)));
    }

    [Fact]
    public void ReentrantDisposeFromHungCallbackDoesNotDeadlock()
    {
        var hung = new BlockingCollection<string>();
        Watchdog? watchdog = null;
        watchdog = new Watchdog(
            TimeProvider.System,
            hash =>
            {
                watchdog!.Dispose();
                hung.Add(hash);
            },
            limit: TimeSpan.FromMilliseconds(20));
        using (watchdog)
        {
            watchdog.Start(TimeSpan.FromMilliseconds(5));
            watchdog.Enter(P);
            Assert.True(hung.TryTake(out var caught, TimeSpan.FromSeconds(5)));
            Assert.Equal(P, caught);
            Assert.True(watchdog.WaitForThreadExit(TimeSpan.FromSeconds(5)));
        }
    }

    [Fact]
    public void CustomClockThreadWaitsIdleAndCatchesHangWhenAdvanced()
    {
        var clock = new AtomicClock();
        var hung = new BlockingCollection<string>();
        using var watchdog = new Watchdog(clock, hung.Add, limit: TimeSpan.FromMilliseconds(100));
        watchdog.Start(TimeSpan.FromMilliseconds(5));
        Assert.True(SpinWait.SpinUntil(() => watchdog.IsWaitingIdle, TimeSpan.FromSeconds(5)));

        Thread.Sleep(50);
        Assert.Equal(0, watchdog.ThreadChecks);
        Assert.Equal(0, watchdog.ThreadWakeups);

        watchdog.Enter(P);
        Assert.True(SpinWait.SpinUntil(() => watchdog.IsWaitingTimed, TimeSpan.FromSeconds(5)));
        Assert.Empty(hung);

        clock.Advance(TimeSpan.FromMilliseconds(101));
        Assert.True(hung.TryTake(out var hash, TimeSpan.FromSeconds(5)));
        Assert.Equal(P, hash);
        Assert.True(watchdog.WaitForThreadExit(TimeSpan.FromSeconds(5)));
    }

    [Fact]
    public void CheckCatchingAHangWakesAndExitsRunningThread()
    {
        var clock = new AtomicClock();
        var hung = new BlockingCollection<string>();
        using var watchdog = new Watchdog(clock, hung.Add, limit: TimeSpan.FromMilliseconds(100));
        // Long polling period ensures Check()'s PulseAll wakes the thread rather than the timer.
        watchdog.Start(TimeSpan.FromSeconds(30));
        watchdog.Enter(P);
        Assert.True(SpinWait.SpinUntil(() => watchdog.IsWaitingTimed, TimeSpan.FromSeconds(5)));

        clock.Advance(TimeSpan.FromMilliseconds(101));
        Assert.True(watchdog.Check());
        Assert.Equal([P], hung);
        Assert.True(watchdog.WaitForThreadExit(TimeSpan.FromSeconds(2)));
    }

    sealed class AtomicClock : TimeProvider
    {
        long _ticks;

        public override long TimestampFrequency => TimeSpan.TicksPerSecond;

        public override long GetTimestamp() => Interlocked.Read(ref _ticks);

        public void Advance(TimeSpan by) => Interlocked.Add(ref _ticks, by.Ticks);
    }
}
