// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Default;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The SDK of the contract's stage 2 (ADR-022 decisions 8–11, 16; m4-plan V7): transitions that
/// tell "not specified" from "none", groups, snap zones, the requests to switch a group, and the
/// default policy's workspaces as kokeWM's groups (with the first stage's tags too, J-159).
/// </summary>
public class Tier2SdkTests
{
    static readonly PolicyContext Stage2 = new() { ProtocolVersion = 2, Log = TextWriter.Null };

    /// <summary>
    /// kokeWM's world as it keeps it: the default policy's commands applied (its groups, its
    /// windows' groups, tags and places, the outputs' groups; a place as <see cref="Changes"/>
    /// keeps it, which ChangesTests holds to kokeWM's rule).
    /// </summary>
    internal static World Applied(World world, IEnumerable<Command> commands)
    {
        foreach (var command in commands)
        {
            world = command switch
            {
                Command.Place p => new Changes(world).Place(p.Id, p.Rect).World,
                Command.DeclareGroups d => world with { Groups = [.. d.Groups] },
                Command.SetGroup s => Edited(world, s.Id.Index, w => w with { Group = s.Group }),
                Command.ActivateGroup a => world with { Outputs = [.. world.Outputs.Select(o => o.Id == a.Output ? o with { ActiveGroup = a.Group } : o)] },
                Command.SetVisible v => Edited(world, v.Id.Index, w => w with { HiddenByPolicy = !v.Visible }),
                Command.SetTag t => Edited(world, t.Id.Index, w => w with { Tag = t.Tag }),
                Command.Focus f => world with { WindowFocus = f.Id },
                _ => world,
            };
        }
        return world;
    }

    /// <summary>Two outputs; windows 1 and 2 on the first (1 in front, focused), 3 on the second.</summary>
    internal static World TwoOutputs() => Desk() with
    {
        Windows = [Window(1, R(0, 30, 400, 300)), Window(2, R(100, 130, 400, 300)), Window(3, R(2000, 30, 400, 300)) with { Output = new OutputId(1) }],
        Stack = [Id(1), Id(2), Id(3)],
        WindowFocus = Id(1),
    };

    static uint Callback(IPolicy policy, World world, string keys) =>
        ((BindingAction.Callback)policy.Connected(world).OfType<Command.SetBindings>().Single().Bindings.Single(b => b.Spec == keys).Action).Id;

    static IReadOnlyList<Command> Press(IPolicy policy, World world, string keys) =>
        ((Reply.Run)policy.Decide(world, new Request.Binding(Callback(policy, world, keys))).Reply).Commands;

    /// <summary>The default policy of stage 2, and the world its opening leaves.</summary>
    internal static (IPolicy Policy, World World) Opened(World world, PolicyContext? context = null)
    {
        var policy = DefaultPolicy.Create(context ?? Stage2);
        return (policy, Applied(world, policy.Connected(world)));
    }

    [Fact]
    public void UnspecifiedAndNoneAreApartOnTheWire()
    {
        Assert.Null(WireMapping.ToWire((Transition?)null));
        Assert.Equal(W.Effect.Unspecified, WireMapping.ToWire(Transition.Unspecified)!.Effect);
        Assert.Equal(W.Effect.None, WireMapping.ToWire(Transition.None)!.Effect);
        var zoom = WireMapping.ToWire(Transition.Zoom(TimeSpan.FromMilliseconds(400), Curve.WayfireCircle, from: 0.5))!;
        Assert.Equal((W.Effect.Zoom, 400u, 0.5), (zoom.Effect, zoom.DurationMs, zoom.Zoom.FromScale));
        Assert.Equal(new W.CubicBezier { X1 = 0, Y1 = 0.544, X2 = 0.44, Y2 = 1 }, zoom.Curve.Bezier);
        var slide = WireMapping.ToWire(Transition.Slide(TimeSpan.FromMilliseconds(300), gap: 20))!;
        Assert.Equal(W.AnimationSpec.ParamsOneofCase.Slide, slide.ParamsCase);
        Assert.Equal(W.AnimationSpec.ParamsOneofCase.None, WireMapping.ToWire(Transition.Fade(TimeSpan.FromMilliseconds(250)))!.ParamsCase);
        var sigmoid = Assert.IsType<Curve.Lut>(Curve.WayfireSigmoid);
        Assert.Equal(64, sigmoid.Values.Count);
        Assert.InRange(sigmoid.Values[0], 0.002f, 0.003f);
        Assert.Equal(1f, sigmoid.Values[^1], 0.0001f);
    }

