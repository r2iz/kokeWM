// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;

namespace Koke.Policy.Tests;

/// <summary><see cref="Changes"/> sends only the commands that change the world.</summary>
public class ChangesTests
{
    [Fact]
    public void ACommandThatChangesNothingIsNotSent()
    {
        var world = DeskWith(1, 2);
        var changes = new Changes(world)
            .Focus(Id(1))
            .Raise(Id(1))
            .Lower(Id(2))
            .Show(Id(1))
            .Unminimize(Id(2))
            .SetState(Id(1), WindowState.Normal)
            .Place(Id(2), R(100, 100, 400, 300))
            .Move(Id(1), 0, 0);
        Assert.Empty(changes.Commands);
    }

    [Fact]
    public void ACommandThatChangesTheWorldIsSentInOrder()
    {
        var world = DeskWith(1, 2);
        var changes = new Changes(world)
            .Raise(Id(2))
            .Focus(Id(2))
            .Hide(Id(1))
            .Minimize(Id(1))
            .SetState(Id(2), WindowState.Maximized)
            .Place(Id(1), R(5, 6, 7, 8))
            .Lower(Id(2));
        Assert.Equal([
            Raise(2),
            Focus(2),
            Visible(1, false),
            Minimized(1, true),
            State(2, WindowState.Maximized),
            Place(1, R(5, 6, 7, 8)),
            Lower(2),
        ], changes.Commands);
    }

    [Fact]
    public void EachCommandIsWeighedAgainstTheWorldAsTheEarlierOnesLeftIt()
    {
        var world = DeskWith(1, 2);
        var changes = new Changes(world).Raise(Id(2)).Raise(Id(2)).Focus(Id(2)).Focus(Id(2)).Raise(Id(1));
        Assert.Equal([Raise(2), Focus(2), Raise(1)], changes.Commands);
        Assert.Equal([Id(1), Id(2)], changes.World.Stack);
        Assert.Equal(Id(2), changes.World.WindowFocus);
    }

    [Fact]
    public void TheWorldGivenIsLeftAsItWas()
    {
        var world = DeskWith(1, 2);
        var before = world with { };
        var changes = new Changes(world).Raise(Id(2)).Minimize(Id(1)).Move(Id(2), 50, 60);
        Assert.Equal(before, world);
        Assert.NotEqual(world, changes.World);
        Assert.True(In(changes.World, 1).Minimized);
        Assert.Equal(R(50, 60, 400, 300), In(changes.World, 2).Rect);
    }

    /// <summary>
    /// As kokeWM does: coordinates take no window to a virtual output, whose picture others see; one that is on it
    /// stays on it while it is over it.
    /// </summary>
    [Fact]
    public void APlaceTakesNoWindowToAVirtualOutput()
    {
        var world = DeskWith(1);
        var shared = world.Outputs[1] with { Identity = new HeadIdentity { Make = "kokeWM", Model = "Virtual", Connector = "VIRTUAL-1" } };
        world = world with { Outputs = [world.Outputs[0], shared] };

        var changes = new Changes(world).Place(Id(1), R(1800, 0, 400, 300));
        Assert.Equal(0u, In(changes.World, 1).Output?.Value);
        changes.Place(Id(1), R(2000, 0, 400, 300));
        Assert.Null(In(changes.World, 1).Output);

        var sent = In(world, 1) with { Rect = R(2000, 0, 400, 300), Output = shared.Id };
        changes = new Changes(world with { Windows = [sent] }).Place(Id(1), R(1800, 0, 400, 300));
        Assert.Equal(shared.Id, In(changes.World, 1).Output);
        changes.Place(Id(1), R(100, 0, 400, 300));
        Assert.Equal(0u, In(changes.World, 1).Output?.Value);
        changes.Place(Id(1), R(2000, 0, 400, 300));
        Assert.Null(In(changes.World, 1).Output);
    }

    /// <summary>As kokeWM does: a window is on the output it overlaps most.</summary>
    [Fact]
    public void APlacedWindowIsOnTheOutputItOverlapsMost()
    {
        var changes = new Changes(DeskWith(1)).Place(Id(1), R(1800, 0, 400, 300));
        Assert.Equal(1u, In(changes.World, 1).Output?.Value);
        changes.Place(Id(1), R(1700, 0, 400, 300));
        Assert.Equal(0u, In(changes.World, 1).Output?.Value);
        changes.Place(Id(1), R(-900, 0, 400, 300));
        Assert.Null(In(changes.World, 1).Output);
    }

