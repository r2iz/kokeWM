// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Wire;
using static Koke.Policy.Tests.Decorated;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// kokeWM's whole budget of declarations over every slot (m6-plan 4.11's rows of the declaration
/// as a whole; kokeWM's limits.rs <c>BUDGET</c>), as the SDK keeps to it: counted as kokeWM
/// counts, a generation whose decorations are past it does not start, and a change past it keeps
/// the declaration before.
/// </summary>
public class DeclarationBudgetTests
{
    static readonly UiColor Red = Colour.FromHex("#FF0000"), Blue = Colour.FromHex("#0000FF");

    static UiNode Leaf(uint id) => new() { Id = new UiNodeId(id) };

    [Fact]
    public void ADeclarationIsCountedAsKokeWMCountsIt()
    {
        var motion = new UiMotion(
        [
            new UiTrack(UiTrigger.HoverEnter, [new(new UiMotionValue.Opacity(1)), new(new UiMotionValue.Opacity(0.5f)), new(new UiMotionValue.Opacity(1))]),
            new UiTrack(UiTrigger.Press, [new(new UiMotionValue.Rotation(4))]),
        ]);
        var decoration = new UiDecoration
        {
            Root = new UiNode
            {
                Id = new UiNodeId(1),
                Children =
                [
                    Leaf(2) with { Content = new UiContent.Text(new UiText.Literal("héllo")) },
                    Leaf(3) with { Content = new UiContent.Text(new UiText.WindowTitle()) },
                    Leaf(4) with { Motion = motion },
                    Leaf(5) with { Cases = [new UiCase(UiMask.Of(0), new UiStyle { Opacity = 1 }), new UiCase(UiMask.Of(1), new UiStyle { Opacity = 0 })] },
                    Leaf(6) with { Bindings = [new UiBinding(UiBindTarget.Rotation, UiInteraction.Pointer, UiInputComponent.X, [])] },
                    Leaf(7) with { Style = new UiStyle { Fill = Gradient.Linear(180, Red, Blue) } },
                    Leaf(8) with { Hover = new UiStyle { Backdrop = new UiBackdrop { BlurRadius = 8 } } },
                    Leaf(9) with { Cases = [new UiCase(UiMask.Of(1), new UiStyle { Fill = new UiFill.Image(Image(1).Key) })] },
                    // One Aero node however many of its styles are Aero.
                    Leaf(10) with { Style = new UiStyle { Fill = Gradient.Linear(0, Red, Blue) }, Pressed = new UiStyle { Backdrop = new UiBackdrop() } },
                    Leaf(11) with { Style = new UiStyle { Fill = new UiFill.Solid(Red) } },
                ],
            },
        };
        Assert.Equal(
            new DeclarationCounts { Nodes = 11, Text = 6, Tracks = 2, Segments = 4, Cases = 3, Bindings = 1, AeroNodes = 4 },
            DeclarationCounts.Of(decoration));
    }

    [Fact]
    public void ThePlansBudgetIsKokeWMs()
    {
        var plan = DeclarationBudget.Plan;
        Assert.Equal(
            new DeclarationCounts { Nodes = 32_768, Text = 1024 * 1024, Tracks = 16_384, Segments = 65_536, Cases = 65_536, Bindings = 16_384, AeroNodes = 4096 },
            plan.Most);
        Assert.Null(plan.Over(plan.Most));
        Assert.Equal("4096 nodes with rich paint", plan.Over(plan.Most with { AeroNodes = 4097 }));
        Assert.Equal("32768 nodes", plan.Over(plan.Most with { Nodes = 32_769, Cases = 65_537 }));
    }

    static Node Glass(int nodes) => new Column
    {
        Children =
        [
            .. Enumerable.Range(0, nodes).Select(i => new Box { Key = $"g{i}", Fill = Gradient.Linear(180, Red, Blue) }),
            new ClientArea { Key = "client" },
        ],
    };

    [Fact]
    public void DecorationsPastTheWholeBudgetDoNotOpen()
    {
        // Each slot is within its own caps; the two hold 4098 Aero nodes in all.
        var set = Set(Stage3(), new Lambda(_ => Glass(2049)), new Lambda(_ => Glass(2049)));
        var refused = Assert.Throws<DecorationException>(() => set.Open(World()));
        Assert.Contains("4096 nodes with rich paint", refused.Message);
        Assert.Equal(2, Set(Stage3(), new Lambda(_ => Glass(2048)), new Lambda(_ => Glass(2048))).Open(World()).OfType<Command.UiDeclare>().Count());
    }