    /// <summary>ADR-022 decision 11 (J-155): Wayfire's zones, as the default policy declares them.</summary>
    [Fact]
    public void WayfiresSnapZonesGoOnTheWire()
    {
        var zones = SnapZone.Wayfire();
        Assert.Equal([SnapEdge.Top, SnapEdge.Left, SnapEdge.Right, SnapEdge.TopLeft, SnapEdge.TopRight, SnapEdge.BottomLeft, SnapEdge.BottomRight],
            zones.Select(z => z.Edge));
        Assert.All(zones.Skip(1), z => Assert.True(z.InnerEdges));
        var wire = WireMapping.ToWire(new Command.DeclareSnapZones(zones)).DeclareSnapZones.Zones;
        Assert.Equal(W.SnapResult.KindOneofCase.Maximize, wire[0].Result.KindCase);
        Assert.Equal(new W.FractionRect { X = 0.5, Y = 0.5, Width = 0.5, Height = 0.5 }, wire[6].Result.Rect);
        Assert.Equal((10.0, 50.0, true), (wire[3].Trigger.Depth, wire[3].Trigger.Corner, wire[3].Trigger.InnerEdges));
    }

    /// <summary>
    /// m4-stage2-freeze 7.6: the default policy of stage 2 opens with its bindings, Wayfire's snap
    /// zones and 4 × 3 groups on each monitor; each output shows its first group, each window is in
    /// the group its output shows, tagged with its workspace as in stage 1.
    /// </summary>
    [Fact]
    public void TheDefaultPolicyOfStage2OpensWithItsZonesAndAGridOfGroupsPerMonitor()
    {
        var policy = DefaultPolicy.Create(Stage2);
        var opening = policy.Connected(TwoOutputs());
        Assert.IsType<Command.SetBindings>(opening[0]);
        Assert.Equal(new Command.DeclareSnapZones(SnapZone.Wayfire()), opening[1]);
        var (_, world) = Opened(TwoOutputs());
        Assert.Equal(24, world.Groups.Count);
        Assert.Equal(24, world.Groups.Select(g => g.Id).Distinct().Count());
        Assert.All(world.Groups, g => Assert.NotNull(g.Output));
        var first = world.Groups.Where(g => g.Output!.Connector == "DP-0").ToList();
        Assert.Equal(new GridCell(0, 0), first[0].Cell);
        Assert.Equal(new GridCell(3, 2), first[^1].Cell);
        Assert.Equal(first[0].Id, world.Outputs[0].ActiveGroup);
        Assert.Equal([first[0].Id, first[0].Id], world.Windows.Take(2).Select(w => w.Group));
        Assert.All(world.Windows, w => Assert.Equal("ws=0,0", w.Tag));
        var again = Applied(TwoOutputs(), DefaultPolicy.Create(Stage2).Connected(TwoOutputs()));
        Assert.Equal(world.Groups, again.Groups);
    }

    /// <summary>A generation (or a policy) that starts again on a world with its groups changes nothing.</summary>
    [Fact]
    public void ANewGenerationFindsItsGroupsInTheWorld()
    {
        var (policy, world) = Opened(TwoOutputs());
        world = Applied(world, Press(policy, world, "Ctrl+Mod+Right"));
        var shown = world.Outputs[0].ActiveGroup;
        var opening = DefaultPolicy.Create(Stage2).Connected(world);
        Assert.DoesNotContain(opening, c => c is Command.ActivateGroup or Command.SetGroup);
        Assert.Equal(new Command.DeclareGroups(world.Groups), Assert.Single(opening.OfType<Command.DeclareGroups>()));
        Assert.Equal(shown, Applied(world, opening).Outputs[0].ActiveGroup);
    }

