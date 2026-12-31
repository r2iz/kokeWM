// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Default;
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;
using static Koke.Policy.Tests.Tier2SdkTests;

namespace Koke.Policy.Tests;

/// <summary>
/// The default policy's workspaces as kokeWM's groups when a monitor goes and comes back (m7 dog1
/// HOTPLUG, the user's Note 1; m7 dog2, the windows go home): an output shows only its own
/// monitor's workspaces; a window kokeWM moved off a monitor that went keeps its workspace there
/// (moved, regrouped or not) and is in it again once it is placed home; one the user moved onto
/// another output joins the workspace shown there and stays.
/// </summary>
public class GroupWorkspacesHotplugTests
{
    static readonly PolicyContext Stage2 = new() { ProtocolVersion = 2, Log = TextWriter.Null };

    static GroupId Workspace(World world, string connector, uint column, uint row) =>
        world.Groups.Single(g => g.Output!.Connector == connector && g.Cell == new GridCell(column, row)).Id;

    static string From(OutputInfo output) => Sdk.Monitor.Of(output.Identity).Fingerprint();

    /// <summary>
    /// A policy of stage 2 and kokeWM's world as it keeps it (its commands applied, as
    /// <see cref="Tier2SdkTests.Applied"/> does), with kokeWM's part when a monitor goes and comes back.
    /// </summary>
    internal sealed class Desktop
    {
        readonly Func<IPolicy> _make;
        Dictionary<string, uint> _keys = [];

        public Desktop(World world, Func<IPolicy>? make = null)
        {
            _make = make ?? (() => DefaultPolicy.Create(Stage2));
            World = world;
            Restart();
        }

        public IPolicy Policy { get; private set; } = null!;

        public World World { get; set; }

        /// <summary>Every command the policies sent, in order.</summary>
        public List<Command> Sent { get; } = [];

        /// <summary>A new policy on this world, as after the policy's process restarted: its opening.</summary>
        public IReadOnlyList<Command> Restart()
        {
            Policy = _make();
            var opening = Policy.Connected(World);
            _keys = opening.OfType<Command.SetBindings>().SingleOrDefault()?.Bindings
                .Where(b => b.Action is BindingAction.Callback)
                .ToDictionary(b => b.Spec, b => ((BindingAction.Callback)b.Action).Id) ?? [];
            return Applied(opening);
        }

        public IReadOnlyList<Command> Tell(Event e) => Applied(Policy.Notify(World, e));

        public IReadOnlyList<Command> Press(string keys) =>
            Applied(((Reply.Run)Policy.Decide(World, new Request.Binding(_keys[keys])).Reply).Commands);

        /// <summary>The user picks window <paramref name="n"/> in the switcher; the policy allows it.</summary>
        public IReadOnlyList<Command> Activate(uint n)
        {
            var decision = Policy.Decide(World, new Request.Activate(Id(n), new ActivationToken(true)) { Source = ActivationSource.Switcher });
            Assert.Equal(new Reply.Allow(true), decision.Reply);
            return Applied(decision.Along);
        }

        public IReadOnlyList<Command> Focus(uint n)
        {
            World = World with { WindowFocus = Id(n) };
            return Tell(new Event.FocusChanged(Id(n)));
        }

        /// <summary>kokeWM changes window <paramref name="n"/> as <paramref name="edit"/> says, and tells the policy why.</summary>
        public IReadOnlyList<Command> Change(uint n, Func<WindowInfo, WindowInfo> edit, ChangeReason reason)
        {
            World = Edited(World, n, edit);
            return Tell(new Event.WindowChanged(In(World, n), reason));
        }

