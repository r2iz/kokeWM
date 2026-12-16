// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// kokeWM's hover notice (stage 5, the fourth amendment of its freeze candidate; judgment-log
/// 147): the window under the pointer as the policy's event, whose pointer the world takes,
/// heard by a session of stage 5 alone; the SDK's handler of it, and FocusFollowsMouse, which
/// gives that window the focus as Sway's focus_follows_mouse yes or always does.
/// </summary>
public class PointerHoverTests
{
    static PolicyContext Stage(uint version, TextWriter? log = null) => new() { ProtocolVersion = version, Log = log ?? TextWriter.Null };

    static Event.PointerHover Over(uint? window, HoverCause cause) => new(window is { } n ? Id(n) : null, cause);

    static W.Event Hover(uint? window, W.HoverCause cause, double x = 0, double y = 0) => new()
    {
        PointerHover = new W.PointerHover
        {
            Window = window is { } index ? new W.PolicyWindowId { Index = index, Generation = 2 } : null,
            Cause = cause,
            Pointer = new W.Point { X = x, Y = y },
        },
    };

    /// <summary>
    /// Each cause, with a window and without, is the SDK's event; a cause this host does not know
    /// (and UNSPECIFIED, which kokeWM never sends) drops it, as an unknown kind of event is.
    /// </summary>
    [Fact]
    public void KokeWmsHoverIsThePolicysEvent()
    {
        (W.HoverCause Wire, HoverCause Sdk)[] causes =
        [
            (W.HoverCause.Motion, HoverCause.Motion),
            (W.HoverCause.Scene, HoverCause.Scene),
            (W.HoverCause.MotionUnfocused, HoverCause.MotionUnfocused),
        ];
        foreach (var (wire, cause) in causes)
        {
            Assert.Equal(new Event.PointerHover(new WindowId(7, 2), cause), WireMapping.ToSdk(Hover(7, wire)));
            Assert.Equal(new Event.PointerHover(null, cause), WireMapping.ToSdk(Hover(null, wire)));
        }
        Assert.Null(WireMapping.ToSdk(Hover(7, W.HoverCause.Unspecified)));
        Assert.Null(WireMapping.ToSdk(Hover(7, (W.HoverCause)99)));
    }

    /// <summary>
    /// A hover carries where the pointer is (ADR-022 decision 7), over a window or none: the world
    /// the policy is told it with has the pointer there.
    /// </summary>
    [Fact]
    public void AHoverSaysWhereThePointerIs()
    {
        Assert.Equal(new Point(12.5, 40), WireMapping.PointerOf(Hover(3, W.HoverCause.Motion, 12.5, 40)));
        Assert.Equal(new Point(-8, 1200), WireMapping.PointerOf(Hover(null, W.HoverCause.Scene, -8, 1200)));
    }