    /// <summary>Ctrl+Mod+arrows switch the output under the pointer to the next group on the grid and focus its front window.</summary>
    [Fact]
    public void CtrlModArrowsSwitchTheOutputsGroup()
    {
        var (policy, world) = Opened(TwoOutputs());
        var grid = world.Groups.Where(g => g.Output!.Connector == "DP-0").ToDictionary(g => g.Cell!.Value, g => g.Id);
        var moved = Applied(world, Press(policy, world, "Ctrl+Mod+Right"));
        Assert.Equal(grid[new GridCell(1, 0)], moved.Outputs[0].ActiveGroup);
        Assert.Equal(world.Outputs[1].ActiveGroup, moved.Outputs[1].ActiveGroup);
        Assert.True(moved.HiddenByGroup(In(moved, 1)));
        Assert.Empty(Press(policy, world, "Ctrl+Mod+Left").OfType<Command.ActivateGroup>());

        var back = Applied(moved, Press(policy, moved, "Ctrl+Mod+Left"));
        Assert.Equal(grid[new GridCell(0, 0)], back.Outputs[0].ActiveGroup);
        Assert.Equal(Id(1), back.WindowFocus);
    }

    /// <summary>Ctrl+Shift+Mod+arrows take the focused window along into the next group.</summary>
    [Fact]
    public void CtrlShiftModArrowsTakeTheFocusedWindowAlong()
    {
        var (policy, world) = Opened(TwoOutputs());
        var commands = Press(policy, world, "Ctrl+Shift+Mod+Down");
        var moved = Applied(world, commands);
        var next = world.Groups.Single(g => g.Output!.Connector == "DP-0" && g.Cell == new GridCell(0, 1)).Id;
        Assert.Equal(next, In(moved, 1).Group);
        Assert.Equal(next, moved.Outputs[0].ActiveGroup);
        Assert.Equal("ws=0,1", In(moved, 1).Tag);
        Assert.Equal(Id(1), moved.WindowFocus);
    }

    /// <summary>An activation the policy allows comes with the switch to its window's group.</summary>
    [Fact]
    public void AnAllowedActivationSwitchesToTheWindowsGroup()
    {
        var (policy, world) = Opened(TwoOutputs());
        var other = world.Groups.Single(g => g.Output!.Connector == "DP-0" && g.Cell == new GridCell(2, 0)).Id;
        world = Edited(world, 2, w => w with { Group = other });
        var decision = policy.Decide(world, new Request.Activate(Id(2), new ActivationToken(true)));
        Assert.Equal(new Reply.Allow(true), decision.Reply);
        Assert.Contains(new Command.ActivateGroup(new OutputId(0), other), decision.Along);
    }

    /// <summary>
    /// J-159: after a host of the first stage (no groups, the windows of the workspaces not shown
    /// hidden by the policy and tagged), the default policy of stage 2 makes the groups again from
    /// the tags and shows the hidden windows (their groups hide them now).
    /// </summary>
    [Fact]
    public void AfterTheFirstStageTheGroupsComeBackFromTheTags()
    {
        var world = TwoOutputs();
        world = Edited(world, 1, w => w with { Tag = "ws=0,0" });
        world = Edited(world, 2, w => w with { Tag = "ws=2,1", HiddenByPolicy = true });
        var (_, opened) = Opened(world);
        var cell = (uint c, uint r) => opened.Groups.Single(g => g.Output!.Connector == "DP-0" && g.Cell == new GridCell(c, r)).Id;
        Assert.Equal(cell(0, 0), In(opened, 1).Group);
        Assert.Equal(cell(2, 1), In(opened, 2).Group);
        Assert.False(In(opened, 2).HiddenByPolicy);
        Assert.True(opened.HiddenByGroup(In(opened, 2)));
        Assert.Equal(cell(0, 0), opened.Outputs[0].ActiveGroup);
    }

