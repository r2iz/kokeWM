// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Default;
using Koke.Policy.Wire.V1;
using static Koke.Policy.Tests.Worlds;
using IPolicy = Koke.Policy.Sdk.IPolicy;
using PolicyBuilder = Koke.Policy.Sdk.PolicyBuilder;
using Sdk = Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>
/// The default policy's workspaces (m2-plan decision 6 (a), Wayfire's): a grid of 4 × 3 on each
/// output, one shown at a time, the others' windows hidden; Ctrl+Mod+arrows show another on the
/// output under the pointer, Ctrl+Shift+Mod+arrows take the focused window along.
/// </summary>
public class WorkspaceTests
{
    /// <summary>
    /// The default policy, and kokeWM's world as kokeWM keeps it: the commands applied, the
    /// events told. <see cref="Press"/> and <see cref="Tell"/> answer the commands but the tags
    /// (<see cref="Sent"/> has them all).
    /// </summary>
    sealed class Desktop(World world)
    {
        public IPolicy Policy { get; } = DefaultPolicy.Create(new Sdk.PolicyContext());
        public World World { get; } = world;

        /// <summary>Every command of the last press or event, the tags too.</summary>
        public List<Command> Sent { get; private set; } = [];

        /// <summary>The windows not hidden by the policy.</summary>
        public uint[] Shown => [.. World.Windows.Where(w => !w.HiddenByPolicy).Select(w => w.Id.Index).Order()];

        /// <summary>The tag of window <paramref name="n"/>, as kokeWM keeps it.</summary>
        public string Tag(uint n) => In(World, n).Tag;

        /// <summary>A new default policy on this world, as after the policy's process restarted.</summary>
        public Desktop Restarted() => new(World);

        public List<Command> Press(string keys)
        {
            uint callback = Policy.Opening().Single().SetBindings.Bindings.Single(b => b.Spec == keys).Action.Callback.Value;
            var reply = Policy.Decide(World, Binding(callback));
            Assert.Equal(Reply.KindOneofCase.Commands, reply.KindCase);
            Assert.Empty(Policy.TakeCommands());
            Apply(World, reply.Commands.Commands_);
            Sent = [.. reply.Commands.Commands_];
            return Untagged(Sent);
        }

        public List<Command> Tell(Event e)
        {
            Sent = [.. Policy.Notify(World, e)];
            Apply(World, Sent);
            return Untagged(Sent);
        }

        /// <summary>A new window <paramref name="n"/> at <paramref name="at"/>, in front with the focus.</summary>
        public List<Command> Map(uint n, Rect at)
        {
            var window = Window(n, at);
            window.Output = OutputOf(World, at);
            World.Windows.Add(window);
            World.Stack.Insert(0, Id(n));
            World.WindowFocus = Id(n);
            return Tell(new Event { WindowMapped = window.Clone() });
        }

#pragma warning disable CS0612 // version 1's world says where the pointer is
        public void PointAt(double x, double y) => World.Pointer = new Point { X = x, Y = y };
#pragma warning restore CS0612
    }

    // On the first output of Desk(), and on its second.
    static Rect Left(uint n) => R(10 * n, 40 + 10 * n, 400, 300);

    static Rect Right(uint n) => R(1920 + 10 * n, 40 + 10 * n, 400, 300);

    /// <summary>
    /// One window on each workspace of the first output: window 1 + column + 4 × row; the first
    /// workspace shown again.
    /// </summary>
    static Desktop Grid()
    {
        var desk = new Desktop(Desk());
        uint n = 1;
        for (int row = 0; row < 3; row++)
        {
            for (int column = 0; column < 4; column++)
            {
                desk.Map(n, Left(n));
                n++;
                if (column < 3) desk.Press("Ctrl+Mod+Right");
            }
            if (row == 2) break;
            for (int column = 3; column > 0; column--) desk.Press("Ctrl+Mod+Left");
            desk.Press("Ctrl+Mod+Down");
        }
        foreach (var keys in new[] { "Up", "Up", "Left", "Left", "Left" }) desk.Press($"Ctrl+Mod+{keys}");
        Assert.Equal([1u], desk.Shown);
        return desk;
    }

