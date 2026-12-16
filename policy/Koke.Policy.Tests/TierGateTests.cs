// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>A host sends kokeWM only what the session's version has (ADR-022 decisions 2, 16).</summary>
public class TierGateTests
{
    static PolicyWindowId Id(uint index) => new() { Index = index };

    static AnimationSpec Fade => new() { Effect = Effect.Fade, DurationMs = 200 };

    static Command[] Version2Commands =>
    [
        new() { ResetDeclarations = new Empty() },
        new() { SetAnimationRules = new SetAnimationRules() },
        new() { DeclareSnapZones = new DeclareSnapZones() },
        new() { DeclareGroups = new DeclareGroups() },
        new() { SetGroup = new SetGroup { Id = Id(1) } },
        new() { ActivateGroup = new ActivateGroup { Output = new PolicyOutputId { Value = 1 }, Group = new GroupId { Value = 2 } } },
        new() { Place = new Place { Id = Id(1), Rect = new Rect { Width = 9, Height = 9 }, Transition = Fade } },
        new() { SetState = new SetState { Id = Id(1), State = WindowState.Maximized, Transition = Fade } },
        new() { SetMinimized = new SetMinimized { Id = Id(1), Minimized = true, Transition = Fade } },
    ];

    static Command[] Version1Commands =>
    [
        new() { Place = new Place { Id = Id(1), Rect = new Rect { Width = 9, Height = 9 } } },
        new() { Focus = Id(1) },
        new() { SetMinimized = new SetMinimized { Id = Id(1), Minimized = true } },
        new() { SetBindings = new SetBindings() },
        new() { SetTag = new SetTag { Id = Id(1), Tag = "ws=1,1" } },
    ];

    [Fact]
    public void EachCommandIsOfTheVersionThatHasIt()
    {
        Assert.All(Version2Commands, c => Assert.Equal(2u, TierGate.VersionOf(c)));
        Assert.All(Version1Commands, c => Assert.Equal(1u, TierGate.VersionOf(c)));
    }

    // Version2Commands' transitions left out: what version 1 has of them.
    static Command[] Untransitioned =>
    [
        new() { Place = new Place { Id = Id(1), Rect = new Rect { Width = 9, Height = 9 } } },
        new() { SetState = new SetState { Id = Id(1), State = WindowState.Maximized } },
        new() { SetMinimized = new SetMinimized { Id = Id(1), Minimized = true } },
    ];

    /// <summary>A command of version 2 is dropped; a command of version 1 goes without its transition.</summary>
    [Fact]
    public void AVersion1SessionDropsVersion2CommandsWithOneWarningAKind()
    {
        var log = new StringWriter();
        var gate = new TierGate(1, log, "host");
        var sent = gate.Commands([.. Version1Commands, .. Version2Commands, .. Version2Commands]);
        Assert.Equal([.. Version1Commands, .. Untransitioned, .. Untransitioned], sent);
        var warnings = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        Assert.Equal(Version2Commands.Length, warnings.Length);
        Assert.False(gate.Along);
        Assert.False(gate.Resets);
    }

    [Fact]
    public void AVersion2SessionSendsThemAll()
    {
        var log = new StringWriter();
        var gate = new TierGate(2, log, "host");
        Command[] all = [.. Version1Commands, .. Version2Commands];
        Assert.Equal(all, gate.Commands(all));
        Assert.Equal("", log.ToString());
        Assert.True(gate.Along);
        Assert.True(gate.Resets);
    }

    static Command[] Version3Commands =>
    [
        new() { UiDeclare = new UiDeclare { Slot = new UiSlotId { Value = 1 }, Revision = 1 } },
        new() { UiPatch = new UiPatch { Slot = new UiSlotId { Value = 1 }, Revision = 1 } },
        // The decoration cursor (the bonus kept: J-4532; the SDK's API is C5's).
        new() { DeclareCursor = new DeclareCursor { Id = new CursorId { Value = 1 } } },
    ];