    /// <summary>
    /// As kokeWM does (m7 dog2): a window placed onto its home monitor (output 1 shows DP-1) is
    /// home, and has no home from there on, wherever it was before.
    /// </summary>
    [Fact]
    public void APlaceOntoItsHomeMonitorDropsTheHome()
    {
        var home = new Home(Head("DP-1"), R(2000, 100, 400, 300));
        var there = Edited(DeskWith(1), 1, w => w with { Rect = R(2100, 0, 400, 300), Output = new OutputId(1), Home = home });
        Assert.Null(In(new Changes(there).Place(Id(1), R(2000, 100, 400, 300)).World, 1).Home);
        var away = Edited(DeskWith(1), 1, w => w with { Home = home });
        Assert.Null(In(new Changes(away).Place(Id(1), home.Rect).World, 1).Home);
    }

    /// <summary>
    /// As kokeWM does (m7 dog2): a place that leaves a window on the output it is on keeps its
    /// home, whether its home monitor is away (DP-7) or back (DP-1); so does one that puts it on
    /// no output.
    /// </summary>
    [Fact]
    public void APlaceOnTheOutputTheWindowIsOnKeepsTheHome()
    {
        foreach (var head in new[] { "DP-7", "DP-1" })
        {
            var home = new Home(Head(head), R(0, 0, 10, 10));
            var changes = new Changes(Edited(DeskWith(1), 1, w => w with { Home = home }))
                .Place(Id(1), R(300, 200, 400, 300))
                .Place(Id(1), R(0, 30, 1920, 1050));
            Assert.Equal(home, In(changes.World, 1).Home);
            Assert.Equal(home, In(changes.Place(Id(1), R(-900, 0, 400, 300)).World, 1).Home);
        }
    }

    /// <summary>
    /// As kokeWM does (m7 dog2, the user's answer: one moved by hand onto another screen does not
    /// go back): a place onto another output than the one the window is on drops its home.
    /// </summary>
    [Fact]
    public void APlaceOntoAnotherOutputDropsTheHome()
    {
        var world = Edited(DeskWith(1), 1, w => w with { Home = new Home(Head("DP-7"), R(0, 0, 10, 10)) });
        var changes = new Changes(world).Place(Id(1), R(1800, 0, 400, 300));
        Assert.Equal(1u, In(changes.World, 1).Output?.Value);
        Assert.Null(In(changes.World, 1).Home);
    }

    [Fact]
    public void MoveKeepsTheWindowsSize()
    {
        var changes = new Changes(DeskWith(1)).Move(Id(1), 20, 30);
        Assert.Equal([Place(1, R(20, 30, 400, 300))], changes.Commands);
    }

    [Fact]
    public void PresentShowsRaisesAndFocusesWhatItMust()
    {
        var world = Edited(Edited(DeskWith(1, 2, 3), 2, w => w with { Minimized = true }), 3, w => w with { HiddenByPolicy = true });
        Assert.Equal([Minimized(2, false), Raise(2), Focus(2)], new Changes(world).Present(Id(2)).Commands);
        Assert.Equal([Visible(3, true), Raise(3), Focus(3)], new Changes(world).Present(Id(3)).Commands);
        Assert.Empty(new Changes(world).Present(Id(1)).Commands);
    }

    [Fact]
    public void ToggleStateGoesBackToNormalFromTheState()
    {
        var world = DeskWith(1);
        var changes = new Changes(world).ToggleState(Id(1), WindowState.Fullscreen);
        Assert.Equal([State(1, WindowState.Fullscreen)], changes.Commands);
        changes.ToggleState(Id(1), WindowState.Fullscreen);
        Assert.Equal([State(1, WindowState.Fullscreen), State(1, WindowState.Normal)], changes.Commands);
    }

    /// <summary>A toggle carries its transition either way (judgment-log 129, J-8935: a fullscreen key that cross-fades).</summary>
    [Fact]
    public void ToggleStateCarriesItsTransitionBothWays()
    {
        var crossfade = Transition.Crossfade(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle);
        var changes = new Changes(DeskWith(1)).ToggleState(Id(1), WindowState.Fullscreen, crossfade);
        changes.ToggleState(Id(1), WindowState.Fullscreen, crossfade);
        Assert.Equal(
            [
                new Command.SetState(Id(1), WindowState.Fullscreen) { Transition = crossfade },
                new Command.SetState(Id(1), WindowState.Normal) { Transition = crossfade },
            ],
            changes.Commands);
    }

    /// <summary>kokeWM moves the focus off a window it minimizes or hides, to a window the policy cannot tell.</summary>
    [Fact]
    public void AfterTheFocusedWindowIsMinimizedOrHiddenAFocusIsSentAgain()
    {
        var world = DeskWith(1, 2);
        Assert.Equal([Minimized(1, true), Minimized(1, false), Focus(1)],
            new Changes(world).Minimize(Id(1)).Unminimize(Id(1)).Focus(Id(1)).Commands);
        Assert.Equal([Visible(1, false), Visible(1, true), Focus(1)],
            new Changes(world).Hide(Id(1)).Show(Id(1)).Focus(Id(1)).Commands);
        Assert.Null(new Changes(world).Minimize(Id(1)).World.WindowFocus);
        Assert.Equal(Id(1), new Changes(world).Minimize(Id(2)).World.WindowFocus);
    }