    /// <summary>A policy of the first stage leaves out what the second stage has, and says so once.</summary>
    [Fact]
    public void AStage1PolicyLeavesOutTheSecondStagesDeclarations()
    {
        var log = new StringWriter();
        var policy = new PolicyBuilder(new PolicyContext { Log = log })
            .Bind("Mod+Q", FocusedWindow.Close())
            .SnapZones(SnapZone.Wayfire())
            .Animate(AnimationTrigger.Close, Transition.Zap(TimeSpan.FromMilliseconds(250)))
            .Build();
        var opening = policy.Connected(TwoOutputs());
        Assert.IsType<Command.SetBindings>(Assert.Single(opening));
        Assert.Single(log.ToString().Split(Environment.NewLine, StringSplitOptions.RemoveEmptyEntries), l => l.Contains("stage 2"));
        Assert.Single(DefaultPolicy.Create(new PolicyContext { Log = TextWriter.Null }).Connected(TwoOutputs()));
    }

    /// <summary>m4-stage2-freeze 7.2: a request to switch a group comes to the policy, which allows it by default.</summary>
    [Fact]
    public void ARequestToSwitchAGroupIsAllowedByDefault()
    {
        var request = new W.Request
        {
            Seq = 3,
            BudgetMs = 100,
            ActivateGroup = new W.ActivateGroupRequest
            {
                Output = new W.PolicyOutputId { Value = 1 },
                Group = new W.GroupId { Value = 9 },
                Cause = W.GroupSwitchCause.Expo,
            },
        };
        var asked = Assert.IsType<Request.ActivateGroup>(WireMapping.ToSdk(request));
        Assert.Equal((new OutputId(1), new GroupId(9), GroupSwitchCause.Expo), (asked.Output, asked.Group, asked.Cause));
        var reply = DefaultPolicy.Create(Stage2).Decide(Desk(), asked).Reply;
        Assert.Equal(new Reply.ActivateGroup(true), reply);
        Assert.True(WireMapping.ToWire(reply).ActivateGroup.Allow);
        var refused = new PolicyBuilder(Stage2).AllowGroupSwitch((_, _) => false).Build().Decide(Desk(), asked).Reply;
        Assert.Equal(new Reply.ActivateGroup(false), refused);
    }

    /// <summary>
    /// CP-M4-2 K4-2 (<see cref="PolicyBuilder.Workspaces"/>): the first monitor, which shows its
    /// workspace (2, 1) with window 1 on it, goes; kokeWM moves its windows onto the second (their
    /// homes say where they were) and keeps their groups. When it comes back, kokeWM shows its
    /// first group there; the policy puts the windows back home and shows the workspace the
    /// monitor showed, so that window 1 is seen again. With <paramref name="restart"/>, the policy
    /// starts again while the monitor is away, and finds that workspace in the windows' tags.
    /// </summary>
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void AMonitorThatComesBackShowsTheWorkspaceItShowed(bool restart)
    {
        var policy = DefaultPolicy.Create(Stage2);
        var opening = policy.Connected(TwoOutputs());
        var world = Applied(TwoOutputs(), opening);
        var bindings = opening.OfType<Command.SetBindings>().Single().Bindings;
        IReadOnlyList<Command> Pressed(string keys)
        {
            var callback = ((BindingAction.Callback)bindings.Single(b => b.Spec == keys).Action).Id;
            return ((Reply.Run)policy.Decide(world, new Request.Binding(callback)).Reply).Commands;
        }
        foreach (var keys in new[] { "Ctrl+Shift+Mod+Right", "Ctrl+Shift+Mod+Right", "Ctrl+Shift+Mod+Down" })
            world = Applied(world, Pressed(keys));
        var shown = world.Groups.Single(g => g.Output!.Connector == "DP-0" && g.Cell == new GridCell(2, 1)).Id;
        var first = world.Groups.Single(g => g.Output!.Connector == "DP-0" && g.Cell == new GridCell(0, 0)).Id;
        Assert.Equal(shown, world.Outputs[0].ActiveGroup);
        Assert.Equal(shown, In(world, 1).Group);

        var monitor = world.Outputs[0];
        var homes = world.Windows.Where(w => w.Output == monitor.Id).ToDictionary(w => w.Id, w => w.Rect);
        world = world with
        {
            Outputs = [world.Outputs[1]],
            Windows = [.. world.Windows.Select(w => homes.TryGetValue(w.Id, out var home)
                ? w with { Output = new OutputId(1), Rect = home with { X = home.X + 1920 }, Home = new Home(monitor.Identity, home) }
                : w)],
        };
        world = Applied(world, policy.Notify(world, new Event.OutputsChanged(world.Outputs)));
        if (restart)
        {
            policy = DefaultPolicy.Create(Stage2);
            world = Applied(world, policy.Connected(world));
        }

        var back = monitor with { Id = new OutputId(7), ActiveGroup = first };
        world = world with { Outputs = [back, .. world.Outputs] };
        var commands = policy.Notify(world, new Event.OutputsChanged(world.Outputs));
        Assert.Contains(new Command.ActivateGroup(back.Id, shown), commands);
        foreach (var (id, home) in homes) Assert.Contains(new Command.Place(id, home), commands);
    }