    [Fact]
    public void TheUiCommandsAreOfVersion3()
    {
        Assert.All(Version3Commands, c => Assert.Equal(3u, TierGate.VersionOf(c)));
    }

    /// <summary>m6-stage3-freeze 2: a session of version 2 gets no UI command and no image; each kind is warned of once.</summary>
    [Fact]
    public void AVersion2SessionDropsTheUiAndItsImagesWithOneWarningAKind()
    {
        var log = new StringWriter();
        var gate = new TierGate(2, log, "host");
        Command[] older = [.. Version1Commands, .. Version2Commands];
        Assert.Equal(older, gate.Commands([.. Version3Commands, .. older, .. Version3Commands]));
        var image = new DeclareImage { Width = 1, Height = 1, Scale120 = 120 };
        Assert.Null(gate.Image(image));
        Assert.Null(gate.Image(image));
        var warnings = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        Assert.Equal(Version3Commands.Length + 1, warnings.Length);
        Assert.Contains(warnings, w => w.Contains("DeclareImage"));
    }

    [Fact]
    public void AVersion3SessionSendsThemAll()
    {
        var log = new StringWriter();
        var gate = new TierGate(3, log, "host");
        Command[] all = [.. Version1Commands, .. Version2Commands, .. Version3Commands];
        Assert.Equal(all, gate.Commands(all));
        var image = new DeclareImage { Width = 1, Height = 1, Scale120 = 120 };
        Assert.Same(image, gate.Image(image));
        Assert.Equal("", log.ToString());
        Assert.True(gate.Along);
        Assert.True(gate.Resets);
    }

    static Reply CommandsReply(params Command[] commands) => new() { Commands = new Commands { Commands_ = { commands } } };

    static Command Focus => new() { Focus = Id(1) };