    /// <summary>kokeWM refuses to focus a window that is not shown.</summary>
    [Fact]
    public void AMinimizedOrHiddenWindowIsNotFocused()
    {
        var world = Edited(Edited(DeskWith(1, 2, 3), 2, w => w with { Minimized = true }), 3, w => w with { HiddenByPolicy = true });
        Assert.Empty(new Changes(world).Focus(Id(2)).Focus(Id(3)).Commands);
    }

    [Fact]
    public void ACommandOnAWindowThatIsNotInTheWorldIsNotSent()
    {
        var changes = new Changes(DeskWith(1))
            .Focus(Id(7)).Raise(Id(7)).Hide(Id(7)).Minimize(Id(7)).Place(Id(7), R(0, 0, 1, 1)).Close(Id(7)).CancelInteractive(Id(7));
        Assert.Empty(changes.Commands);
    }

    [Fact]
    public void CloseCancelAndSpawnAreAlwaysSent()
    {
        var changes = new Changes(DeskWith(1)).Close(Id(1)).Close(Id(1)).CancelInteractive(Id(1)).Spawn("foot", "-e", "true");
        Assert.Equal([
            new Command.Close(Id(1)),
            new Command.Close(Id(1)),
            new Command.CancelInteractive(Id(1)),
            new Command.Spawn(["foot", "-e", "true"]),
        ], changes.Commands);
        Assert.Throws<ArgumentException>(() => new Changes(DeskWith()).Spawn());
    }

    /// <summary>
    /// As kokeWM keeps the stack (its wm::Stack, S6b): a dialog stays right in front of its parent
    /// whichever of the two is raised or lowered, and a command that leaves the stack as it is is
    /// not sent.
    /// </summary>
    [Fact]
    public void ADialogStaysRightInFrontOfItsParent()
    {
        var world = Edited(DeskWith(3, 1, 2), 3, w => w with { Parent = Id(1) });
        var changes = new Changes(world).Raise(Id(2));
        Assert.Equal([Id(2), Id(3), Id(1)], changes.World.Stack);
        changes.Raise(Id(1));
        Assert.Equal([Id(3), Id(1), Id(2)], changes.World.Stack);
        changes.Raise(Id(3)).Raise(Id(1)).Lower(Id(3));
        Assert.Equal([Id(3), Id(1), Id(2)], changes.World.Stack);
        changes.Lower(Id(1));
        Assert.Equal([Id(2), Id(3), Id(1)], changes.World.Stack);
        Assert.Equal([Raise(2), Raise(1), Lower(1)], changes.Commands);
    }

    /// <summary>A family of dialogs of dialogs stays together, as kokeWM keeps it.</summary>
    [Fact]
    public void AFamilyOfDialogsStaysTogether()
    {
        var world = DeskWith(5, 4, 3, 1, 2);
        world = Edited(world, 3, w => w with { Parent = Id(1) });
        world = Edited(world, 4, w => w with { Parent = Id(3) });
        world = Edited(world, 5, w => w with { Parent = Id(3) });
        var changes = new Changes(world).Raise(Id(2)).Raise(Id(4));
        Assert.Equal([Id(4), Id(5), Id(3), Id(1), Id(2)], changes.World.Stack);
        changes.Lower(Id(4));
        Assert.Equal([Id(5), Id(4), Id(3), Id(1), Id(2)], changes.World.Stack);
        changes.Raise(Id(2)).Raise(Id(1));
        Assert.Equal([Id(5), Id(4), Id(3), Id(1), Id(2)], changes.World.Stack);
    }

    /// <summary>Parents that come back round count as none, as in kokeWM: no window is lost.</summary>
    [Fact]
    public void ParentsThatComeBackRoundCountAsNone()
    {
        var world = DeskWith(3, 2, 1);
        world = Edited(world, 1, w => w with { Parent = Id(2) });
        world = Edited(world, 2, w => w with { Parent = Id(1) });
        world = Edited(world, 3, w => w with { Parent = Id(3) });
        var changes = new Changes(world).Raise(Id(1)).Lower(Id(3));
        Assert.Equal([Id(1), Id(2), Id(3)], changes.World.Stack);
    }

    [Fact]
    public void AWindowMissingFromTheStackIsRaised()
    {
        var world = Adding(DeskWith(1), Window(2, R(0, 0, 10, 10)), stacked: false);
        Assert.Equal([Raise(2)], new Changes(world).Raise(Id(2)).Commands);
    }
}
