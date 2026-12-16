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
}