    sealed class Growing : DecorationComponent
    {
        public Bindable<int> Extra { get; } = new(0);

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Text("title") { Key = "title" },
                .. Enumerable.Range(0, Extra.Value).Select(i => new Box { Key = $"x{i}" }),
                new ClientArea { Key = "client" },
            ],
        };
    }

    [Fact]
    public void AChangePastTheWholeBudgetKeepsTheDeclarationBefore()
    {
        var log = new StringWriter();
        var growing = new Growing();
        var fixedOne = new Lambda(_ => new Column { Children = [new Text("other") { Key = "t" }, new ClientArea { Key = "c" }] });
        var set = new DecorationSet(new PolicyContext { ProtocolVersion = 3, Log = log, Ui = new UiSession() }, [growing, fixedOne], budget: DeclarationBudget.Plan with { Most = DeclarationBudget.Plan.Most with { Nodes = 10 } });
        var opened = set.Open(World()).OfType<Command.UiDeclare>().ToList();
        Assert.Equal(2, opened.Count);
        var before = opened[0];

        // 3 + 6 nodes of the first slot and 3 of the second: past 10.
        growing.Extra.Value = 6;
        Assert.Empty(Flush(set));
        Assert.Contains("10 nodes", log.ToString());

        // Within it again: the patch is against the declaration kokeWM still has.
        growing.Extra.Value = 1;
        var patch = Assert.IsType<Command.UiPatch>(Assert.Single(Flush(set)));
        Assert.Equal(before.Revision, patch.Revision);
        var insert = Assert.IsType<UiOp.Insert>(Assert.Single(patch.Ops));
        Assert.Equal(before.Decoration!.Root.Id, insert.Parent);
    }

    [Fact]
    public void APolicyDecoratesOnce()
    {
        var builder = new PolicyBuilder(Stage3()).Decorate(new Growing());
        Assert.Throws<InvalidOperationException>(() => builder.Decorate(new Growing()));
    }

    // The host's part: no message past the contract's 1 MiB frame (ADR-022 decision 3), which
    // kokeWM would refuse and the host could not write; the call that made it threw.

    sealed class Oversized : IPolicy
    {
        static Command Huge => new Command.UiDeclare(new UiSlotId(1), 1, new UiDecoration
        {
            Root = new UiNode
            {
                Id = new UiNodeId(1),
                Children = [.. Enumerable.Range(2, 300).Select(i => new UiNode { Id = new UiNodeId((uint)i), Content = new UiContent.Text(new UiText.Literal(new string('x', 4000))) })],
            },
        });

        public Decision Decide(World world, Request request) => new(new Reply.Run([Huge]));

        public IReadOnlyList<Command> Notify(World world, Event e) => [Huge];

        public IReadOnlyList<Command> Connected(World world) => [Huge];
    }

    [Fact]
    public void TheHostSendsNoMessagePastTheFrame()
    {
        var log = new StringWriter();
        var serving = Hosts.Serving(new Oversized(), log: log);
        static void Within(IReadOnlyList<W.FromPolicy> frames) =>
            Assert.All(frames, f => Assert.True(f.CalculateSize() <= Frames.DefaultMaxFrame, $"a {f.CalculateSize()}-byte {f.MsgCase}"));
        var opening = serving.Start(3, null);
        Within(opening);
        Assert.DoesNotContain(opening, f => f.MsgCase == W.FromPolicy.MsgOneofCase.Commands && f.Commands.Commands_.Any(c => c.KindCase == W.Command.KindOneofCase.UiDeclare));
        Assert.Contains($"{Frames.DefaultMaxFrame}-byte frame", log.ToString());
        serving.See(new W.World { Serial = 1, KeyboardOwnerKind = W.OwnerKind.None });
        var notified = serving.Notify(new W.Event { ModifiersReleased = new W.Empty() });
        Within(notified);
        Assert.Empty(notified);
        var answer = serving.Decide(new W.Request { Seq = 3, BudgetMs = 50, Binding = new W.Binding { Callback = new W.CallbackId { Value = 1 } } });
        Within(answer);
        Assert.Equal(3ul, Assert.Single(answer, f => f.MsgCase == W.FromPolicy.MsgOneofCase.Answer).Answer.Seq);
    }
}
