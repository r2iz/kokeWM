// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using static Koke.Policy.Tests.Decorated;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// What the decorations hold of kokeWM's (the slots' declarations, revisions and windows' trees,
/// the images sent) holds once the host sends the commands that made it (CP-M6-2's second run,
/// E4-07): an emission the host does not send, past the contract's frame or thrown, is undone
/// when the next begins.
/// </summary>
public class DecorationEmissionTests
{
    static readonly UiColor Red = Colour.FromHex("#FF0000"), Blue = Colour.FromHex("#0000FF");

    sealed class Labelled : DecorationComponent
    {
        public Bindable<bool> Warm { get; } = new(false);

        public Bindable<string> Label { get; } = new("one");

        public Bindable<bool> Shown { get; } = new(false);

        public UiImage Logo { get; } = Image(11);

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Row { Key = "bar", Background = Warm.Value ? Red : Blue, Children = [new Text(Label.Value) { Key = "label" }] },
                .. Shown.Value ? [new Sprite(Logo) { Key = "logo" }] : Array.Empty<Node>(),
                new ClientArea { Key = "client" },
            ],
        };
    }

    [Fact]
    public void ASmallUpdateAfterAnEmissionThatWasNotSentPatchesFromWhatKokeWmHolds()
    {
        var session = new UiSession();
        var labelled = new Labelled();
        var set = Set(Stage3(session), labelled);
        session.BeginEmission();
        var declared = Declare(set.Open(World()));
        session.Commit();
        var label = Text(declared.Decoration!, "one");
        // A patch the host did not send (its call threw, or came past the frame).
        session.BeginEmission();
        labelled.Label.Value = "two";
        Assert.Single(Flush(set));
        // The next: the text it did not send goes with the small update.
        session.BeginEmission();
        labelled.Warm.Value = true;
        var patch = Assert.IsType<Command.UiPatch>(Assert.Single(Flush(set)));
        session.Commit();
        Assert.Equal(declared.Revision, patch.Revision);
        Assert.Contains(new UiOp.SetText(label.Id, new UiText.Literal("two")), patch.Ops);
        Assert.Contains(patch.Ops, op => op is UiOp.SetStyle);
        // Sent: nothing more.
        Assert.Empty(Flush(set));
    }

    [Fact]
    public void AChangeAfterAnEmissionThatWasNotSentIsSentByTheNextFlushToo()
    {
        var session = new UiSession();
        var labelled = new Labelled();
        var set = Set(Stage3(session), labelled);
        var declared = Declare(set.Open(World()));
        session.BeginEmission();
        labelled.Label.Value = "two";
        Assert.Single(Flush(set));
        session.BeginEmission();
        var patch = Assert.IsType<Command.UiPatch>(Assert.Single(Flush(set)));
        Assert.Equal([new UiOp.SetText(Text(declared.Decoration!, "one").Id, new UiText.Literal("two"))], patch.Ops);
    }

    [Fact]
    public void AnImageOfAnOpeningThatWasNotSentIsSentWithTheNext()
    {
        var session = new UiSession();
        var labelled = new Labelled();
        labelled.Shown.Value = true;
        session.BeginEmission();
        Assert.Contains(new Command.DeclareImage(labelled.Logo), Set(Stage3(session), labelled).Open(World()));
        // The generation did not start (its opening threw past the decorations): the next opens.
        session.BeginEmission();
        var again = Set(Stage3(session), labelled).Open(World());
        Assert.Equal(new Command.DeclareImage(labelled.Logo), again[0]);
        session.Commit();
        session.BeginEmission();
        Assert.IsType<Command.UiDeclare>(Assert.Single(Set(Stage3(session), labelled).Open(World())));
    }

    sealed class Clickable : DecorationComponent
    {
        public Bindable<bool> Snappy { get; } = new(false);

        public List<UiClick> Clicks { get; } = [];

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new IconButton(UiRole.Custom, UiIcon.Close) { Key = "close", Clicked = (_, click) => Clicks.Add(click) },
                new ClientArea { Key = "client" },
                .. Snappy.Value && state.Focused ? [new Box { Key = "dot" }] : Array.Empty<Node>(),
            ],
        };
    }

    [Fact]
    public void ADeclarationThatWasNotSentLeavesTheRevisionKokeWmHolds()
    {
        var session = new UiSession();
        var clickable = new Clickable();
        var set = Set(Stage3(session), clickable);
        var declared = Declare(set.Open(World()));
        var close = Only(declared.Decoration!, n => n.Role == UiRole.Custom);
        session.BeginEmission();
        clickable.Snappy.Value = true;
        Assert.NotEqual(declared.Revision, Declare(Flush(set)).Revision);
        // kokeWM's click on the revision it holds goes to the node's callback.
        session.BeginEmission();
        Handle(set, new Event.UiClicked(declared.Slot, Window1, close.Id, 272, declared.Revision));
        Assert.Single(clickable.Clicks);
    }

    sealed class Moody : DecorationComponent
    {
        public Bindable<bool> Loud { get; } = new(false);

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Text(state.Urgent ? "urgent" : "calm") { Key = "mood", Opacity = Loud.Value ? 1 : 0.5f },
                new ClientArea { Key = "client" },
            ],
        };
    }

    [Fact]
    public void AWindowUnmappedInAnEmissionThatWasNotSentStaysForgotten()
    {
        // J-4085: the undo of an emission the host did not send puts the slots' windows' trees
        // back, but not a window kokeWM told it unmapped meanwhile: kokeWM forgot it.
        var session = new UiSession();
        var moody = new Moody();
        var set = Set(Stage3(session), new PrecomputeLimits { SpaceAtoms = 0, Clock = new StepClock() }, moody);
        session.BeginEmission();
        var declared = Declare(set.Open(World()));
        session.Commit();
        session.BeginEmission();
        var answer = Assert.IsType<Command.UiPatch>(Assert.Single(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], declared.Revision, 1))));
        Assert.Equal(Window1, answer.Window);
        session.Commit();
        // The window unmaps in a call the host does not send.
        session.BeginEmission();
        Handle(set, new Event.WindowUnmapped(Window1));
        // The next: a bindable's change sends the slot's patch alone, no window's.
        session.BeginEmission();
        moody.Loud.Value = true;
        var patch = Assert.IsType<Command.UiPatch>(Assert.Single(Flush(set)));
        Assert.Null(patch.Window);
    }

    [Fact]
    public void WithoutAnEmissionEveryChangeHoldsAtOnce()
    {
        var labelled = new Labelled();
        var set = Set(Stage3(), labelled);
        Declare(set.Open(World()));
        labelled.Label.Value = "two";
        Assert.Single(Flush(set));
        Assert.Empty(Flush(set));
    }

    // The host's part: a call whose frames are past the contract's is not sent, and the
    // decorations' next patch carries what it did not send.

    static W.World WireWorld => new()
    {
        Serial = 1,
        KeyboardOwnerKind = W.OwnerKind.None,
    };

    [Fact]
    public void TheHostCommitsWhatItSendsAlone()
    {
        var labelled = new Labelled();
        bool huge = false;
        var serving = new GenerationalPolicy(
            context => new PolicyBuilder(context)
                .Decorate(labelled)
                .On<Event.ModifiersReleased>((c, _) =>
                {
                    if (huge) c.Spawn("echo", new string('x', 2 << 20));
                })
                .Build(),
            new GenerationLoader(), null, TimeProvider.System, TextWriter.Null, "koke-policy-test", long.MaxValue);
        var opening = serving.Start(3, null);
        var declare = opening.SelectMany(f => f.Commands?.Commands_ ?? []).Single(c => c.KindCase == W.Command.KindOneofCase.UiDeclare).UiDeclare;
        serving.See(WireWorld);
        var released = new W.Event { ModifiersReleased = new W.Empty() };
        huge = true;
        labelled.Label.Value = "two";
        Assert.DoesNotContain(serving.Notify(released).SelectMany(f => f.Commands?.Commands_ ?? []), c => c.KindCase == W.Command.KindOneofCase.UiPatch);
        huge = false;
        labelled.Warm.Value = true;
        var patch = serving.Notify(released).SelectMany(f => f.Commands?.Commands_ ?? []).Single(c => c.KindCase == W.Command.KindOneofCase.UiPatch).UiPatch;
        Assert.Equal(declare.Revision, patch.Revision);
        Assert.Contains(patch.Ops, op => op.KindCase == W.UiOp.KindOneofCase.SetText);
        Assert.Contains(patch.Ops, op => op.KindCase == W.UiOp.KindOneofCase.SetStyle);
    }

    // CP-M6-4's H4-C1, route (b): the UI commands an answer was decided with (along it, or in a
    // binding's Run) go before it, in a Commands of their own, as its images do. kokeWM applies
    // them as they come, whatever it does with the answer (holds it past a lock or a map, drops
    // it late): what the SDK holds of the slots is what kokeWM holds, and an AnswerDropped
    // declares nothing again (J-4089 (4), J-4080, J-4629).

    static GenerationalPolicy Serving(Labelled labelled) => new(
        context => new PolicyBuilder(context).Decorate(labelled).Bind("Super+x", c => c.Spawn("true")).Build(),
        new GenerationLoader(), null, TimeProvider.System, TextWriter.Null, "koke-policy-test", long.MaxValue);

    public static TheoryData<string> Answered => ["group switch", "activation", "binding", "taskbar"];

    static W.Request Asked(string kind, ulong seq)
    {
        var request = new W.Request { Seq = seq, BudgetMs = 100 };
        switch (kind)
        {
            case "group switch":
                request.ActivateGroup = new W.ActivateGroupRequest
                {
                    Output = new W.PolicyOutputId { Value = 1 },
                    Group = new W.GroupId { Value = 1 },
                    Cause = W.GroupSwitchCause.Expo,
                };
                break;
            case "activation":
                request.Activate = new W.Activate { Id = new W.PolicyWindowId { Index = 1 }, Source = W.ActivationSource.Switcher };
                break;
            case "binding":
                request.Binding = new W.Binding { Callback = new W.CallbackId { Value = 1 } };
                break;
            default:
                request.Toplevel = new W.ToplevelRequest { Id = new W.PolicyWindowId { Index = 1 }, Action = new W.ToplevelAction { Activate = new W.Empty() } };
                break;
        }
        return request;
    }

    static W.Event Dropped(ulong seq) => new() { AnswerDropped = new W.AnswerDropped { Seq = seq } };

    static IEnumerable<W.Command> CommandsOf(IEnumerable<W.FromPolicy> frames) => frames.SelectMany(f => f.Commands?.Commands_ ?? []);

    static bool IsUi(W.Command command) => command.KindCase is W.Command.KindOneofCase.UiDeclare
        or W.Command.KindOneofCase.UiPatch or W.Command.KindOneofCase.DeclareCursor;

    [Theory]
    [MemberData(nameof(Answered))]
    public void AnAnswersUiGoesBeforeItInCommandsOfItsOwn(string kind)
    {
        var labelled = new Labelled();
        var serving = Serving(labelled);
        var declare = CommandsOf(serving.Start(3, null)).Single(c => c.KindCase == W.Command.KindOneofCase.UiDeclare).UiDeclare;
        serving.See(WireWorld);
        labelled.Label.Value = "two";
        var frames = serving.Decide(Asked(kind, 7));
        int at = frames.ToList().FindIndex(f => f.MsgCase == W.FromPolicy.MsgOneofCase.Answer);
        var answer = frames[at].Answer;
        Assert.Equal(at + 1, frames.Count);
        Assert.DoesNotContain(answer.Along?.Commands_ ?? [], IsUi);
        Assert.DoesNotContain(answer.Reply.Commands?.Commands_ ?? [], IsUi);
        var patch = CommandsOf(frames.Take(at)).Single(c => c.KindCase == W.Command.KindOneofCase.UiPatch).UiPatch;
        Assert.Equal(declare.Revision, patch.Revision);
        // A binding's other commands stay in its answer.
        if (kind == "binding") Assert.Contains(answer.Reply.Commands?.Commands_ ?? [], c => c.KindCase == W.Command.KindOneofCase.Spawn);
        // kokeWM applied the patch as it came: the answer dropped declares nothing again.
        Assert.Empty(serving.Notify(Dropped(7)));
        Assert.Empty(serving.Notify(new W.Event { ModifiersReleased = new W.Empty() }));
    }

    [Fact]
    public void AnAnswerWithoutUiGoesAlone()
    {
        var labelled = new Labelled();
        var serving = Serving(labelled);
        serving.Start(3, null);
        serving.See(WireWorld);
        var frames = serving.Decide(Asked("group switch", 7));
        Assert.Equal(W.FromPolicy.MsgOneofCase.Answer, Assert.Single(frames).MsgCase);
        Assert.Empty(frames[0].Answer.Along?.Commands_ ?? []);
        Assert.Empty(serving.Notify(Dropped(7)));
    }
}