    /// <summary>
    /// A session of stage 5 hears a hover; one of a lower stage, which kokeWM never sends one, reads
    /// none (warned of once).
    /// </summary>
    [Fact]
    public void OnlyASessionOfStage5HearsAHover()
    {
        var e = Hover(3, W.HoverCause.Motion);
        Assert.True(new TierGate(5, TextWriter.Null, "host").Hears(e));
        foreach (uint version in new uint[] { 4, 3, 2 })
        {
            var log = new StringWriter();
            var gate = new TierGate(version, log, "host");
            Assert.False(gate.Hears(e), $"version {version}");
            Assert.False(gate.Hears(Hover(null, W.HoverCause.Scene)), $"version {version}");
            Assert.Contains("PointerHover (from kokeWM)", Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries)));
        }
    }

    /// <summary>
    /// Sway's yes: a motion onto another window focuses it; always: a motion within a window that
    /// does not have the focus does too. A change of the scene under a still pointer, or no window,
    /// focuses nothing.
    /// </summary>
    [Theory]
    [InlineData(FocusFollowsMouseMode.Yes, HoverCause.Motion, true)]
    [InlineData(FocusFollowsMouseMode.Yes, HoverCause.MotionUnfocused, false)]
    [InlineData(FocusFollowsMouseMode.Yes, HoverCause.Scene, false)]
    [InlineData(FocusFollowsMouseMode.Always, HoverCause.Motion, true)]
    [InlineData(FocusFollowsMouseMode.Always, HoverCause.MotionUnfocused, true)]
    [InlineData(FocusFollowsMouseMode.Always, HoverCause.Scene, false)]
    public void FocusFollowsMouseFocusesAsSwaysYesOrAlways(FocusFollowsMouseMode mode, HoverCause cause, bool focuses)
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(mode).Build();
        var world = DeskWith(1, 2);
        Command[] expected = focuses ? [Focus(2)] : [];
        Assert.Equal(expected, policy.Notify(world, Over(2, cause)));
        Assert.Empty(policy.Notify(world, Over(null, cause)));
    }

    /// <summary>
    /// Of the windows under the pointer, a shown one without the focus takes it; the focused one, a
    /// minimized one, one the policy hid, one its workspace hides and one not in the world do not.
    /// </summary>
    [Fact]
    public void FocusFollowsMouseLeavesTheFocusedTheHiddenAndTheMinimizedWindowsAlone()
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Always).Build();
        var world = DeskWith(1, 2, 3, 4, 5);
        world = Edited(world, 2, w => w with { Minimized = true });
        world = Edited(world, 3, w => w with { HiddenByPolicy = true });
        world = Edited(world, 4, w => w with { Group = new GroupId(2) }) with
        {
            Groups = [new GroupDecl { Id = new GroupId(1) }, new GroupDecl { Id = new GroupId(2) }],
            Outputs = [.. world.Outputs.Select(o => o with { ActiveGroup = new GroupId(1) })],
        };
        Assert.True(world.HiddenByGroup(In(world, 4)));
        foreach (var cause in new[] { HoverCause.Motion, HoverCause.MotionUnfocused })
            Assert.True(policy.Notify(world, Over(1, cause)).Count == 0, $"window 1, {cause}");
        Assert.Equal(new[] { Focus(5) }, policy.Notify(world, Over(5, HoverCause.Motion)));
        foreach (var cause in new[] { HoverCause.Motion, HoverCause.MotionUnfocused })
        {
            foreach (uint n in new uint[] { 2, 3, 4, 9 })
                Assert.True(policy.Notify(world, Over(n, cause)).Count == 0, $"window {n}, {cause}");
        }
    }

    /// <summary>
    /// A world can lag behind the policy's answers (judgment-log 151, HOVER#1): kokeWM may tell a
    /// motion back onto the focused window before it applies the focus asked for the motion before.
    /// While that hover focus is in flight, the focused window is focused again, once; it is not
    /// repeated while the world still shows the focus on it.
    /// </summary>
    [Theory]
    [InlineData(FocusFollowsMouseMode.Yes)]
    [InlineData(FocusFollowsMouseMode.Always)]
    public void FocusFollowsMouseFocusesTheFocusedWindowAgainWhileItsHoverFocusIsInFlight(FocusFollowsMouseMode mode)
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(mode).Build();
        var world = DeskWith(1, 2);
        Assert.Equal(new[] { Focus(2) }, policy.Notify(world, Over(2, HoverCause.Motion)));
        Assert.Equal(new[] { Focus(1) }, policy.Notify(world, Over(1, HoverCause.Motion)));
        Assert.Empty(policy.Notify(world, Over(1, HoverCause.Motion)));
    }

    /// <summary>With raise, the window focused again while a hover focus is in flight is raised again too.</summary>
    [Fact]
    public void FocusFollowsMouseRaisesTheFocusedWindowAgainWhileItsHoverFocusIsInFlight()
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes, raise: true).Build();
        var world = DeskWith(1, 2);
        Assert.Equal(new[] { Raise(2), Focus(2) }, policy.Notify(world, Over(2, HoverCause.Motion)));
        Assert.Equal(new[] { Raise(1), Focus(1) }, policy.Notify(world, Over(1, HoverCause.Motion)));
        Assert.Empty(policy.Notify(world, Over(1, HoverCause.Motion)));
    }

    /// <summary>
    /// The focus the handler asked for last is not asked for again while a world shows it, nor
    /// while the pointer stays in that window. A new policy (a new generation) starts with nothing
    /// asked, and leaves the focused window alone.
    /// </summary>
    [Fact]
    public void FocusFollowsMouseDoesNotRepeatTheFocusItAskedForLast()
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes).Build();
        var world = DeskWith(1, 2);
        Assert.Equal(new[] { Focus(2) }, policy.Notify(world, Over(2, HoverCause.Motion)));
        var focused2 = world with { WindowFocus = Id(2) };
        Assert.Empty(policy.Notify(focused2, Over(2, HoverCause.Motion)));
        Assert.Equal(new[] { Focus(1) }, policy.Notify(focused2, Over(1, HoverCause.Motion)));
        Assert.Empty(policy.Notify(world, Over(1, HoverCause.Motion)));
        var fresh = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes).Build();
        Assert.Empty(fresh.Notify(world, Over(1, HoverCause.Motion)));
    }

    /// <summary>Before the handler has asked for a focus, a window already in front is focused and not raised, as before.</summary>
    [Fact]
    public void FocusFollowsMouseRaisesAWindowInFrontNoMoreThanToday()
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes, raise: true).Build();
        var world = DeskWith(2, 1) with { WindowFocus = Id(1) };
        Assert.Equal(new[] { Focus(2) }, policy.Notify(world, Over(2, HoverCause.Motion)));
    }

    /// <summary>
    /// While a hover focus is in flight the world's stacking may be stale too: the next window is
    /// raised even when that world shows it in front, so that the window raised before does not
    /// stay above the focused one.
    /// </summary>
    [Fact]
    public void FocusFollowsMouseRaisesTheNextWindowWhileAnotherHoverFocusIsInFlight()
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes, raise: true).Build();
        var world = DeskWith(3, 1, 2) with { WindowFocus = Id(1) };
        Assert.Equal(new[] { Raise(2), Focus(2) }, policy.Notify(world, Over(2, HoverCause.Motion)));
        Assert.Equal(new[] { Raise(3), Focus(3) }, policy.Notify(world, Over(3, HoverCause.Motion)));
    }

    /// <summary>
    /// A world that shows the focus the handler asked for last may still be stale: here every
    /// notice comes in the same world, so the raise of window 1 has not landed in it either. The
    /// crossing back onto window 2 raises it again (judgment-log 151, the CP1 review's B1).
    /// </summary>
    [Fact]
    public void FocusFollowsMouseRaisesAgainInAStaleWorldThatShowsItsLastHoverFocus()
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes, raise: true).Build();
        var world = DeskWith(2, 1) with { WindowFocus = Id(1) };
        Assert.Equal(new[] { Focus(2) }, policy.Notify(world, Over(2, HoverCause.Motion)));
        Assert.Equal(new[] { Raise(1), Focus(1) }, policy.Notify(world, Over(1, HoverCause.Motion)));
        Assert.Equal(new[] { Raise(2), Focus(2) }, policy.Notify(world, Over(2, HoverCause.Motion)));
    }

    /// <summary>
    /// A world that shows an earlier hover focus applied while a later one is still in flight:
    /// the window the pointer is in is focused again, so that the later focus does not stay
    /// (judgment-log 151, the CP1 review's B1).
    /// </summary>
    [Fact]
    public void FocusFollowsMouseFocusesAgainWhenAWorldShowsAnEarlierHoverFocus()
    {
        var policy = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes).Build();
        var world = DeskWith(1, 2, 3);
        Assert.Equal(new[] { Focus(2) }, policy.Notify(world, Over(2, HoverCause.Motion)));
        Assert.Equal(new[] { Focus(1) }, policy.Notify(world, Over(1, HoverCause.Motion)));
        Assert.Empty(policy.Notify(world, Over(null, HoverCause.Motion)));
        var focused2 = world with { WindowFocus = Id(2) };
        Assert.Equal(new[] { Focus(2) }, policy.Notify(focused2, Over(2, HoverCause.Motion)));
    }

    [Fact]
    public void FocusFollowsMouseRaisesThenFocusesWhenAsked()
    {
        var world = DeskWith(1, 2);
        var raising = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes, raise: true).Build();
        Assert.Equal(new[] { Raise(2), Focus(2) }, raising.Notify(world, Over(2, HoverCause.Motion)));
        var focusing = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes).Build();
        Assert.Equal(new[] { Focus(2) }, focusing.Notify(world, Over(2, HoverCause.Motion)));
    }

    /// <summary>Before stage 5 kokeWM tells no hover: the log says that the focus follows clicks, once, and nothing is registered.</summary>
    [Fact]
    public void BelowStage5FocusFollowsMouseSaysSoAndDoesNothing()
    {
        var log = new StringWriter();
        var policy = new PolicyBuilder(Stage(4, log)).FocusFollowsMouse(FocusFollowsMouseMode.Always).Build();
        var said = Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries));
        Assert.Contains("focus follows the mouse needs stage 5 of the contract; kokeWM chose stage 4", said);
        Assert.Empty(policy.Notify(DeskWith(1, 2), Over(2, HoverCause.Motion)));
    }

    [Fact]
    public void OnPointerHoverHearsEveryHover()
    {
        List<Event.PointerHover> heard = [];
        var policy = new PolicyBuilder(Stage(5)).OnPointerHover((_, e) => heard.Add(e)).Build();
        Event.PointerHover[] told = [Over(2, HoverCause.Motion), Over(null, HoverCause.Scene), Over(2, HoverCause.MotionUnfocused), Over(2, HoverCause.Scene)];
        foreach (var e in told) Assert.Empty(policy.Notify(DeskWith(1, 2), e));
        Assert.Equal(told, heard);
    }

    /// <summary>A policy's focus follows the mouse one way: a second FocusFollowsMouse is refused, in any stage, and the first holds.</summary>
    [Fact]
    public void FocusFollowsMouseIsGivenOnce()
    {
        foreach (uint version in new uint[] { 5, 4 })
        {
            var builder = new PolicyBuilder(Stage(version)).FocusFollowsMouse(FocusFollowsMouseMode.Yes);
            Assert.Throws<InvalidOperationException>(() => builder.FocusFollowsMouse(FocusFollowsMouseMode.Always));
        }
        var first = new PolicyBuilder(Stage(5)).FocusFollowsMouse(FocusFollowsMouseMode.Yes);
        Assert.Throws<InvalidOperationException>(() => first.FocusFollowsMouse(FocusFollowsMouseMode.Always));
        var policy = first.Build();
        Assert.Equal(new[] { Focus(2) }, policy.Notify(DeskWith(1, 2), Over(2, HoverCause.Motion)));
        Assert.Empty(policy.Notify(DeskWith(1, 2), Over(2, HoverCause.MotionUnfocused)));
    }

    /// <summary>A built policy takes no FocusFollowsMouse, in any stage.</summary>
    [Fact]
    public void FocusFollowsMouseIsRefusedOnceBuilt()
    {
        foreach (uint version in new uint[] { 5, 4 })
        {
            var builder = new PolicyBuilder(Stage(version));
            builder.Build();
            Assert.Throws<InvalidOperationException>(() => builder.FocusFollowsMouse(FocusFollowsMouseMode.Yes));
        }
    }

    /// <summary>
    /// While the window cycle goes (its modifiers held), a motion focuses nothing: the cycle keeps
    /// the window it is on; once the modifiers are up, a motion focuses again. The builder's order
    /// does not matter.
    /// </summary>
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void FocusFollowsMouseWaitsForTheWindowCycleToEnd(bool focusFirst)
    {
        var builder = new PolicyBuilder(Stage(5));
        if (focusFirst) builder.FocusFollowsMouse(FocusFollowsMouseMode.Yes);
        builder.CycleWindows("Alt+Tab", "Alt+Shift+Tab");
        if (!focusFirst) builder.FocusFollowsMouse(FocusFollowsMouseMode.Yes);
        var policy = builder.Build();
        var world = DeskWith(1, 2, 3);
        var step = Assert.IsType<Reply.Run>(policy.Decide(world, new Request.Binding(1)).Reply);
        Assert.Equal(new[] { Raise(2), Focus(2) }, step.Commands);
        var cycling = world with { Stack = [Id(2), Id(1), Id(3)], WindowFocus = Id(2) };
        Assert.Empty(policy.Notify(cycling, Over(3, HoverCause.Motion)));
        Assert.Empty(policy.Notify(cycling, new Event.ModifiersReleased()));
        Assert.Equal(new[] { Focus(3) }, policy.Notify(cycling, Over(3, HoverCause.Motion)));
    }
}