    [Theory]
    [InlineData("", 1)]
    [InlineData("Right", 2)]
    [InlineData("Right Right Right", 4)]
    [InlineData("Right Right Right Right", 4)]
    [InlineData("Left", 1)]
    [InlineData("Up", 1)]
    [InlineData("Down", 5)]
    [InlineData("Down Down", 9)]
    [InlineData("Down Down Down", 9)]
    [InlineData("Down Right Up", 2)]
    [InlineData("Right Right Down Down Right Left Up", 7)]
    public void CtrlModArrowsShowTheWorkspaceThatWayAndFocusItsFrontWindow(string arrows, uint shown)
    {
        var desk = Grid();
        foreach (var arrow in arrows.Split(' ', StringSplitOptions.RemoveEmptyEntries)) desk.Press($"Ctrl+Mod+{arrow}");
        Assert.Equal([shown], desk.Shown);
        Assert.Equal(Id(shown), desk.World.WindowFocus);
    }

    [Fact]
    public void ASwitchHidesTheWindowsOfOneWorkspaceAndShowsTheOthersOnThatOutputOnly()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Map(2, Left(2));
        desk.Map(3, Right(3));

        Assert.Equal([Visible(1, false), Visible(2, false)], desk.Press("Ctrl+Mod+Right"));
        Assert.Equal(Id(3), desk.World.WindowFocus);
        desk.Map(4, Left(4));
        Assert.Equal([Visible(1, true), Visible(2, true), Visible(4, false), Focus(2)], desk.Press("Ctrl+Mod+Left"));
        Assert.Equal([1u, 2u, 3u], desk.Shown);
    }

    [Fact]
    public void TheOutputIsTheOneUnderThePointerElseTheFocusedWindows()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Map(2, Right(2));
        desk.PointAt(2500, 500);
        Assert.Equal([Visible(2, false)], desk.Press("Ctrl+Mod+Down"));

        desk.World.WindowFocus = Id(1);
        desk.Tell(new Event { FocusChanged = new FocusChanged { Id = Id(1) } });
        desk.PointAt(-5, -5);
        Assert.Equal([Visible(1, false)], desk.Press("Ctrl+Mod+Down"));
        Assert.Empty(desk.Shown);
    }

    [Fact]
    public void CtrlShiftModArrowsTakeTheFocusedWindowAlongInFront()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(2, Left(2));
        desk.Press("Ctrl+Mod+Left");
        desk.Map(3, Left(3));
        desk.World.WindowFocus = Id(1);
        desk.Tell(new Event { FocusChanged = new FocusChanged { Id = Id(1) } });

        Assert.Equal([Visible(2, true), Visible(3, false), Raise(1)], desk.Press("Ctrl+Shift+Mod+Right"));
        Assert.Equal(Id(1), desk.World.WindowFocus);
        Assert.Equal([1u, 2u], desk.Shown);
        Assert.Equal([Visible(1, false), Visible(2, false), Visible(3, true), Focus(3)], desk.Press("Ctrl+Mod+Left"));
        Assert.Equal([3u], desk.Shown);
    }

    [Fact]
    public void TakingAlongPastTheEdgeDoesNothingAndWithoutAFocusedWindowItSwitches()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        Assert.Empty(desk.Press("Ctrl+Shift+Mod+Left"));
        Assert.Empty(desk.Press("Ctrl+Shift+Mod+Up"));

        desk.World.WindowFocus = null;
        Assert.Equal([Visible(1, false)], desk.Press("Ctrl+Shift+Mod+Right"));
    }

    [Fact]
    public void ANewWindowGoesOnTheWorkspaceItsOutputShows()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Press("Ctrl+Mod+Down");
        Assert.Empty(desk.Map(2, Left(2)));
        Assert.Equal([2u], desk.Shown);
        desk.Press("Ctrl+Mod+Up");
        Assert.Equal([1u], desk.Shown);
    }

    /// <summary>A window the user drags onto another output goes on the workspace that output shows.</summary>
    [Fact]
    public void AWindowMovedOntoAnotherOutputJoinsTheWorkspaceShownThere()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Map(2, Left(2));
        desk.PointAt(2500, 500);
        desk.Press("Ctrl+Mod+Right");

        var dragged = In(desk.World, 2);
        dragged.Rect = Right(2);
        dragged.Output = OutputOf(desk.World, dragged.Rect);
        Assert.Empty(desk.Tell(new Event { WindowChanged = new WindowChanged { Info = dragged.Clone(), Reason = ChangeReason.Interactive } }));
        Assert.Equal([Visible(2, false)], desk.Press("Ctrl+Mod+Left"));
        desk.PointAt(10, 10);
        Assert.Equal([Visible(1, false)], desk.Press("Ctrl+Mod+Right"));
    }

    /// <summary>
    /// kokeWM moves the windows of a monitor that goes onto another (each keeps its home): the
    /// shown ones go on the workspace shown there, the hidden ones on the same workspace there.
    /// When the monitor comes back, its windows go back onto the workspaces they were on, and it
    /// shows the workspace it showed.
    /// </summary>
    [Fact]
    public void WindowsGoBackOntoTheirWorkspacesWhenTheirMonitorComesBack()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.PointAt(2500, 500);
        desk.Map(2, Right(2));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(3, Right(3));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(4, Right(4));
        desk.Press("Ctrl+Mod+Left");
        Assert.Equal([1u, 3u], desk.Shown);

        var monitor = desk.World.Outputs[1];
        desk.World.Outputs.RemoveAt(1);
        foreach (uint n in new uint[] { 2, 3, 4 })
        {
            var window = In(desk.World, n);
            window.Home = new Home { Head = monitor.Identity.Clone(), Rect = window.Rect.Clone() };
            window.Rect = R(window.Rect.X - 1920, window.Rect.Y, 400, 300);
            window.Output = OutputOf(desk.World, window.Rect);
            desk.Tell(new Event { WindowChanged = new WindowChanged { Info = window.Clone(), Reason = ChangeReason.Rehomed } });
        }
        desk.Tell(new Event { OutputsChanged = new OutputsChanged { Outputs = { desk.World.Outputs } } });
        Assert.Equal([1u, 2u, 3u], desk.Shown);
        desk.PointAt(10, 10);
        desk.Press("Ctrl+Mod+Right");
        desk.Press("Ctrl+Mod+Right");
        Assert.Equal([4u], desk.Shown);
        desk.Press("Ctrl+Mod+Left");
        desk.Press("Ctrl+Mod+Left");

        var back = monitor.Clone();
        back.Id = new PolicyOutputId { Value = 7 };
        desk.World.Outputs.Add(back);
        desk.Tell(new Event { OutputsChanged = new OutputsChanged { Outputs = { desk.World.Outputs } } });
        Assert.Equal([Right(2), Right(3), Right(4)], new uint[] { 2, 3, 4 }.Select(n => In(desk.World, n).Rect));
        Assert.Equal([1u, 3u], desk.Shown);
        desk.PointAt(2500, 500);
        desk.Press("Ctrl+Mod+Left");
        Assert.Equal([1u, 2u], desk.Shown);
        desk.Press("Ctrl+Mod+Right");
        desk.Press("Ctrl+Mod+Right");
        Assert.Equal([1u, 4u], desk.Shown);
    }

    [Fact]
    public void WindowsOnNoOutputKeepTheirWorkspaces()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(2, Left(2));
        var outputs = desk.World.Outputs.Clone();
        desk.World.Outputs.Clear();
        foreach (var window in desk.World.Windows) window.Output = null;
        Assert.Empty(desk.Tell(new Event { OutputsChanged = new OutputsChanged() }));

        desk.World.Outputs.Add(outputs);
        foreach (var window in desk.World.Windows) window.Output = OutputOf(desk.World, window.Rect);
        Assert.Empty(desk.Tell(new Event { OutputsChanged = new OutputsChanged { Outputs = { outputs } } }));
        Assert.Equal([Visible(1, true), Visible(2, false), Focus(1)], desk.Press("Ctrl+Mod+Left"));
    }

    [Fact]
    public void AltTabVisitsTheWindowsOfTheShownWorkspacesOnly()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Map(2, Right(2));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(3, Left(3));
        desk.Press("Ctrl+Mod+Left");
        In(desk.World, 2).Minimized = true;

        Assert.Equal([Minimized(2, false), Raise(2), Focus(2)], desk.Press("Alt+Tab"));
        Assert.Equal([Minimized(2, true), Raise(1), Focus(1)], desk.Press("Alt+Tab"));
        Assert.Equal([Minimized(2, false), Raise(2), Focus(2)], desk.Press("Alt+Tab"));
        Assert.Empty(desk.Tell(new Event { ModifiersReleased = new Empty() }));
        Assert.Equal([1u, 2u], desk.Shown);
    }

    /// <summary>
    /// An activation the policy allows of a window on a workspace not shown shows that workspace
    /// first: its commands go ahead of the answer.
    /// </summary>
    [Fact]
    public void AnAllowedActivationShowsTheWorkspaceOfTheWindow()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(2, Left(2));

        Assert.Equal(new Reply { Allow = false }, desk.Policy.Decide(desk.World, Activate(fromFocused: false)));
        Assert.Empty(desk.Policy.TakeCommands());
        Assert.Equal(new Reply { Allow = true }, desk.Policy.Decide(desk.World, Activate(fromFocused: true)));
        Assert.Equal([Visible(1, true), Visible(2, false), Raise(1), Focus(1)], desk.Policy.TakeCommands());
        Assert.Empty(desk.Policy.TakeCommands());
    }

    /// <summary>
    /// A policy that starts on windows another one hid (a default policy before a restart, say)
    /// cannot tell their workspaces: it shows them, on the workspaces their outputs show.
    /// </summary>
    [Fact]
    public void WindowsHiddenBeforeThePolicyStartedAreShown()
    {
        var world = DeskWith(1, 2, 3);
        In(world, 2).HiddenByPolicy = true;
        In(world, 3).HiddenByPolicy = true;
        var desk = new Desktop(world);
        Assert.Equal([Visible(2, true), Visible(3, true)], desk.Tell(new Event { FocusChanged = new FocusChanged { Id = Id(1) } }));
    }

    /// <summary>
    /// Each window is tagged with its workspace (kokeWM keeps the tag for the policy): when it
    /// maps, and when it goes onto another workspace; showing another workspace tags nothing.
    /// </summary>
    [Fact]
    public void EachWindowIsTaggedWithItsWorkspace()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        Assert.Equal([Tag(1, "ws=0,0")], desk.Sent);
        desk.Press("Ctrl+Mod+Right");
        Assert.Equal([Visible(1, false)], desk.Sent);
        desk.Map(2, Left(2));
        Assert.Equal("ws=1,0", desk.Tag(2));

        desk.Press("Ctrl+Shift+Mod+Down");
        Assert.Equal("ws=1,1", desk.Tag(2));
        Assert.Equal("ws=0,0", desk.Tag(1));
    }

    /// <summary>
    /// A default policy that restarts (its process, as kokectl policy restart) finds each
    /// window's workspace in its tag, and the workspace each output shows from its front window
    /// that is shown: nothing on the screen changes, and the grid goes on from where it was.
    /// </summary>
    [Fact]
    public void ARestartedPolicyKeepsTheWorkspaces()
    {
        var desk = Grid();
        desk.Press("Ctrl+Mod+Right");
        desk.Press("Ctrl+Mod+Down");
        Assert.Equal([6u], desk.Shown);

        var again = desk.Restarted();
        Assert.Empty(again.Tell(new Event { FocusChanged = new FocusChanged { Id = Id(6) } }));
        Assert.Empty(again.Sent);
        again.Press("Ctrl+Mod+Left");
        Assert.Equal([5u], again.Shown);
        again.Press("Ctrl+Mod+Down");
        again.Press("Ctrl+Mod+Right");
        again.Press("Ctrl+Mod+Right");
        Assert.Equal([11u], again.Shown);
    }

    /// <summary>
    /// An output that showed an empty workspace shows the first empty one of its grid after a
    /// restart (the policy cannot tell which it was): nothing on the screen changes.
    /// </summary>
    [Fact]
    public void ARestartedPolicyOnAnEmptyWorkspaceShowsTheFirstEmptyOne()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Press("Ctrl+Mod+Right");
        desk.Press("Ctrl+Mod+Right");
        Assert.Empty(desk.Shown);

        var again = desk.Restarted();
        Assert.Empty(again.Tell(new Event { FocusChanged = new FocusChanged() }));
        Assert.Equal([Visible(1, true), Focus(1)], again.Press("Ctrl+Mod+Left"));
    }

    /// <summary>
    /// While the policy was away, kokeWM's FloatingPolicy showed a window of a workspace not
    /// shown (its Alt+Tab shows hidden windows): the restarted policy shows that window's
    /// workspace, as an activation would.
    /// </summary>
    [Fact]
    public void ARestartedPolicyShowsTheWorkspaceOfTheFrontWindowShown()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(2, Left(2));
        desk.Press("Ctrl+Mod+Left");
        Assert.Equal([1u], desk.Shown);
        In(desk.World, 2).HiddenByPolicy = false;
        desk.World.Stack.Remove(Id(2));
        desk.World.Stack.Insert(0, Id(2));
        desk.World.WindowFocus = Id(2);

        var again = desk.Restarted();
        Assert.Equal([Visible(1, false)], again.Tell(new Event { ModifiersReleased = new Empty() }));
        Assert.Equal([2u], again.Shown);
    }

    /// <summary>
    /// A restart while a monitor is away keeps where its windows go back to, and the workspace
    /// it shows when it comes back (as <see cref="WindowsGoBackOntoTheirWorkspacesWhenTheirMonitorComesBack"/>).
    /// </summary>
    [Fact]
    public void ARestartWhileAMonitorIsAwayKeepsWhereItsWindowsGoBack()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.PointAt(2500, 500);
        desk.Map(2, Right(2));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(3, Right(3));
        Assert.Equal([1u, 3u], desk.Shown);

        var monitor = desk.World.Outputs[1];
        desk.World.Outputs.RemoveAt(1);
        foreach (uint n in new uint[] { 2, 3 })
        {
            var window = In(desk.World, n);
            window.Home = new Home { Head = monitor.Identity.Clone(), Rect = window.Rect.Clone() };
            window.Rect = R(window.Rect.X - 1920, window.Rect.Y, 400, 300);
            window.Output = OutputOf(desk.World, window.Rect);
            desk.Tell(new Event { WindowChanged = new WindowChanged { Info = window.Clone(), Reason = ChangeReason.Rehomed } });
        }
        desk.Tell(new Event { OutputsChanged = new OutputsChanged { Outputs = { desk.World.Outputs } } });
        Assert.Equal([1u, 2u, 3u], desk.Shown);

        var again = desk.Restarted();
        Assert.Empty(again.Tell(new Event { FocusChanged = new FocusChanged { Id = Id(3) } }));
        var back = monitor.Clone();
        back.Id = new PolicyOutputId { Value = 7 };
        again.World.Outputs.Add(back);
        again.Tell(new Event { OutputsChanged = new OutputsChanged { Outputs = { again.World.Outputs } } });
        Assert.Equal([Right(2), Right(3)], new uint[] { 2, 3 }.Select(n => In(again.World, n).Rect));
        Assert.Equal([1u, 3u], again.Shown);
        again.PointAt(2500, 500);
        again.Press("Ctrl+Mod+Left");
        Assert.Equal([1u, 2u], again.Shown);
    }

    /// <summary>
    /// A monitor that came back while the policy was away: kokeWM's FloatingPolicy placed its
    /// windows back where they were (which drops their homes). The restarted policy finds in their
    /// tags that they are back on the monitor they were away from: each goes back onto its
    /// workspace there, and the monitor shows the workspace it showed before it went.
    /// </summary>
    [Fact]
    public void ARestartAfterAMonitorCameBackWhileThePolicyWasAwayGivesItsWindowsTheirWorkspaces()
    {
        var desk = new Desktop(Desk());
        desk.Map(1, Left(1));
        desk.PointAt(2500, 500);
        desk.Map(2, Right(2));
        desk.Press("Ctrl+Mod+Right");
        desk.Map(3, Right(3));
        Assert.Equal([1u, 3u], desk.Shown);
        var monitor = desk.World.Outputs[1];
        desk.World.Outputs.RemoveAt(1);
        foreach (uint n in new uint[] { 2, 3 })
        {
            var window = In(desk.World, n);
            window.Home = new Home { Head = monitor.Identity.Clone(), Rect = window.Rect.Clone() };
            window.Rect = R(window.Rect.X - 1920, window.Rect.Y, 400, 300);
            window.Output = OutputOf(desk.World, window.Rect);
            desk.Tell(new Event { WindowChanged = new WindowChanged { Info = window.Clone(), Reason = ChangeReason.Rehomed } });
        }
        desk.Tell(new Event { OutputsChanged = new OutputsChanged { Outputs = { desk.World.Outputs } } });
        Assert.Equal([1u, 2u, 3u], desk.Shown);

        var back = monitor.Clone();
        back.Id = new PolicyOutputId { Value = 7 };
        desk.World.Outputs.Add(back);
        foreach (uint n in new uint[] { 2, 3 }) Apply(desk.World, [Place(n, In(desk.World, n).Home.Rect)]);
        Assert.All(new uint[] { 2, 3 }, n => Assert.Null(In(desk.World, n).Home));
        Assert.All(new uint[] { 2, 3 }, n => Assert.Equal(back.Id, In(desk.World, n).Output));
        var again = desk.Restarted();
        again.Tell(new Event { FocusChanged = new FocusChanged { Id = Id(3) } });

        Assert.Equal([1u, 3u], again.Shown);
        again.PointAt(2500, 500);
        again.Press("Ctrl+Mod+Left");
        Assert.Equal([1u, 2u], again.Shown);
        Assert.Equal("ws=0,0", again.Tag(2));
        Assert.Equal("ws=1,0", again.Tag(3));
    }

    [Fact]
    public void AGridOfOtherSizesAndKeys()
    {
        var policy = new PolicyBuilder().Workspaces(columns: 2, rows: 1, switchWith: "Mod", takeWith: "Mod+Shift").Build();
        Assert.Equal(
            ["Mod+Left", "Mod+Right", "Mod+Up", "Mod+Down", "Mod+Shift+Left", "Mod+Shift+Right", "Mod+Shift+Up", "Mod+Shift+Down"],
            policy.Opening().Single().SetBindings.Bindings.Select(b => b.Spec));
        var world = Desk();
        world.Windows.Add(Window(1, Left(1)));
        world.Stack.Add(Id(1));
        var first = policy.Decide(world, Binding(2)).Commands.Commands_;
        Assert.Equal([Visible(1, false)], Untagged(first));
        Apply(world, first);
        Assert.Empty(policy.Decide(world, Binding(2)).Commands.Commands_);
        Assert.Empty(policy.Decide(world, Binding(4)).Commands.Commands_);

        Assert.Throws<ArgumentOutOfRangeException>(() => new PolicyBuilder().Workspaces(0, 3, "Ctrl+Mod", "Ctrl+Shift+Mod"));
        Assert.Throws<ArgumentOutOfRangeException>(() => new PolicyBuilder().Workspaces(4, 0, "Ctrl+Mod", "Ctrl+Shift+Mod"));
        Assert.Throws<ArgumentException>(() => new PolicyBuilder().Workspaces(4, 3, " ", "Ctrl+Shift+Mod"));
        Assert.Throws<ArgumentException>(() => new PolicyBuilder().Workspaces(4, 3, "Ctrl+Mod", "Ctrl+Mod"));
        var twice = new PolicyBuilder().Workspaces(4, 3, "Ctrl+Mod", "Ctrl+Shift+Mod");
        Assert.Throws<InvalidOperationException>(() => twice.Workspaces(4, 3, "Alt+Mod", "Alt+Shift+Mod"));
    }
}
