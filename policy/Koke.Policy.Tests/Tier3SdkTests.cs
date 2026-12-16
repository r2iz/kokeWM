// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Default;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The SDK of the contract's stage 3 (m6-plan K3; m6-stage3-freeze 2, 3): the taskbars' requests,
/// which a policy allows unless it says otherwise (one of API 2 too), the default policy's
/// answers, and what a session of stage 2 leaves out.
/// </summary>
public class Tier3SdkTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    const string Name = "koke-policy-test";

    static readonly PolicyContext Stage3 = new() { ProtocolVersion = 3, Log = TextWriter.Null };

    static W.Request Toplevel(ulong seq, uint window, W.ToplevelAction action) => new()
    {
        Seq = seq,
        BudgetMs = 100,
        Toplevel = new W.ToplevelRequest { Id = new W.PolicyWindowId { Index = window, Generation = 1 }, Action = action },
    };

    static W.ToplevelAction Activate => new() { Activate = new W.Empty() };

    static W.FromPolicy Allowed(ulong seq, bool allowed) => new() { Answer = new W.Answer { Seq = seq, Reply = new W.Reply { Allow = allowed } } };

    static W.World WireWorld => new() { Serial = 1, KeyboardOwnerKind = W.OwnerKind.None };

    /// <summary>A policy that throws on any request but a placement (a policy that knows no taskbar).</summary>
    sealed class PlacesOnly : IPolicy
    {
        public Decision Decide(World world, Request request) => request is Request.Manage
            ? new(RecordingPolicy.PlacedAt(1, world.Serial))
            : throw new ArgumentOutOfRangeException(nameof(request), request, "only placements");

        public IReadOnlyList<Command> Notify(World world, Event e) => [];
    }

    [Fact]
    public void ATaskbarsRequestIsReadAsTheSdksToplevelRequest()
    {
        var wire = Toplevel(4, 2, new W.ToplevelAction { SetFullscreen = new W.FullscreenAction { Fullscreen = true, Output = new W.PolicyOutputId { Value = 1 } } });
        Assert.Equal(new Request.Toplevel(new WindowId(2, 1), new ToplevelAction.SetFullscreen(true, new OutputId(1))), WireMapping.ToSdk(wire));
        Assert.Equal(new Request.Toplevel(new WindowId(2, 1), new ToplevelAction.SetMinimized(true)),
            WireMapping.ToSdk(Toplevel(5, 2, new W.ToplevelAction { SetMinimized = true })));
        // An action newer than this host is a request it does not know.
        Assert.Null(WireMapping.ToSdk(Toplevel(6, 2, new W.ToplevelAction())));
    }

    /// <summary>A policy that does not answer the taskbars allows them: <see cref="IPolicy.DecideToplevel"/>'s default.</summary>
    [Fact]
    public void APolicyThatKnowsNoTaskbarAllowsTheirRequests()
    {
        var serving = Hosts.Serving(new PlacesOnly(), Name);
        serving.Start(3, null);
        serving.See(WireWorld);
        Assert.Equal([Allowed(7, true)], serving.Decide(Toplevel(7, 1, Activate)));
        Assert.Equal([Allowed(8, true)], serving.Decide(Toplevel(8, 1, new W.ToplevelAction { Close = new W.Empty() })));
    }

    /// <summary>A policy written against the SDK's API 2, compiled as the host compiles a source, answers the taskbars by default.</summary>
    [Fact]
    public async Task APolicyOfApi2CompilesAndAllowsTheTaskbars()
    {
        using var dir = new TempDir();
        var source = Samples.Source(dir, "Api2Policy");
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Empty(result.Diagnostics);
        var serving = new GenerationalPolicy(_ => new PlacesOnly(), new GenerationLoader(), null, new ManualClock(), TextWriter.Null, Name, long.MaxValue);
        serving.Start(3, new PolicyImage(source, result.Assembly!));
        serving.See(WireWorld);
        Assert.Equal([Allowed(9, true)], serving.Decide(Toplevel(9, 1, new W.ToplevelAction { SetMaximized = true })));
    }

    /// <summary>
    /// m6-stage3-freeze 3: the default policy allows every request of a taskbar, and an activation
    /// of a window in a group its output does not show comes with the switch to that group.
    /// </summary>
    [Fact]
    public void TheDefaultPolicyAllowsTheTaskbarsAndShowsTheGroupOfTheWindowTheyActivate()
    {
        var (policy, world) = Tier2SdkTests.Opened(Tier2SdkTests.TwoOutputs(), Stage3);
        var other = world.Groups.Single(g => g.Output!.Connector == "DP-0" && g.Cell == new GridCell(2, 0)).Id;
        world = Edited(world, 2, w => w with { Group = other });
        var activated = policy.DecideToplevel(world, new Request.Toplevel(Id(2), new ToplevelAction.Activate()));
        Assert.Equal(new Reply.Allow(true), activated.Reply);
        Assert.Contains(new Command.ActivateGroup(new OutputId(0), other), activated.Along);
        var shown = policy.DecideToplevel(world, new Request.Toplevel(Id(1), new ToplevelAction.Activate()));
        Assert.Equal(new Reply.Allow(true), shown.Reply);
        Assert.DoesNotContain(shown.Along, c => c is Command.ActivateGroup);
        ToplevelAction[] others =
        [
            new ToplevelAction.Close(), new ToplevelAction.SetMinimized(true), new ToplevelAction.SetMaximized(false),
            new ToplevelAction.SetFullscreen(true, new OutputId(1)), new ToplevelAction.SetFullscreen(false, null),
        ];
        foreach (var action in others)
        {
            var decision = policy.DecideToplevel(world, new Request.Toplevel(Id(2), action));
            Assert.Equal(new Reply.Allow(true), decision.Reply);
            Assert.DoesNotContain(decision.Along, c => c is Command.ActivateGroup);
        }
        // Decide hands a taskbar's request to DecideToplevel too.
        Assert.Equal(activated, policy.Decide(world, new Request.Toplevel(Id(2), new ToplevelAction.Activate())));
    }

    [Fact]
    public void ABuiltPolicyAllowsTheTaskbarsAsItsRuleSays()
    {
        var policy = new PolicyBuilder(Stage3)
            .AllowToplevel((_, request) => request.Action is not ToplevelAction.Close)
            .Build();
        var world = DeskWith(1);
        Assert.Equal(new Reply.Allow(false), policy.DecideToplevel(world, new Request.Toplevel(Id(1), new ToplevelAction.Close())).Reply);
        Assert.Equal(new Reply.Allow(true), policy.DecideToplevel(world, new Request.Toplevel(Id(1), new ToplevelAction.Activate())).Reply);
    }

    static UiDecoration Decoration => new()
    {
        Root = new UiNode { Id = new UiNodeId(1), Children = [new UiNode { Id = new UiNodeId(2), Content = new UiContent.ClientArea() }] },
    };

    static Command[] UiCommands =>
    [
        new Command.UiDeclare(new UiSlotId(1), 1, Decoration),
        new Command.UiPatch(new UiSlotId(1), 1, [new UiOp.Remove(new UiNodeId(9))]),
    ];

    /// <summary>
    /// m6-stage3-freeze 2: a session of stage 2 gets none of the policy's UI commands, and the
    /// host warns of each kind once; one of stage 3 gets them all.
    /// </summary>
    [Theory]
    [InlineData(2u)]
    [InlineData(3u)]
    public void TheUiCommandsGoToASessionOfStage3Only(uint stage)
    {
        var log = new StringWriter();
        var policy = new RecordingPolicy { FirstCommands = UiCommands };
        policy.EventAnswers.Enqueue([.. UiCommands, new Command.Focus(Id(1))]);
        var serving = Hosts.Serving(policy, Name, log);
        var opening = serving.Start(stage, null);
        serving.See(WireWorld);
        var told = serving.Notify(new W.Event { ModifiersReleased = new W.Empty() });
        var sent = opening.Concat(told).SelectMany(f => f.Commands.Commands_).Where(c => TierGate.VersionOf(c) == 3).ToList();
        var warnings = log.ToString().Split('\n').Count(l => l.Contains("of the contract has no"));
        if (stage == 2)
        {
            Assert.Empty(sent);
            Assert.Equal(2, warnings);
            Assert.Contains(told.Single().Commands.Commands_, c => c.KindCase == W.Command.KindOneofCase.Focus);
        }
        else
        {
            Assert.Equal([.. UiCommands, .. UiCommands], sent.Select(UiWireReading.ToSdk));
            Assert.Equal(0, warnings);
        }
    }

    /// <summary>
    /// m6-stage3-freeze 2: the UI commands a callback runs (its Reply.Run) go to a session of
    /// stage 3 only too, before the answer in a Commands of their own (CP-M6-4's H4-C1); the
    /// rest of the reply goes to both (CP-M6-2 D3-1).
    /// </summary>
    [Theory]
    [InlineData(2u)]
    [InlineData(3u)]
    public void TheUiCommandsACallbackRunsGoToASessionOfStage3Only(uint stage)
    {
        var log = new StringWriter();
        var policy = new RecordingPolicy();
        policy.RunAnswers.Enqueue([.. UiCommands, new Command.Focus(Id(1))]);
        var serving = Hosts.Serving(policy, Name, log);
        serving.Start(stage, null);
        serving.See(WireWorld);
        var press = new W.Request { Seq = 3, BudgetMs = 50, Binding = new W.Binding { Callback = new W.CallbackId { Value = 1 } } };
        var frames = serving.Decide(press);
        // The UI commands go before the answer, in a Commands of their own (CP-M6-4's H4-C1).
        Assert.Equal(W.FromPolicy.MsgOneofCase.Answer, frames[^1].MsgCase);
        var ran = frames[^1].Answer.Reply.Commands.Commands_;
        Assert.Contains(ran, c => c.KindCase == W.Command.KindOneofCase.Focus);
        Assert.DoesNotContain(ran, c => TierGate.VersionOf(c) == 3);
        var ui = frames.Take(frames.Count - 1).SelectMany(f => f.Commands.Commands_)
            .Where(c => TierGate.VersionOf(c) == 3).Select(UiWireReading.ToSdk).ToList();
        var warnings = log.ToString().Split('\n').Count(l => l.Contains("of the contract has no"));
        if (stage == 2)
        {
            Assert.Empty(ui);
            Assert.Equal(2, warnings);
        }
        else
        {
            Assert.Equal(UiCommands, ui);
            Assert.Equal(0, warnings);
        }
    }
}