        /// <summary>
        /// kokeWM when output <paramref name="gone"/>'s monitor goes: each window on it moves by as
        /// much onto output <paramref name="to"/> and keeps where it was as its home (its first
        /// home, if it has one); the policy is told. The windows' places before.
        /// </summary>
        public Dictionary<WindowId, Rect> Unplug(OutputId gone, OutputId to)
        {
            var monitor = World.Output(gone)!;
            var target = World.Output(to)!;
            double dx = target.Rect.X - monitor.Rect.X, dy = target.Rect.Y - monitor.Rect.Y;
            var moved = World.Windows.Where(w => w.Output == gone).ToDictionary(w => w.Id, w => w.Rect);
            World = World with
            {
                Outputs = [.. World.Outputs.Where(o => o.Id != gone)],
                Windows = [.. World.Windows.Select(w => moved.ContainsKey(w.Id)
                    ? w with { Output = to, Rect = w.Rect with { X = w.Rect.X + dx, Y = w.Rect.Y + dy }, Home = w.Home ?? new Home(monitor.Identity, w.Rect) }
                    : w)],
            };
            Tell(new Event.OutputsChanged(World.Outputs));
            return moved;
        }

        /// <summary>
        /// kokeWM when <paramref name="monitor"/> comes back as output <paramref name="id"/>: it
        /// shows the monitor's first workspace there; the policy is told unless <paramref name="tell"/> is false.
        /// </summary>
        public IReadOnlyList<Command> Replug(OutputInfo monitor, uint id, bool tell = true)
        {
            var back = monitor with { Id = new OutputId(id), ActiveGroup = Workspace(World, monitor.Identity.Connector, 0, 0) };
            World = World with { Outputs = [back, .. World.Outputs] };
            return tell ? Tell(new Event.OutputsChanged(World.Outputs)) : [];
        }

        IReadOnlyList<Command> Applied(IReadOnlyList<Command> commands)
        {
            Sent.AddRange(commands);
            World = Tier2SdkTests.Applied(World, commands);
            return commands;
        }
    }