    /// <summary>
    /// FloatingPolicy's rule (floating.rs), the default: the user's own pick in an overview or a
    /// switcher (which has no token, m4-stage2-freeze 3) is allowed; a client must have held the keyboard.
    /// </summary>
    [Fact]
    public void TheUsersPickInAnOverviewOrASwitcherIsAllowedByDefault()
    {
        var (policy, world) = Opened(TwoOutputs());
        Reply Verdict(ActivationSource source, bool fromFocused) =>
            policy.Decide(world, new Request.Activate(Id(1), new ActivationToken(fromFocused)) { Source = source }).Reply;
        Assert.Equal(new Reply.Allow(true), Verdict(ActivationSource.Overview, false));
        Assert.Equal(new Reply.Allow(true), Verdict(ActivationSource.Switcher, false));
        Assert.Equal(new Reply.Allow(true), Verdict(ActivationSource.Client, true));
        Assert.Equal(new Reply.Allow(false), Verdict(ActivationSource.Client, false));
        var wire = new W.Request
        {
            Activate = new W.Activate { Id = new W.PolicyWindowId { Index = 1 }, Source = W.ActivationSource.Overview },
        };
        Assert.Equal(new Reply.Allow(true), policy.Decide(world, WireMapping.ToSdk(wire)!).Reply);
        Assert.True(Activation.FromFocused(world, new Request.Activate(Id(1), new ActivationToken(false)) { Source = ActivationSource.Switcher }));
    }

    /// <summary>The world's groups, the outputs' and the windows' come from the wire, and so does who asks an activation.</summary>
    [Fact]
    public void TheWorldsGroupsComeFromTheWire()
    {
        var wire = new W.World
        {
            Serial = 4,
            Groups = { new W.GroupDecl { Id = new W.GroupId { Value = 7 }, Name = "7", Cell = new W.GridCell { Column = 1, Row = 2 } } },
            Outputs = { new W.OutputInfo { Id = new W.PolicyOutputId { Value = 1 }, ActiveGroup = new W.GroupId { Value = 7 } } },
            Windows = { new W.WindowInfo { Id = new W.PolicyWindowId { Index = 1 }, Group = new W.GroupId { Value = 7 } } },
        };
        var world = WireMapping.ToSdk(wire);
        Assert.Equal([new GroupDecl { Id = new GroupId(7), Name = "7", Cell = new GridCell(1, 2) }], world.Groups);
        Assert.Equal(new GroupId(7), world.Outputs[0].ActiveGroup);
        Assert.Equal(new GroupId(7), world.Windows[0].Group);
        var activate = new W.Request
        {
            Activate = new W.Activate { Id = new W.PolicyWindowId { Index = 1 }, Source = W.ActivationSource.Switcher },
        };
        Assert.Equal(ActivationSource.Switcher, Assert.IsType<Request.Activate>(WireMapping.ToSdk(activate)).Source);
    }
}