    /// <summary>
    /// m6-stage3-freeze 2: a reply's own commands (a callback's Reply.Run) go through the same
    /// gate as the commands along with it, in every version (CP-M6-2 D3-1).
    /// </summary>
    [Fact]
    public void AVersion2ReplyDropsUiCommandsButKeepsOlderCommands()
    {
        var log = new StringWriter();
        var gate = new TierGate(2, log, "host");
        Assert.Equal(CommandsReply(Focus), gate.Reply(CommandsReply([.. Version3Commands, Focus])));
        Assert.Equal(CommandsReply(Focus), gate.Reply(CommandsReply([.. Version3Commands, Focus])));
        var warnings = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        Assert.Equal(Version3Commands.Length, warnings.Length);

        var stage3 = new StringWriter();
        var all = CommandsReply([.. Version3Commands, Focus]);
        Assert.Equal(all, new TierGate(3, stage3, "host").Reply(all));
        Assert.Equal("", stage3.ToString());

        var version1 = new StringWriter();
        Assert.Equal(CommandsReply([.. Version1Commands, .. Untransitioned]),
            new TierGate(1, version1, "host").Reply(CommandsReply([.. Version1Commands, .. Version2Commands, .. Version3Commands])));
        Assert.Equal(Version2Commands.Length + Version3Commands.Length,
            version1.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries).Length);
    }

    [Fact]
    public void AVersion1PlacementLeavesOutWhatOnlyVersion2Has()
    {
        var log = new StringWriter();
        var placed = new ManageReply { X = 1, Y = 2, State = WindowState.Normal, Decoration = DecorationMode.Client, Focus = true };
        var animated = new Reply { Manage = new ManageReply(placed) { Open = Fade, Group = new GroupId { Value = 3 } } };
        Assert.Equal(new Reply { Manage = placed }, new TierGate(1, log, "host").Reply(animated));
        Assert.NotEqual("", log.ToString());
        Assert.Equal(animated, new TierGate(2, TextWriter.Null, "host").Reply(animated));
    }

    static AnimationSpec Named => new(Fade) { UserEffect = new EffectId { Value = 7 } };

    static AnimationRule Rule(AnimationTrigger trigger, AnimationSpec spec) => new() { Trigger = trigger, Spec = spec };

    static Command DeclaredEffect => new() { DeclareEffect = new DeclareEffect { Id = new EffectId { Value = 7 } } };

    // Version 4's commands, and the version 2 or 3 commands that carry a part of version 4 (a
    // rule's trigger or a spec's user_effect).
    static Command[] Version4Commands =>
    [
        DeclaredEffect,
        new() { SetAnimationRules = new SetAnimationRules { Rules = { Rule(AnimationTrigger.Open, Fade) } } },
        new() { SetAnimationRules = new SetAnimationRules { Rules = { Rule(AnimationTrigger.Close, Named) } } },
        new() { Place = new Place { Id = Id(1), Rect = new Rect { Width = 9, Height = 9 }, Transition = Named } },
        new() { ActivateGroup = new ActivateGroup { Output = new PolicyOutputId { Value = 1 }, Group = new GroupId { Value = 2 }, Transition = Named } },
    ];

    // Version 4's simulation commands (m7-stage4-freeze 1.3): a simulation and the rules.
    static Command[] SimulationCommands =>
    [
        new() { DeclareSimulation = new DeclareSimulation { Id = new SimulationId { Value = 1 }, Body = new SimulationBody { F64Slots = 64 } } },
        new()
        {
            SetSimulationRules = new SetSimulationRules
            {
                Rules = { new SimulationRule { Simulation = new SimulationId { Value = 1 }, EnabledByConfig = "effects.wobbly.enabled" } },
            },
        },
    ];

    /// <summary>
    /// m7-stage4-freeze 2: DeclareSimulation and SetSimulationRules are version 4's alone: a
    /// session of version 2 or 3 gets neither (each kind warned of once), one of version 4 both.
    /// </summary>
    [Fact]
    public void TheSimulationsAndTheirRulesAreOfVersion4AndNotSentBeforeIt()
    {
        Assert.All(SimulationCommands, c => Assert.Equal(4u, TierGate.VersionOf(c)));
        foreach (uint version in new uint[] { 2, 3 })
        {
            var log = new StringWriter();
            var sent = new TierGate(version, log, "host").Commands([.. SimulationCommands, .. SimulationCommands]);
            Assert.Empty(sent);
            var warnings = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
            Assert.Equal(2, warnings.Length);
            Assert.Contains(warnings, w => w.Contains("DeclareSimulation"));
            Assert.Contains(warnings, w => w.Contains("SetSimulationRules"));
        }
        var four = new StringWriter();
        Assert.Equal(SimulationCommands, new TierGate(4, four, "host").Commands(SimulationCommands));
        Assert.Empty(four.ToString());
    }

    [Fact]
    public void TheEffectsAndTheirRulesAreOfVersion4()
    {
        Assert.All(Version4Commands, c => Assert.Equal(4u, TierGate.VersionOf(c)));
        foreach (var trigger in new[] { AnimationTrigger.GroupSwitch, AnimationTrigger.Restore })
        {
            var rules = new Command { SetAnimationRules = new SetAnimationRules { Rules = { Rule(trigger, Fade) } } };
            Assert.Equal(4u, TierGate.VersionOf(rules));
        }
    }

    /// <summary>
    /// m7-stage4-freeze 2: a session of version 3 (or 2) gets no DeclareEffect; its rules go
    /// without those of version 4's triggers and without user_effect (the built-in `effect`
    /// stands in), and so do the transitions; each kind is warned of once.
    /// </summary>
    [Fact]
    public void AVersion3SessionSendsNoEffectAndItsRulesAsVersion3Has()
    {
        foreach (uint version in new uint[] { 2, 3 })
        {
            var log = new StringWriter();
            var gate = new TierGate(version, log, "host");
            var sent = gate.Commands([.. Version4Commands, .. Version4Commands]);
            Command[] expected =
            [
                new() { SetAnimationRules = new SetAnimationRules() },
                new() { SetAnimationRules = new SetAnimationRules { Rules = { Rule(AnimationTrigger.Close, Fade) } } },
                new() { Place = new Place { Id = Id(1), Rect = new Rect { Width = 9, Height = 9 }, Transition = Fade } },
                new() { ActivateGroup = new ActivateGroup { Output = new PolicyOutputId { Value = 1 }, Group = new GroupId { Value = 2 }, Transition = Fade } },
            ];
            Assert.Equal([.. expected, .. expected], sent);
            var warnings = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
            Assert.Equal(4, warnings.Length);
            Assert.All(warnings, w => Assert.Contains($"version {version} of the contract has no", w));
        }
        var four = new StringWriter();
        Assert.Equal(Version4Commands, new TierGate(4, four, "host").Commands(Version4Commands));
        Assert.Equal("", four.ToString());
    }

    /// <summary>
    /// A snap zone's transition that names a declared effect makes its DeclareSnapZones version
    /// 4's, as a rule's or a command's transition does: a session of version 3 (or 2) sends the
    /// zones without the user_effect (the built-in effect stands in), warned once; kokeWM refuses
    /// the command whole otherwise.
    /// </summary>
    [Fact]
    public void AVersion3SessionSendsSnapZonesWithoutTheirUserEffect()
    {
        static Command Zones(AnimationSpec? transition) => new()
        {
            DeclareSnapZones = new DeclareSnapZones
            {
                Zones = { new SnapZone { Id = new SnapZoneId { Value = 1 } }, new SnapZone { Id = new SnapZoneId { Value = 2 }, Transition = transition } },
            },
        };
        Assert.Equal(4u, TierGate.VersionOf(Zones(Named)));
        Assert.Equal(2u, TierGate.VersionOf(Zones(Fade)));
        Assert.Equal(2u, TierGate.VersionOf(Zones(null)));
        foreach (uint version in new uint[] { 2, 3 })
        {
            var log = new StringWriter();
            Assert.Equal([Zones(Fade), Zones(Fade)], new TierGate(version, log, "host").Commands([Zones(Named), Zones(Named)]));
            Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries));
        }
        Assert.Equal([Zones(Named)], new TierGate(4, TextWriter.Null, "host").Commands([Zones(Named)]));
    }

    [Fact]
    public void AVersion3PlacementLeavesOutTheUserEffect()
    {
        var placed = new ManageReply { X = 1, Y = 2, State = WindowState.Normal, Decoration = DecorationMode.Client, Focus = true };
        var named = new Reply { Manage = new ManageReply(placed) { Open = Named } };
        var log = new StringWriter();
        Assert.Equal(new Reply { Manage = new ManageReply(placed) { Open = Fade } }, new TierGate(3, log, "host").Reply(named));
        Assert.NotEqual("", log.ToString());
        var switched = new Reply { ActivateGroup = new ActivateGroupReply { Allow = true, Transition = Named } };
        Assert.Equal(new Reply { ActivateGroup = new ActivateGroupReply { Allow = true, Transition = Fade } },
            new TierGate(3, TextWriter.Null, "host").Reply(switched));
        Assert.Equal(named, new TierGate(4, TextWriter.Null, "host").Reply(named));
    }

    /// <summary>A version 1 session still drops the rules whole (version 2's), whatever they hold.</summary>
    [Fact]
    public void AVersion1SessionDropsVersion4sRulesWhole()
    {
        var gate = new TierGate(1, TextWriter.Null, "host");
        Assert.Equal([new Command { Place = new Place { Id = Id(1), Rect = new Rect { Width = 9, Height = 9 } } }],
            gate.Commands(Version4Commands));
    }
}