    /// <summary>
    /// <see cref="TwoOutputs"/> after the user took window 2 along to the first monitor's
    /// workspace (2, 1), which it shows: window 1 is on its workspace (0, 0), hidden.
    /// </summary>
    static Desktop TwoWorkspaces(World? world = null)
    {
        var desk = new Desktop(world ?? TwoOutputs());
        desk.Focus(2);
        foreach (var keys in new[] { "Ctrl+Shift+Mod+Right", "Ctrl+Shift+Mod+Right", "Ctrl+Shift+Mod+Down" }) desk.Press(keys);
        Assert.Equal(Workspace(desk.World, "DP-0", 2, 1), desk.World.Outputs[0].ActiveGroup);
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), In(desk.World, 1).Group);
        return desk;
    }

    /// <summary>
    /// The first monitor goes; kokeWM moves its windows onto the second. The user drags window 1
    /// there (it keeps its home: it is on the output it was on) and takes it along to the second
    /// monitor's next workspace: its tag still says the workspace it had on the first. The first
    /// comes back: the policy places window 1 home, puts it into that workspace (hidden, the first
    /// shows the workspace it showed), and its tag no longer says where it was.
    /// </summary>
    [Fact]
    public void AWindowMovedAndTakenAlongWhileItsMonitorIsAwayGoesBackToItsWorkspace()
    {
        var desk = TwoWorkspaces();
        var monitor = desk.World.Outputs[0];
        var b = desk.World.Outputs[1].Id;
        var homes = desk.Unplug(monitor.Id, b);
        Assert.Equal($"ws=0,0;away=0,0;shows=2,1;from={From(monitor)}", In(desk.World, 1).Tag);

        desk.Change(1, w => w with { Rect = w.Rect with { X = w.Rect.X + 40 } }, ChangeReason.Interactive);
        desk.Focus(1);
        desk.Press("Ctrl+Shift+Mod+Right");
        Assert.Equal(Workspace(desk.World, "DP-1", 1, 0), In(desk.World, 1).Group);
        Assert.Equal($"ws=1,0;away=0,0;shows=2,1;from={From(monitor)}", In(desk.World, 1).Tag);

        var commands = desk.Replug(monitor, 7);
        var own = Workspace(desk.World, "DP-0", 0, 0);
        Assert.Contains(new Command.Place(Id(1), homes[Id(1)]), commands);
        Assert.Contains(new Command.SetGroup(Id(1), own), commands);
        Assert.Contains(new Command.ActivateGroup(new OutputId(7), Workspace(desk.World, "DP-0", 2, 1)), commands);
        Assert.Equal(own, In(desk.World, 1).Group);
        Assert.Equal(new OutputId(7), In(desk.World, 1).Output);
        Assert.Null(In(desk.World, 1).Home);
        Assert.Equal("ws=0,0", In(desk.World, 1).Tag);
    }

    /// <summary>
    /// Each virtual output (kokeWM's ADR-051) is a new one: its workspaces go with it, so that they do not add up over
    /// the shares, and a window left in one joins the workspace its monitor shows. While no monitor is there kokeWM tells
    /// of no output, though a virtual one may go on: its workspaces stay.
    /// </summary>
    [Fact]
    public void TheWorkspacesOfAVirtualOutputGoWithIt()
    {
        var desk = new Desktop(TwoOutputs());
        var (monitors, groups) = (desk.World.Outputs, desk.World.Groups);
        void see(params OutputInfo[] outputs)
        {
            desk.World = desk.World with { Outputs = outputs };
            desk.Tell(new Event.OutputsChanged(desk.World.Outputs));
        }
        for (uint n = 1; n <= 3; n++)
        {
            var identity = new HeadIdentity { Make = "kokeWM", Model = "Virtual", Serial = $"{n}", Connector = $"VIRTUAL-{n}" };
            var shared = monitors[1] with { Id = new OutputId(10 + n), Rect = R(20000, 0, 1280, 720), Identity = identity, ActiveGroup = null };
            see([.. monitors, shared]);
            var own = GroupWorkspaces.Id(Sdk.Monitor.Of(identity), default);
            Assert.Contains(desk.World.Groups, g => g.Id == own);

            see();
            Assert.Contains(desk.World.Groups, g => g.Id == own);

            desk.World = Edited(desk.World, 1, w => w with { Group = own, Output = monitors[0].Id });
            see([.. monitors]);
            Assert.Equal(groups, desk.World.Groups);
            Assert.Equal(monitors[0].ActiveGroup, In(desk.World, 1).Group);
        }
    }

    /// <summary>
    /// The windows of the first monitor's workspace that was not shown are seen on the second while
    /// the first is away (kokeWM's groups of a monitor away hide nothing), and go back hidden: home,
    /// in their workspace, which the first does not show.
    /// </summary>
    [Fact]
    public void HiddenWorkspaceWindowsGoBackHidden()
    {
        var desk = TwoWorkspaces();
        var monitor = desk.World.Outputs[0];
        var homes = desk.Unplug(monitor.Id, desk.World.Outputs[1].Id);
        Assert.Equal($"ws=0,0;away=0,0;shows=2,1;from={From(monitor)}", In(desk.World, 1).Tag);
        Assert.Equal($"ws=2,1;away=2,1;shows=2,1;from={From(monitor)}", In(desk.World, 2).Tag);

        var commands = desk.Replug(monitor, 7);
        foreach (var (id, home) in homes) Assert.Contains(new Command.Place(id, home), commands);
        var shown = desk.World.Output(new OutputId(7))!.ActiveGroup;
        Assert.Equal(Workspace(desk.World, "DP-0", 2, 1), shown);
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), In(desk.World, 1).Group);
        Assert.NotEqual(shown, In(desk.World, 1).Group);
        Assert.Equal(shown, In(desk.World, 2).Group);
        Assert.Equal(["ws=0,0", "ws=2,1"], new uint[] { 1, 2 }.Select(n => In(desk.World, n).Tag));
    }

    /// <summary>
    /// CXM3-2: every monitor goes (kokeWM leaves the windows where they are, each remembering
    /// that place as its home) and both come back in the same layout: window 1 is already at its
    /// home, so the policy's way home is a place where it is, which drops its home as kokeWM does.
    /// Taken along to the next workspace and moved on its monitor, it stays in that workspace.
    /// </summary>
    [Fact]
    public void AWindowAlreadyHomeWhenItsMonitorComesBackStaysWhereItIsTakenAlong()
    {
        var desk = new Desktop(TwoOutputs());
        var first = desk.World.Outputs[0];
        var second = desk.World.Outputs[1];
        desk.World = desk.World with
        {
            Outputs = [],
            Windows = [.. desk.World.Windows.Select(w => w with
            {
                Output = null,
                Home = w.Home ?? new Home((w.Output == first.Id ? first : second).Identity, w.Rect),
            })],
        };
        desk.Tell(new Event.OutputsChanged(desk.World.Outputs));
        desk.Replug(second, 8);
        desk.Replug(first, 7);
        Assert.Null(In(desk.World, 1).Home);

        desk.Focus(1);
        desk.Press("Ctrl+Shift+Mod+Right");
        var taken = Workspace(desk.World, "DP-0", 1, 0);
        Assert.Equal(taken, In(desk.World, 1).Group);
        desk.Change(1, w => w with { Rect = w.Rect with { X = w.Rect.X + 40 }, Home = null }, ChangeReason.Interactive);
        Assert.Equal(taken, In(desk.World, 1).Group);
        Assert.Equal("ws=1,0", In(desk.World, 1).Tag);
    }

    /// <summary>
    /// While the policy's host is down, kokeWM's FloatingPolicy places the windows of a monitor
    /// that came back home (their homes go) and leaves groups and tags as they are; window 2 was
    /// taken along to the second monitor's workspace meanwhile. When the host opens again, window 2
    /// goes back into the workspace its tag says it had on the first monitor.
    /// </summary>
    [Fact]
    public void AWindowTheFallbackReturnedRejoinsItsWorkspaceWhenTheHostOpens()
    {
        var desk = TwoWorkspaces();
        var monitor = desk.World.Outputs[0];
        var homes = desk.Unplug(monitor.Id, desk.World.Outputs[1].Id);
        desk.Focus(2);
        desk.Press("Ctrl+Shift+Mod+Right");
        Assert.Equal(Workspace(desk.World, "DP-1", 1, 0), In(desk.World, 2).Group);

        desk.Replug(monitor, 7, tell: false);
        desk.World = Applied(desk.World, [.. homes.Select(h => new Command.Place(h.Key, h.Value))]);
        Assert.Null(In(desk.World, 2).Home);

        var opening = desk.Restart();
        var own = Workspace(desk.World, "DP-0", 2, 1);
        Assert.Contains(new Command.SetGroup(Id(2), own), opening);
        Assert.Equal(own, In(desk.World, 2).Group);
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), In(desk.World, 1).Group);
        Assert.Equal(["ws=0,0", "ws=2,1"], new uint[] { 1, 2 }.Select(n => In(desk.World, n).Tag));
    }

    /// <summary>
    /// The policy starts again while the first monitor is away, before or after the user takes
    /// window 1 along on the second: the workspace window 1 had on the first is in its tag, and it
    /// goes back into it when the first comes back.
    /// </summary>
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void TheWorkspaceAWindowLeftOutlivesARestartOfThePolicy(bool afterTheMove)
    {
        var desk = TwoWorkspaces();
        var monitor = desk.World.Outputs[0];
        desk.Unplug(monitor.Id, desk.World.Outputs[1].Id);
        if (!afterTheMove) desk.Restart();
        desk.Focus(1);
        desk.Press("Ctrl+Shift+Mod+Right");
        if (afterTheMove) desk.Restart();
        Assert.Equal($"ws=1,0;away=0,0;shows=2,1;from={From(monitor)}", In(desk.World, 1).Tag);

        var commands = desk.Replug(monitor, 7);
        Assert.Contains(new Command.SetGroup(Id(1), Workspace(desk.World, "DP-0", 0, 0)), commands);
        Assert.Contains(new Command.ActivateGroup(new OutputId(7), Workspace(desk.World, "DP-0", 2, 1)), commands);
    }

    /// <summary>
    /// The user's answer (m7 dog2): a window moved by hand onto another screen does not go back.
    /// kokeWM drops window 1's home when the user drags it from the second output onto the third;
    /// it joins the workspace the third shows, and stays there when the first comes back. Window 2
    /// goes home.
    /// </summary>
    [Fact]
    public void AWindowMovedByHandToAnotherMonitorWhileAwayStaysAndJoinsItsWorkspace()
    {
        var three = TwoOutputs() with { Outputs = [.. Desk().Outputs, Output(2, R(3200, 0, 1920, 1080))] };
        var desk = new Desktop(three);
        var monitor = desk.World.Outputs[0];
        var c = new OutputId(2);
        var homes = desk.Unplug(monitor.Id, desk.World.Outputs[1].Id);

        var third = Workspace(desk.World, "DP-2", 0, 0);
        Assert.Contains(new Command.SetGroup(Id(1), third),
            desk.Change(1, w => w with { Rect = R(3300, 30, 400, 300), Output = c, Home = null }, ChangeReason.Interactive));
        Assert.Equal("ws=0,0", In(desk.World, 1).Tag);

        var commands = desk.Replug(monitor, 7);
        Assert.DoesNotContain(commands, k => k is Command.Place { Id: var id } && id == Id(1));
        Assert.DoesNotContain(commands, k => k is Command.SetGroup { Id: var id } && id == Id(1));
        Assert.Contains(new Command.Place(Id(2), homes[Id(2)]), commands);
        Assert.Equal(third, In(desk.World, 1).Group);
        Assert.Equal(c, In(desk.World, 1).Output);
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), In(desk.World, 2).Group);
    }

    /// <summary>
    /// While the first monitor is away, the user drags window 1 on the second and maximizes it
    /// there (kokeWM keeps its home: it stays on the output it is on): it keeps the first's
    /// workspace, and goes home into it when the first comes back.
    /// </summary>
    [Fact]
    public void AWindowDraggedOnTheNeighborWhileAwayGoesHomeToItsWorkspace()
    {
        var desk = new Desktop(TwoOutputs());
        var monitor = desk.World.Outputs[0];
        var second = desk.World.Outputs[1];
        var homes = desk.Unplug(monitor.Id, second.Id);
        var own = Workspace(desk.World, "DP-0", 0, 0);

        Assert.DoesNotContain(desk.Change(1, w => w with { Rect = w.Rect with { X = w.Rect.X + 40 } }, ChangeReason.Interactive),
            k => k is Command.SetGroup);
        Assert.DoesNotContain(desk.Change(1, w => w with { Rect = second.Usable, State = WindowState.Maximized }, ChangeReason.Policy),
            k => k is Command.SetGroup);
        Assert.Equal(own, In(desk.World, 1).Group);
        Assert.Equal($"ws=0,0;away=0,0;shows=0,0;from={From(monitor)}", In(desk.World, 1).Tag);

        var commands = desk.Replug(monitor, 7);
        Assert.Contains(new Command.Place(Id(1), homes[Id(1)]), commands);
        Assert.Equal(own, In(desk.World, 1).Group);
        Assert.Equal(new OutputId(7), In(desk.World, 1).Output);
        Assert.Equal("ws=0,0", In(desk.World, 1).Tag);
    }

    /// <summary>
    /// The user's Note 1 must not come back: activations alternate between window 1 or 2 (the
    /// first monitor's, moved onto the second) and window 3 (the second's own) while the first is
    /// away, and, once it is back, between window 2 (home again), window 3 and window 4 (a window
    /// of the first monitor's workspace left on the second without a home): the second's workspace
    /// never changes, the policy never asks it to show the first's, windows 1 and 2 keep their
    /// workspace and window 4 joins the second's.
    /// </summary>
    [Fact]
    public void AlternatingActivationWhileAwayAndAfterTheReplugNeverSwitchesTheNeighborsWorkspace()
    {
        var desk = new Desktop(TwoOutputs());
        var first = Workspace(desk.World, "DP-0", 0, 0);
        var second = Workspace(desk.World, "DP-1", 0, 0);
        var monitor = desk.World.Outputs[0];
        var b = desk.World.Outputs[1].Id;
        desk.Unplug(monitor.Id, b);
        void Alternate(uint[] windows)
        {
            foreach (uint n in windows)
            {
                Assert.DoesNotContain(desk.Activate(n), c => c is Command.ActivateGroup { Group: var g } && g != second);
                Assert.Equal(second, desk.World.Output(b)!.ActiveGroup);
            }
        }
        Alternate([1, 3, 2, 3, 1]);
        Assert.Equal([first, first], new uint[] { 1, 2 }.Select(n => In(desk.World, n).Group));

        desk.Replug(monitor, 7);
        desk.World = Adding(desk.World, Window(4, R(2400, 30, 300, 200)) with { Output = b, Group = first });
        Alternate([4, 3, 2, 3, 4]);
        Assert.Equal(first, desk.World.Output(new OutputId(7))!.ActiveGroup);
        Assert.Equal(second, In(desk.World, 4).Group);
        Assert.Equal([first, first], new uint[] { 1, 2 }.Select(n => In(desk.World, n).Group));
    }

    /// <summary>
    /// A window of the first monitor's hidden workspace that hangs over onto the second (kokeWM
    /// leaves it where it is when the first goes: the second still reaches it, so it gets no home)
    /// was not placed by the user: it keeps its workspace while the first is away and is in it
    /// again, hidden, once the first comes back (its workspace does not become the one shown).
    /// </summary>
    [Fact]
    public void AWindowHangingOverKeepsItsWorkspaceAcrossAnUnplugAndReplug()
    {
        var (policy, world) = Opened(TwoOutputs());
        var own = Workspace(world, "DP-0", 1, 0);
        world = Adding(world, Window(5, R(1700, 30, 400, 300)) with { Group = own });
        world = Applied(world, policy.Notify(world, new Event.FocusChanged(Id(1))));

        var monitor = world.Outputs[0];
        var b = world.Outputs[1].Id;
        var homes = world.Windows.Where(w => w.Output == monitor.Id && w.Rect.X + w.Rect.Width <= 1920).ToDictionary(w => w.Id, w => w.Rect);
        world = world with
        {
            Outputs = [world.Outputs[1]],
            Windows = [.. world.Windows.Select(w => homes.TryGetValue(w.Id, out var home)
                ? w with { Output = b, Rect = home with { X = home.X + 1920 }, Home = new Home(monitor.Identity, home) }
                : w.Output == monitor.Id ? w with { Output = b } : w)],
        };
        world = Applied(world, policy.Notify(world, new Event.OutputsChanged(world.Outputs)));
        Assert.Equal(own, In(world, 5).Group);

        var back = monitor with { Id = new OutputId(7), ActiveGroup = Workspace(world, "DP-0", 0, 0) };
        world = world with { Outputs = [back, .. world.Outputs], Windows = [.. world.Windows.Select(w => w.Id == Id(5) ? w with { Output = back.Id } : w)] };
        world = Applied(world, policy.Notify(world, new Event.OutputsChanged(world.Outputs)));
        Assert.Equal(own, In(world, 5).Group);
        Assert.Equal(Workspace(world, "DP-0", 0, 0), world.Output(back.Id)!.ActiveGroup);
    }

    /// <summary>
    /// The second output shows the first monitor's workspace (kokeWM's own switch did so before
    /// this fix): the policy does not take it as the second monitor's, so that when the second
    /// goes and comes back it is not asked to show the first's there.
    /// </summary>
    [Fact]
    public void AnotherMonitorsWorkspaceOnAnOutputIsNotRememberedAsItsOwn()
    {
        var (policy, world) = Opened(TwoOutputs());
        var first = Workspace(world, "DP-0", 0, 0);
        var second = Workspace(world, "DP-1", 0, 0);
        world = world with { Outputs = [world.Outputs[0], world.Outputs[1] with { ActiveGroup = first }] };
        world = Applied(world, policy.Notify(world, new Event.FocusChanged(Id(1))));

        var gone = world.Outputs[1];
        world = world with { Outputs = [world.Outputs[0]] };
        world = Applied(world, policy.Notify(world, new Event.OutputsChanged(world.Outputs)));
        var again = gone with { Id = new OutputId(8), ActiveGroup = second };
        world = world with { Outputs = [world.Outputs[0], again] };
        var commands = policy.Notify(world, new Event.OutputsChanged(world.Outputs));
        Assert.DoesNotContain(commands, c => c is Command.ActivateGroup { Output: var o } && o == again.Id);
    }

    /// <summary><see cref="TwoOutputs"/> with a third output right of the second.</summary>
    static World ThreeOutputs() => TwoOutputs() with { Outputs = [.. Desk().Outputs, Output(2, R(3200, 0, 1920, 1080))] };

    /// <summary>
    /// Whether kokeWM may show <paramref name="window"/> where it is: its group is its output's
    /// monitor's, or a monitor's that is away (kokeWM hides nothing for those).
    /// </summary>
    static bool Showable(World world, WindowInfo window)
    {
        var owner = world.Groups.Single(g => g.Id == window.Group).Output!;
        return Sdk.Monitor.Of(owner) == Sdk.Monitor.Of(world.Output(window.Output)!.Identity)
            || !world.Outputs.Any(o => Sdk.Monitor.Of(o.Identity) == Sdk.Monitor.Of(owner));
    }

    /// <summary>
    /// The first monitor goes and then the second (m7 dog2 B-v): window 1, dragged on the second
    /// meanwhile, keeps its first home, the first monitor's workspace in its tag across the second
    /// unplug (and a restart of the policy), and goes back with the first; window 3 goes back
    /// with the second.
    /// </summary>
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void ASecondUnplugKeepsTheWorkspaceAWindowLeftAndEachMonitorTakesItsOwnBack(bool restart)
    {
        var desk = new Desktop(ThreeOutputs());
        var first = desk.World.Outputs[0];
        var second = desk.World.Outputs[1];
        var third = desk.World.Outputs[2].Id;
        desk.Unplug(first.Id, second.Id);
        desk.Change(1, w => w with { Rect = w.Rect with { X = w.Rect.X + 40 } }, ChangeReason.Interactive);
        var homes = desk.Unplug(second.Id, third);
        if (restart) desk.Restart();
        Assert.Equal($"ws=0,0;away=0,0;shows=0,0;from={From(first)}", In(desk.World, 1).Tag);
        Assert.Equal($"ws=0,0;away=0,0;shows=0,0;from={From(second)}", In(desk.World, 3).Tag);

        var commands = desk.Replug(second, 8);
        Assert.Contains(new Command.Place(Id(3), homes[Id(3)]), commands);
        Assert.DoesNotContain(commands, k => k is Command.Place { Id: var id } && id == Id(1));
        Assert.Equal(Workspace(desk.World, "DP-1", 0, 0), In(desk.World, 3).Group);
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), In(desk.World, 1).Group);

        commands = desk.Replug(first, 7);
        Assert.Contains(commands, k => k is Command.Place { Id: var id } && id == Id(1));
        Assert.Equal(new OutputId(7), In(desk.World, 1).Output);
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), In(desk.World, 1).Group);
        Assert.Equal(["ws=0,0", "ws=0,0", "ws=0,0"], new uint[] { 1, 2, 3 }.Select(n => In(desk.World, n).Tag));
        Assert.All(desk.World.Windows, w => Assert.True(Showable(desk.World, w)));
    }

    /// <summary>
    /// The first monitor goes, the user takes window 1 along to the second monitor's next
    /// workspace, then the second goes too and comes back first (m7 dog2 B-v): window 1, on the
    /// third with its first home, is not left in the second's workspace there (kokeWM would hide
    /// it: the second is connected and the third does not show it) but joins the third's; it still
    /// goes back into its workspace when the first comes back.
    /// </summary>
    [Fact]
    public void AWindowTakenAlongOnANeighborThatWentTooIsNotHiddenWhenThatNeighborComesBackFirst()
    {
        var desk = new Desktop(ThreeOutputs());
        var first = desk.World.Outputs[0];
        var second = desk.World.Outputs[1];
        var third = desk.World.Outputs[2].Id;
        desk.Unplug(first.Id, second.Id);
        desk.Focus(1);
        desk.Press("Ctrl+Shift+Mod+Right");
        Assert.Equal(Workspace(desk.World, "DP-1", 1, 0), In(desk.World, 1).Group);
        desk.Unplug(second.Id, third);

        desk.Replug(second, 8);
        Assert.Equal(third, In(desk.World, 1).Output);
        Assert.Equal(Workspace(desk.World, "DP-2", 0, 0), In(desk.World, 1).Group);
        Assert.Equal($"ws=0,0;away=0,0;shows=0,0;from={From(first)}", In(desk.World, 1).Tag);
        Assert.All(desk.World.Windows, w => Assert.True(Showable(desk.World, w)));

        desk.Replug(first, 7);
        Assert.Equal(new OutputId(7), In(desk.World, 1).Output);
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), In(desk.World, 1).Group);
    }

    /// <summary>
    /// The policy was not running when the first monitor went (m7 dog2 B-v): it starts while the
    /// monitor is away and does not know which workspace it showed, yet each window's tag keeps the
    /// workspace it had there, so a window taken along meanwhile goes back into it.
    /// </summary>
    [Fact]
    public void AWindowGoesBackToItsWorkspaceWhenThePolicyStartedWhileItsMonitorWasAway()
    {
        var desk = new Desktop(TwoOutputs());
        var first = desk.World.Outputs[0];
        var second = desk.World.Outputs[1];
        var moved = desk.World.Windows.Where(w => w.Output == first.Id).ToDictionary(w => w.Id, w => w.Rect);
        desk.World = desk.World with
        {
            Outputs = [second],
            Windows = [.. desk.World.Windows.Select(w => moved.TryGetValue(w.Id, out var rect)
                ? w with { Output = second.Id, Rect = rect with { X = rect.X + 1920 }, Home = new Home(first.Identity, rect) }
                : w)],
        };
        desk.Restart();
        Assert.Equal($"ws=0,0;away=0,0;from={From(first)}", In(desk.World, 1).Tag);
        desk.Focus(1);
        desk.Press("Ctrl+Shift+Mod+Right");

        desk.Replug(first, 7);
        Assert.Equal(new OutputId(7), In(desk.World, 1).Output);
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), In(desk.World, 1).Group);
        Assert.Equal("ws=0,0", In(desk.World, 1).Tag);
    }

    /// <summary>
    /// Switching workspaces by keys (m7 dog2 B-v) works on the second monitor while the first is
    /// away and on each after it came back, each on its own monitor's workspaces.
    /// </summary>
    [Fact]
    public void SwitchingByKeysWorksOnEachMonitorWhileOneIsAwayAndAfter()
    {
        var desk = new Desktop(TwoOutputs());
        var first = desk.World.Outputs[0];
        var b = desk.World.Outputs[1].Id;
        desk.Unplug(first.Id, b);
        desk.Focus(3);
        desk.Press("Ctrl+Mod+Right");
        Assert.Equal(Workspace(desk.World, "DP-1", 1, 0), desk.World.Output(b)!.ActiveGroup);
        desk.Press("Ctrl+Mod+Left");
        Assert.Equal(Workspace(desk.World, "DP-1", 0, 0), desk.World.Output(b)!.ActiveGroup);

        desk.Replug(first, 7);
        desk.Press("Ctrl+Mod+Right");
        Assert.Equal(Workspace(desk.World, "DP-0", 1, 0), desk.World.Output(new OutputId(7))!.ActiveGroup);
        Assert.Equal(Workspace(desk.World, "DP-1", 0, 0), desk.World.Output(b)!.ActiveGroup);
        desk.Press("Ctrl+Mod+Left");
        Assert.Equal(Workspace(desk.World, "DP-0", 0, 0), desk.World.Output(new OutputId(7))!.ActiveGroup);
        Assert.All(desk.World.Windows, w => Assert.True(Showable(desk.World, w)));
    }

    /// <summary>
    /// A policy made by <paramref name="make"/>, on <see cref="TwoOutputs"/>: the first monitor
    /// goes, the user takes window 1 along on the second, the first comes back. Every command it
    /// sent but the declarations (whose lists are other objects each time).
    /// </summary>
    internal static List<Command> AwayAndBack(Func<IPolicy> make)
    {
        var desk = new Desktop(TwoOutputs(), make);
        var monitor = desk.World.Outputs[0];
        desk.Unplug(monitor.Id, desk.World.Outputs[1].Id);
        desk.Press("Ctrl+Shift+Mod+Right");
        desk.Replug(monitor, 7);
        return [.. desk.Sent.Where(c => c is not (Command.DeclareGroups or Command.SetBindings))];
    }
}
