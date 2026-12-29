// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using static Koke.Policy.Tests.Decorated;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The decorations at run time (m6-plan K4; ADR-031 decisions 32, 44; m6-stage3-freeze 4's
/// fixtures 13 and 21, C#'s side): a bindable's change as the least patch, the clicks to the
/// nodes' callbacks and the stale ones dropped, the rebuilds answered with the window's patch,
/// the images sent once a connection and again when kokeWM lost them, and what the host makes
/// of them.
/// </summary>
public class DecorationRuntimeTests
{
    static readonly UiColor Red = Colour.FromHex("#FF0000"), Blue = Colour.FromHex("#0000FF");

    sealed class Accent : DecorationComponent
    {
        public Bindable<bool> Warm { get; } = new(false);

        public Bindable<string> Label { get; } = new("one");

        public Bindable<int> Extra { get; } = new(0);

        public Bindable<bool> Snappy { get; } = new(false);

        public List<UiClick> Clicks { get; } = [];

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Row
                {
                    Key = "bar",
                    Background = Warm.Value ? Red : Blue,
                    Children =
                    [
                        new Text(Label.Value) { Key = "label" },
                        .. Enumerable.Range(0, Extra.Value).Select(i => new Icon(UiIcon.Close) { Key = $"x{i}" }),
                        new IconButton(UiRole.Custom, UiIcon.Close) { Key = "close", Clicked = (c, click) => { Clicks.Add(click); c.Close(click.Window); } },
                    ],
                },
                new ClientArea { Key = "client" },
                .. Snappy.Value && state.Focused ? [new Box { Key = "dot" }] : Array.Empty<Node>(),
            ],
        };
    }

    static (DecorationSet Set, Command.UiDeclare Declared) Opened(DecorationComponent decoration, UiSession? session = null)
    {
        var set = Set(Stage3(session), decoration);
        return (set, Declare(set.Open(World())));
    }

    static Command.UiPatch Patch(IReadOnlyList<Command> commands) => Assert.IsType<Command.UiPatch>(Assert.Single(commands));

    [Fact]
    public void ABindablesStyleChangeIsOneSetStyle()
    {
        var accent = new Accent();
        var (set, declared) = Opened(accent);
        var bar = Only(declared.Decoration!, n => n.Style?.Fill is UiFill.Solid);
        accent.Warm.Value = true;
        var patch = Patch(Flush(set));
        Assert.Equal(declared.Slot, patch.Slot);
        Assert.Equal(declared.Revision, patch.Revision);
        Assert.Null(patch.Window);
        Assert.Equal([new UiOp.SetStyle(bar.Id, UiStyleState.Base, bar.Style! with { Fill = new UiFill.Solid(Red) })], patch.Ops);
        // Nothing changed since: nothing is sent.
        Assert.Empty(Flush(set));
        accent.Warm.Value = true;
        Assert.Empty(Flush(set));
    }

    [Fact]
    public void ATextChangeIsSetTextAndChildrenAreInsertedAndRemoved()
    {
        var accent = new Accent();
        var (set, declared) = Opened(accent);
        var label = Text(declared.Decoration!, "one");
        accent.Label.Value = "two";
        Assert.Equal([new UiOp.SetText(label.Id, new UiText.Literal("two"))], Patch(Flush(set)).Ops);
        accent.Extra.Value = 2;
        var inserted = Patch(Flush(set)).Ops;
        Assert.Equal(2, inserted.Count);
        var bar = Only(declared.Decoration!, n => n.Style?.Fill is UiFill.Solid).Id;
        Assert.Equal([1u, 2u], inserted.Select(op => Assert.IsType<UiOp.Insert>(op)).Select(i => i.Parent == bar ? i.Index : 99));
        accent.Extra.Value = 1;
        var removed = Assert.IsType<UiOp.Remove>(Assert.Single(Patch(Flush(set)).Ops));
        Assert.Equal(((UiOp.Insert)inserted[1]).Node.Id, removed.Id);
    }

    [Fact]
    public void AChangeOfTheSpaceDeclaresTheSlotAgain()
    {
        var accent = new Accent();
        var (set, declared) = Opened(accent);
        Assert.Null(declared.Decoration!.Space);
        accent.Snappy.Value = true;
        var again = Declare(Flush(set));
        Assert.Equal(declared.Slot, again.Slot);
        Assert.NotEqual(declared.Revision, again.Revision);
        Assert.Equal([State(UiStateAtom.Focused)], again.Decoration!.Space!.Atoms);
    }

    [Fact]
    public void AClickGoesToItsNodesCallbackAndAStaleOneIsDropped()
    {
        var accent = new Accent();
        var (set, declared) = Opened(accent);
        var close = Only(declared.Decoration!, n => n.Role == UiRole.Custom);
        Assert.Equal([new Command.Close(Window1)], Handle(set, new Event.UiClicked(declared.Slot, Window1, close.Id, 272, declared.Revision)));
        Assert.Equal([new UiClick(Window1, 272)], accent.Clicks);
        // Of another revision (as fixture 21's Event.ui), of another slot, of a node not custom: nothing.
        Assert.Empty(Handle(set, new Event.UiClicked(declared.Slot, Window1, close.Id, 274, declared.Revision + 1)));
        Assert.Empty(Handle(set, new Event.UiClicked(new UiSlotId(9), Window1, close.Id, 272, declared.Revision)));
        Assert.Empty(Handle(set, new Event.UiClicked(declared.Slot, Window1, declared.Decoration!.Root.Id, 272, declared.Revision)));
        Assert.Single(accent.Clicks);
    }

    sealed class Titled : DecorationComponent
    {
        public Bindable<bool> Loud { get; } = new(false);

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Text(state.Title.StartsWith("vim") ? "editor" : "other") { Key = "kind", Opacity = Loud.Value ? 1 : 0.5f },
                new Text(state.Urgent ? "urgent" : "calm") { Key = "mood" },
                new ClientArea(),
            ],
        };
    }

    [Fact]
    public void ARebuildNoticeIsAnsweredWithTheWindowsPatch()
    {
        var limits = new PrecomputeLimits { SpaceAtoms = 0, Clock = new StepClock() };
        var titled = new Titled();
        var set = Set(Stage3(), limits, titled);
        var declared = Declare(set.Open(World()));
        var rebuild = declared.Decoration!.RebuildOn!;
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Urgent)], Title = true }, rebuild);
        var other = Text(declared.Decoration!, "other");
        var calm = Text(declared.Decoration!, "calm");
        var world = World(title: "vim notes");
        var answer = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], declared.Revision, 11), world));
        Assert.Equal(Window1, answer.Window);
        Assert.Equal(11u, answer.RebuildId);
        Assert.Equal(declared.Revision, answer.Revision);
        Assert.Equal([new UiOp.SetText(other.Id, new UiText.Literal("editor")), new UiOp.SetText(calm.Id, new UiText.Literal("urgent"))], answer.Ops);
        // A notice of another revision is not answered.
        Assert.Empty(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [false], declared.Revision + 1, 12), world));
        // A bindable's change sends the slot's patch, then the window's again (no rebuild id).
        titled.Loud.Value = true;
        var after = Flush(set, world).Cast<Command.UiPatch>().ToList();
        Assert.Equal(2, after.Count);
        Assert.Null(after[0].Window);
        Assert.Equal([new UiOp.SetStyle(other.Id, UiStyleState.Base, new UiStyle { Opacity = 1 })], after[0].Ops);
        Assert.Equal(Window1, after[1].Window);
        Assert.Null(after[1].RebuildId);
        Assert.Equal(answer.Ops, after[1].Ops);
        // A window that went has no patch to send again.
        Handle(set, new Event.WindowUnmapped(Window1), world);
        titled.Loud.Value = false;
        Assert.Null(Patch(Flush(set, world)).Window);
    }

    sealed class Reshaped : DecorationComponent
    {
        public Bindable<bool> Across { get; } = new(false);

        protected override Node Build(DecorationState state) =>
            state.Title.StartsWith("row") || Across.Value
                ? new Row { Children = [new Text("row") { Key = "kind" }, new ClientArea { Key = "client" }] }
                : state.Title.StartsWith("bare")
                    ? new Column { Children = [new Text("bare") { Key = "kind" }] }
                    : new Column { Children = [new Text("column") { Key = "kind" }, new ClientArea { Key = "client" }] };
    }

    [Fact]
    public void ARootOfAnotherIdIsDeclaredAgainNotPatched()
    {
        // No patch replaces a root by another id (kokeWM's Replace names the node it replaces).
        var reshaped = new Reshaped();
        var (set, declared) = Opened(reshaped);
        reshaped.Across.Value = true;
        var again = Declare(Flush(set));
        Assert.Equal(declared.Slot, again.Slot);
        Assert.NotEqual(declared.Revision, again.Revision);
        Assert.NotEqual(declared.Decoration!.Root.Id, again.Decoration!.Root.Id);
        Assert.Empty(Flush(set));
    }

    [Fact]
    public void AWindowsTreeThatCannotBePatchedOrBuiltIsAnsweredWithTheSlots()
    {
        // A window's tree whose root has another id than the slot's, or that Build cannot make
        // (no ClientArea), keeps the slot's tree: the answer is an empty patch, not a throw.
        var set = Set(Stage3(), new Reshaped());
        var declared = Declare(set.Open(World()));
        Assert.True(declared.Decoration!.RebuildOn!.Title);
        foreach (var (title, id) in new[] { ("row of things", 5u), ("bare window", 6u) })
        {
            var answer = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, id), World(title: title)));
            Assert.Equal((Window1, id), (answer.Window!.Value, answer.RebuildId!.Value));
            Assert.Empty(answer.Ops);
        }
        // A title it can build is the window's patch still.
        var patch = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 7), World(title: "other")));
        Assert.Empty(patch.Ops);
    }

    sealed class Branchy : DecorationComponent
    {
        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Text(state.Title.StartsWith("vim") ? state.Maximized ? "big editor" : "editor" : "other") { Key = "kind" },
                new ClientArea(),
            ],
        };
    }

    [Fact]
    public void AnAtomFirstReadInAWindowsRebuildIsDeclaredInTheSlot()
    {
        var set = Set(Stage3(), new Branchy());
        var declared = Declare(set.Open(World()));
        Assert.Null(declared.Decoration!.Space);
        var world = World(title: "vim notes");
        // The notice is answered (the atom false there), then the slot is declared again with it.
        var commands = Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 3), world);
        Assert.Equal(2, commands.Count);
        var answer = Assert.IsType<Command.UiPatch>(commands[0]);
        Assert.Equal((Window1, 3u, declared.Revision), (answer.Window!.Value, answer.RebuildId!.Value, answer.Revision));
        Assert.Equal([new UiOp.SetText(Text(declared.Decoration, "other").Id, new UiText.Literal("editor"))], answer.Ops);
        var again = Assert.IsType<Command.UiDeclare>(commands[1]);
        Assert.Equal(declared.Slot, again.Slot);
        Assert.NotEqual(declared.Revision, again.Revision);
        Assert.Equal([State(UiStateAtom.Maximized)], again.Decoration!.Space!.Atoms);
        Assert.True(again.Decoration.RebuildOn!.Title);
        // The new declaration's notice: the window's tree switches on the atom, and nothing is learned again.
        var patch = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], again.Revision, 4), world));
        Assert.Equal(4u, patch.RebuildId);
        var texts = patch.Ops.OfType<UiOp.Insert>().SelectMany(i => Nodes(i.Node)).Where(n => n.Content is UiContent.Text).ToList();
        Assert.Equal(["editor", "big editor"], texts.Select(n => ((UiText.Literal)((UiContent.Text)n.Content).Value).Value));
        Assert.Equal([UiMask.Of(0), UiMask.Of(1)], texts.Select(n => n.Present));
    }

    // What a window is called is in its tree while it has the focus alone.
    sealed class CalledInFocus : DecorationComponent
    {
        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Text(state.Focused ? $"{state.Title} of {state.AppId}" : "-") { Key = "title" },
                new ClientArea(),
            ],
        };
    }

    // The same past the space: the 8 atoms read before the focus take it all.
    sealed class CalledPastTheSpace : DecorationComponent
    {
        protected override Node Build(DecorationState state)
        {
            bool[] before =
            [
                state.Hovered, state.Pressed, state.Maximized, state.Fullscreen,
                state.SnappedLeft, state.SnappedRight, state.SnappedTop, state.SnappedBottom,
            ];
            return new Column
            {
                Children =
                [
                    new Text(state.Focused ? $"{state.Title} of {state.AppId}" : "-") { Key = "title", Opacity = before.Any(on => on) ? 0.5f : 1 },
                    new ClientArea(),
                ],
            };
        }
    }

    [Fact]
    public void ATextFirstReadInAWindowsRebuildIsDeclaredBeforeItIsShown()
    {
        (DecorationComponent, PrecomputeLimits)[] cases =
        [
            (new CalledInFocus(), new PrecomputeLimits { SpaceAtoms = 0, Clock = new StepClock() }),
            (new CalledPastTheSpace(), new PrecomputeLimits { Clock = new StepClock() }),
        ];
        foreach (var (decoration, limits) in cases)
        {
            var set = Set(Stage3(), limits, decoration);
            var declared = Declare(set.Open(World()));
            Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Focused)] }, declared.Decoration!.RebuildOn);
            var world = World(title: "Bank");
            var commands = Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], declared.Revision, 3), world);
            Assert.Equal(2, commands.Count);
            // kokeWM is not to ask for this tree when the title changes: it is answered without.
            var answer = Assert.IsType<Command.UiPatch>(commands[0]);
            Assert.Equal((Window1, 3u, declared.Revision), (answer.Window!.Value, answer.RebuildId!.Value, answer.Revision));
            Assert.Equal([" of "], Texts(answer));
            var again = Assert.IsType<Command.UiDeclare>(commands[1]);
            Assert.NotEqual(declared.Revision, again.Revision);
            Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Focused)], Title = true, AppId = true }, again.Decoration!.RebuildOn);
            // The new declaration's notices: the window is called so in its tree, and nothing is learned again.
            string app = world.Window(Window1)!.AppId;
            foreach (var (title, id) in new[] { ("Bank", 4u), ("News", 5u) })
            {
                var patch = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], again.Revision, id), World(title: title)));
                Assert.Equal(id, patch.RebuildId);
                Assert.Equal([$"{title} of {app}"], Texts(patch));
            }
            // Without the focus it is called nothing, which the declaration is told of all the same.
            Assert.Empty(Texts(Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [false], again.Revision, 6), world))));
        }
    }

    // Its Build with the focus takes a window that is called something alone.
    sealed class Initialed(Func<DecorationState, Node[]> focused) : DecorationComponent
    {
        protected override Node Build(DecorationState state) => new Column { Children = [.. state.Focused ? focused(state) : [], new ClientArea()] };
    }

    [Fact]
    public void ABuildThatTakesNoEmptyTextIsAskedAgainWithTheWindows()
    {
        // Out of the empty text's range, and (a DecorationException) two siblings of one key.
        (Func<DecorationState, Node[]> Focused, string Shown)[] cases =
        [
            (state => [new Text($"{state.Title[0]}")], "B"),
            (state => [new Text(state.Title) { Key = state.Title }, new Text("-") { Key = "" }], "Bank"),
        ];
        foreach (var (focused, shown) in cases)
        {
            var set = Set(Stage3(), new PrecomputeLimits { SpaceAtoms = 0, Clock = new StepClock() }, new Initialed(focused));
            var declared = Declare(set.Open(World()));
            var commands = Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], declared.Revision, 3), World(title: "Bank"));
            Assert.Equal(2, commands.Count);
            var answer = Assert.IsType<Command.UiPatch>(commands[0]);
            Assert.Equal(3u, answer.RebuildId);
            Assert.Empty(answer.Ops);
            var again = Assert.IsType<Command.UiDeclare>(commands[1]);
            Assert.True(again.Decoration!.RebuildOn!.Title);
            var patch = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], again.Revision, 4), World(title: "Bank")));
            Assert.Contains(shown, patch.Ops.OfType<UiOp.Insert>().Select(op => op.Node.Content).OfType<UiContent.Text>().Select(t => Assert.IsType<UiText.Literal>(t.Value).Value));
        }
    }

    [Fact]
    public void ABuildThatThrowsWithItsWindowsTextsThrows()
    {
        var set = Set(Stage3(), new PrecomputeLimits { SpaceAtoms = 0, Clock = new StepClock() }, new Initialed(state => throw new InvalidOperationException(state.Title)));
        var declared = Declare(set.Open(World()));
        var again = Assert.IsType<Command.UiDeclare>(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], declared.Revision, 3), World(title: "Bank"))[^1]);
        var thrown = Assert.Throws<InvalidOperationException>(() => Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], again.Revision, 4), World(title: "Bank")));
        Assert.Equal("Bank", thrown.Message);
    }

    // With the focus it reads the title, and one more state if `urgent`. Its insets read a state too:
    // past the time, which they take while `Slow`, its slot is refused.
    sealed class CalledSlowly(HandClock clock, bool urgent) : DecorationComponent
    {
        public bool Slow { get; set; }

        protected override Insets Insets(DecorationState state)
        {
            if (Slow) clock.Advance(TimeSpan.FromMilliseconds(100));
            return new(top: state.Maximized ? 20u : 30u);
        }

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Text(state.Focused ? state.Title : "-") { Key = "title", Opacity = urgent && state.Focused && state.Urgent ? 0.5f : 1 },
                new ClientArea(),
            ],
        };
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void TheTextsAreDeclaredThoughTheSlotIsPastItsTime(bool urgent)
    {
        var clock = new HandClock();
        var slow = new CalledSlowly(clock, urgent);
        var set = Set(Stage3(), new PrecomputeLimits { SpaceAtoms = 1, Clock = clock }, slow);
        var declared = Declare(set.Open(World()));
        Assert.Equal([State(UiStateAtom.Focused)], declared.Decoration!.RebuildOn!.Atoms);
        slow.Slow = true;
        var commands = Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], declared.Revision, 3), World(title: "Bank"));
        Assert.Equal(2, commands.Count);
        Assert.Equal([""], Texts(Assert.IsType<Command.UiPatch>(commands[0])));
        var again = Assert.IsType<Command.UiDeclare>(commands[1]);
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Focused)], Title = true }, again.Decoration!.RebuildOn);
        Assert.Equal(declared.Decoration.Root, again.Decoration.Root);
        var patch = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [true], again.Revision, 4), World(title: "Bank")));
        Assert.Equal(["Bank"], Texts(patch));
    }

    static IEnumerable<string> Texts(Command.UiPatch patch) => patch.Ops.OfType<UiOp.SetText>().Select(op => Assert.IsType<UiText.Literal>(op.Text).Value);

    // Branchy's tree, whose slot runs (an empty title) take longer than a call's time once armed.
    sealed class SlowSlot : DecorationComponent
    {
        public bool Armed { get; set; }

        protected override Node Build(DecorationState state)
        {
            if (Armed && state.Title.Length == 0) Thread.Sleep(TimeSpan.FromMilliseconds(60));
            return new Column
            {
                Children =
                [
                    new Text(state.Title.StartsWith("vim") ? state.Maximized ? "big editor" : "editor" : "other") { Key = "kind" },
                    new ClientArea(),
                ],
            };
        }
    }

    [Fact]
    public void TheHelpersSetIsNotTimedByTheWallClock()
    {
        // A loaded machine (a whole gate) made a slot's precompute pass a call's 50 ms, and the
        // atom it learned went to the rebuild instead of the space (J-7030): the tests' sets
        // time their precomputes on a clock that stands.
        var slow = new SlowSlot();
        var set = Set(Stage3(), slow);
        var declared = Declare(set.Open(World()));
        slow.Armed = true;
        var commands = Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 3), World(title: "vim notes"));
        var again = Assert.IsType<Command.UiDeclare>(commands[^1]);
        Assert.NotNull(again.Decoration!.Space);
        Assert.Equal([State(UiStateAtom.Maximized)], again.Decoration.Space.Atoms);
    }

    sealed class Matched : DecorationComponent
    {
        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Text(state.AppIdIs("term") ? "term" : "other") { Key = "kind" },
                new Text(state.Title) { Key = "title" },
                new ClientArea(),
            ],
        };
    }

    [Fact]
    public void AWindowsTreeIsInTheSlotsSpaceWithItsMatchers()
    {
        var set = Set(Stage3(), new Matched());
        var declared = Declare(set.Open(World()));
        Assert.Equal([new UiAtom.Matcher(UiMatchField.AppId, UiMatchKind.Exact, "term")], declared.Decoration!.Space!.Atoms);
        var title = Text(declared.Decoration, "");
        var patch = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 1), World(title: "hi")));
        Assert.Equal([new UiOp.SetText(title.Id, new UiText.Literal("hi"))], patch.Ops);
    }

    sealed class Lit : DecorationComponent
    {
        public Bindable<bool> Warm { get; } = new(false);

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Text(state.Focused ? "focused" : "unfocused") { Key = "focus", Background = Warm.Value ? Red : Blue },
                new Text(state.Title.Length > 3 ? "long" : "short") { Key = "title" },
                new ClientArea(),
            ],
        };
    }

    [Fact]
    public void TheOpeningsPrecomputesShareItsTime()
    {
        // Past the opening's time, each slot's atoms go to the rebuild; one that reads none is declared still.
        var limits = new PrecomputeLimits { Clock = new StepClock { Step = TimeSpan.FromMilliseconds(1) }, OpeningTime = TimeSpan.Zero };
        var commands = Set(Stage3(), limits, new Lit(), new Lit(), new Accent()).Open(World()).OfType<Command.UiDeclare>().ToList();
        Assert.Equal(3, commands.Count);
        foreach (var lit in commands.Take(2))
        {
            Assert.Null(lit.Decoration!.Space);
            Assert.Equal([State(UiStateAtom.Focused)], lit.Decoration.RebuildOn!.Atoms);
        }
        Assert.Null(commands[2].Decoration!.RebuildOn);
    }

    [Fact]
    public void AnEventsPrecomputesStayWithinItsCallsTime()
    {
        var clock = new StepClock();
        var limits = new PrecomputeLimits { Clock = clock, CallTime = TimeSpan.FromMilliseconds(15) };
        var lit = new Lit();
        var set = Set(Stage3(), limits, lit);
        var declared = Declare(set.Open(World()));
        Assert.Equal([State(UiStateAtom.Focused)], declared.Decoration!.Space!.Atoms);
        clock.Step = TimeSpan.FromMilliseconds(10);
        // A rebuild past the call's time is answered with the slot's tree.
        var answer = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 7), World(title: "a long title")));
        Assert.Equal(7u, answer.RebuildId);
        Assert.Empty(answer.Ops);
        // A bindable's patch past it moves the atoms to the rebuild (the slot is declared again).
        lit.Warm.Value = true;
        var again = Declare(Flush(set));
        Assert.Null(again.Decoration!.Space);
        Assert.Equal([State(UiStateAtom.Focused)], again.Decoration.RebuildOn!.Atoms);
    }

    sealed class Pictured(UiImage image) : DecorationComponent
    {
        public Bindable<bool> Shown { get; } = new(true);

        protected override Node Build(DecorationState state) => new Column
        {
            Children = [.. Shown.Value ? [new Sprite(image) { Key = "logo" }] : Array.Empty<Node>(), new Box { Fill = image.Fill(UiAnchor.Window) }, new ClientArea()],
        };
    }

    [Fact]
    public void AnImageIsSentOnceAConnectionBeforeTheDeclarationThatNamesIt()
    {
        var image = Image(7);
        var session = new UiSession();
        var opening = Set(Stage3(session), new Pictured(image)).Open(World());
        Assert.Equal(2, opening.Count);
        Assert.Equal(new Command.DeclareImage(image), opening[0]);
        Assert.IsType<Command.UiDeclare>(opening[1]);
        // A hot reload's generation, on the same connection: kokeWM holds it.
        Assert.IsType<Command.UiDeclare>(Assert.Single(Set(Stage3(session), new Pictured(image)).Open(World())));
        // Another connection sends it again.
        Assert.Equal(2, Set(Stage3(), new Pictured(image)).Open(World()).Count);
    }

    [Fact]
    public void AnEvictedImageIsSentAgainBeforeItsNextUse()
    {
        var image = Image(9);
        var pictured = new Pictured(image);
        var (set, _) = Opened(pictured);
        pictured.Shown.Value = false;
        Patch(Flush(set));
        Assert.Empty(Handle(set, new Event.ImagesEvicted([image.Key])));
        pictured.Shown.Value = true;
        var commands = Flush(set);
        Assert.Equal(new Command.DeclareImage(image), commands[0]);
        Assert.IsType<UiOp.Insert>(Assert.Single(Assert.IsType<Command.UiPatch>(commands[1]).Ops));
    }

    [Fact]
    public void AnUnknownImageSendsTheImageAndTheDeclarationAgainOnce()
    {
        var image = Image(3);
        var (set, declared) = Opened(new Pictured(image));
        var refused = new Event.DeclarationsRefused([new RefusedDeclaration(DeclarationKind.Ui, 1, "an image kokeWM does not hold")
        {
            Reason = DeclarationRefusal.UnknownImage,
            Image = image.Key,
            Slot = declared.Slot,
        }]);
        var again = Handle(set, refused);
        Assert.Equal(new Command.DeclareImage(image), again[0]);
        var redeclared = Assert.IsType<Command.UiDeclare>(again[1]);
        Assert.Equal(declared.Slot, redeclared.Slot);
        Assert.NotEqual(declared.Revision, redeclared.Revision);
        // Once: the same refusal again sends nothing.
        Assert.Empty(Handle(set, refused));
    }

    [Fact]
    public void AStaleRefusalDeclaresTheSlotAgainAndOtherRefusalsAreLeft()
    {
        var (set, declared) = Opened(new Accent());
        Assert.Equal(declared.Slot, Declare(Handle(set, new Event.DeclarationsRefused([new RefusedDeclaration(DeclarationKind.Ui, 0, "stale")
        {
            Reason = DeclarationRefusal.Stale,
            Slot = declared.Slot,
        }]))).Slot);
        Assert.Empty(Handle(set, new Event.DeclarationsRefused([new RefusedDeclaration(DeclarationKind.Ui, 0, "past the budget")
        {
            Reason = DeclarationRefusal.Budget,
            Slot = declared.Slot,
        }])));
    }

    [Fact]
    public void ThePolicyBuilderDecoratesFromStage3Only()
    {
        var log = new StringWriter();
        var stage2 = new PolicyBuilder(new PolicyContext { ProtocolVersion = 2, Log = log }).Decorate(new Accent()).Build();
        Assert.DoesNotContain(stage2.Connected(World()), c => c is Command.UiDeclare);
        Assert.Contains("stage 3", log.ToString());
        var accent = new Accent();
        var stage3 = new PolicyBuilder(Stage3()).Decorate(accent).Build();
        var declared = Declare(stage3.Connected(World()));
        var close = Only(declared.Decoration!, n => n.Role == UiRole.Custom);
        Assert.Equal([new Command.Close(Window1)], stage3.Notify(World(), new Event.UiClicked(declared.Slot, Window1, close.Id, 272, declared.Revision)));
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage3()).Decorate());
    }

    [Fact]
    public void SlotsAreTheDecorationsInOrder()
    {
        var commands = Set(Stage3(), new Accent(), new Titled()).Open(World()).OfType<Command.UiDeclare>().ToList();
        Assert.Equal([new UiSlotId(1), new UiSlotId(2)], commands.Select(c => c.Slot));
        Assert.Equal(2, commands.Select(c => c.Revision).Distinct().Count());
    }

    // A clock that moves only when it is told to.
    sealed class HandClock : TimeProvider
    {
        public TimeSpan Now { get; private set; }

        public void Advance(TimeSpan by) => Now += by;

        public override long TimestampFrequency => TimeSpan.TicksPerSecond;

        public override long GetTimestamp() => Now.Ticks;
    }

    sealed class Heavy(HandClock clock) : DecorationComponent
    {
        public Bindable<bool> Warm { get; } = new(false);

        protected override Node Build(DecorationState state)
        {
            clock.Advance(TimeSpan.FromMilliseconds(10));
            bool[] read = [state.Hovered, state.Pressed, state.Focused, state.Maximized, state.Moving, state.Resizing, state.Urgent, state.Xwayland];
            return new Column
            {
                Children =
                [
                    new Text(string.Concat(read.Select(b => b ? '1' : '0'))) { Key = "bits", Background = Warm.Value ? Red : Blue },
                    new ClientArea(),
                ],
            };
        }
    }

    [Fact]
    public void AnEventsPrecomputeDoesNotSpendItsCallsTimeAgainForEachAtomItMoves()
    {
        // Each Build takes 10 ms: a precompute past the call's 50 ms ends within a Build of it,
        // however many atoms it moves to the rebuild.
        var clock = new HandClock();
        var limits = new PrecomputeLimits { Clock = clock, Time = TimeSpan.FromHours(1), OpeningTime = TimeSpan.FromHours(1), CallTime = TimeSpan.FromMilliseconds(50) };
        var heavy = new Heavy(clock);
        var set = Set(Stage3(), limits, heavy);
        Assert.Equal(8, Declare(set.Open(World())).Decoration!.Space!.Atoms.Count);
        heavy.Warm.Value = true;
        var before = clock.Now;
        var again = Declare(Flush(set));
        Assert.InRange(clock.Now - before, TimeSpan.Zero, limits.CallTime + TimeSpan.FromMilliseconds(10));
        Assert.Null(again.Decoration!.Space);
        Assert.Equal(8, again.Decoration.RebuildOn!.Atoms.Count);
    }

    [Fact]
    public void TheMergeOfTheCombinationsIsTimedToo()
    {
        // Two Builds and over a hundred nodes to lay over each other, on a clock that moves 1 ms
        // a reading: past the slot's 30 ms in the merge, the atom moves to the rebuild.
        var limits = new PrecomputeLimits { Clock = new StepClock { Step = TimeSpan.FromMilliseconds(1) }, Time = TimeSpan.FromMilliseconds(30) };
        var wide = new Lambda(s => new Column
        {
            Children = [new Text(s.Focused ? "focused" : "unfocused"), .. Enumerable.Range(0, 120).Select(i => new Text($"{i}") { Key = $"t{i}" }), new ClientArea()],
        });
        var decoration = Declare(Set(Stage3(), limits, wide).Open(World())).Decoration!;
        Assert.Null(decoration.Space);
        Assert.Equal([State(UiStateAtom.Focused)], decoration.RebuildOn!.Atoms);
    }

    sealed class Branched : DecorationComponent
    {
        public Bindable<string> Accent { get; } = new("red");

        public Bindable<uint> Thick { get; } = new(4);

        protected override Insets Insets(DecorationState state) => new(top: Thick.Value);

        protected override Node Build(DecorationState state) => new Column
        {
            Children = [new Text(state.Title.StartsWith("vim") ? Accent.Value : "plain") { Key = "kind" }, new ClientArea()],
        };
    }

    [Fact]
    public void ABindableReadOnlyInAWindowsRebuildPatchesThatWindow()
    {
        var branched = new Branched();
        var set = Set(Stage3(), branched);
        var declared = Declare(set.Open(World()));
        var kind = Text(declared.Decoration!, "plain");
        var world = World(title: "vim notes");
        var answer = Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 1), world));
        Assert.Equal([new UiOp.SetText(kind.Id, new UiText.Literal("red"))], answer.Ops);
        branched.Accent.Value = "blue";
        var patch = Patch(Flush(set, world));
        Assert.Equal((Window1, declared.Revision), (patch.Window!.Value, patch.Revision));
        Assert.Equal([new UiOp.SetText(kind.Id, new UiText.Literal("blue"))], patch.Ops);
        // Gone, the window's tree is no longer watched.
        Handle(set, new Event.WindowUnmapped(Window1), world);
        branched.Accent.Value = "green";
        Assert.Empty(Flush(set, world));
    }

    [Fact]
    public void ABindableReadOnlyInInsetsPatchesTheInsets()
    {
        var branched = new Branched();
        var (set, declared) = Opened(branched);
        Assert.Equal(new UiInsets(4, 0, 0, 0), declared.Decoration!.Insets);
        branched.Thick.Value = 6;
        var patch = Patch(Flush(set));
        Assert.Null(patch.Window);
        Assert.Equal([new UiOp.SetInsets(new UiInsets(6, 0, 0, 0), [])], patch.Ops);
    }

    sealed class Fragile(HandClock clock) : DecorationComponent
    {
        public Bindable<bool> Across { get; } = new(false);

        public Bindable<bool> Slow { get; } = new(false);

        public List<UiClick> Clicks { get; } = [];

        protected override Node Build(DecorationState state)
        {
            bool across = Across.Value, slow = Slow.Value, vim = state.Title.StartsWith("vim");
            if (slow && vim) clock.Advance(TimeSpan.FromMilliseconds(100));
            Node[] children =
            [
                new Text(vim ? "editor" : "other") { Key = "kind" },
                new Text(state.Focused ? "focused" : "unfocused") { Key = "focus" },
                new IconButton(UiRole.Custom, UiIcon.Close) { Key = "close", Clicked = (_, click) => Clicks.Add(click) },
                new ClientArea { Key = "client" },
            ];
            return across && vim ? new Row { Children = children } : new Column { Children = children };
        }
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void AWindowsTreeThatCannotBeBuiltAgainInAFlushFallsBackToTheSlots(bool slow)
    {
        // kokeWM keeps a window's patch over the slot's patches until an empty one: the window
        // whose tree a flush cannot build (its root another, or past the call's time) is sent
        // one, and its clicks are the slot's since.
        var clock = new HandClock();
        var fragile = new Fragile(clock);
        var set = Set(Stage3(), new PrecomputeLimits { Clock = clock }, fragile);
        var declared = Declare(set.Open(World()));
        Assert.Equal([State(UiStateAtom.Focused)], declared.Decoration!.Space!.Atoms);
        var world = World(title: "vim notes");
        Assert.NotEmpty(Patch(Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 1), world)).Ops);
        (slow ? fragile.Slow : fragile.Across).Value = true;
        var patch = Patch(Flush(set, world));
        Assert.Equal((Window1, declared.Revision), (patch.Window!.Value, patch.Revision));
        Assert.Null(patch.RebuildId);
        Assert.Empty(patch.Ops);
        var close = Only(declared.Decoration, n => n.Role == UiRole.Custom);
        Handle(set, new Event.UiClicked(declared.Slot, Window1, close.Id, 272, declared.Revision), world);
        Assert.Equal([new UiClick(Window1, 272)], fragile.Clicks);
    }

    [Fact]
    public void AWindowPastTheCallsTimeIsNotBuiltAtAll()
    {
        // The slot's first Build call is let through past the deadline (it has nothing else), a
        // window's is not: it has the slot's tree.
        var clock = new HandClock();
        var fragile = new Fragile(clock);
        var set = Set(Stage3(), new PrecomputeLimits { Clock = clock }, fragile);
        var declared = Declare(set.Open(World()));
        var window2 = new WindowId(2, 1);
        var world = new World
        {
            Serial = 1,
            Windows = [.. new[] { Window1, window2 }.Select(id => new WindowInfo { Id = id, Title = "vim notes", Rect = new Rect(0, 0, 200, 150) })],
        };
        foreach (var (id, rebuild) in new[] { (Window1, 1u), (window2, 2u) })
            Assert.NotEmpty(Patch(Handle(set, new Event.UiStateNotice(declared.Slot, id, [], declared.Revision, rebuild), world)).Ops);
        fragile.Slow.Value = true;
        var before = clock.Now;
        var patches = Flush(set, world).Cast<Command.UiPatch>().ToList();
        Assert.Equal([Window1, window2], patches.Select(p => p.Window!.Value));
        Assert.All(patches, p => Assert.Empty(p.Ops));
        Assert.Equal(TimeSpan.FromMilliseconds(100), clock.Now - before);
    }

    sealed class SlowTitled(HandClock clock) : DecorationComponent
    {
        public Bindable<bool> Slow { get; } = new(false);

        protected override Node Build(DecorationState state)
        {
            bool vim = state.Title.StartsWith("vim");
            if (Slow.Value && vim) clock.Advance(TimeSpan.FromMilliseconds(100));
            return new Column { Children = [new Text(vim ? "editor" : "other") { Key = "kind" }, new ClientArea()] };
        }
    }

    [Fact]
    public void AWindowPastTheCallsTimeIsNotBuiltEvenInASpaceWithoutAtoms()
    {
        // A slot whose space has no atoms is let through past the deadline (nothing moves to the
        // rebuild); its windows are not: they have the slot's tree.
        var clock = new HandClock();
        var titled = new SlowTitled(clock);
        var set = Set(Stage3(), new PrecomputeLimits { Clock = clock }, titled);
        var declared = Declare(set.Open(World()));
        Assert.Null(declared.Decoration!.Space);
        var window2 = new WindowId(2, 1);
        var world = new World
        {
            Serial = 1,
            Windows = [.. new[] { Window1, window2 }.Select(id => new WindowInfo { Id = id, Title = "vim notes", Rect = new Rect(0, 0, 200, 150) })],
        };
        foreach (var (id, rebuild) in new[] { (Window1, 1u), (window2, 2u) })
            Assert.NotEmpty(Patch(Handle(set, new Event.UiStateNotice(declared.Slot, id, [], declared.Revision, rebuild), world)).Ops);
        titled.Slow.Value = true;
        var before = clock.Now;
        var patches = Flush(set, world).Cast<Command.UiPatch>().ToList();
        Assert.Equal(TimeSpan.FromMilliseconds(100), clock.Now - before);
        Assert.Equal([Window1, window2], patches.Select(p => p.Window!.Value));
        Assert.NotEmpty(patches[0].Ops);
        Assert.Empty(patches[1].Ops);
    }

    // The host's part: an image goes as a message of its own before the commands it comes with,
    // a session of stage 2 sends none, and every generation of a connection shares its UI.

    sealed class Images(UiImage image) : IPolicy
    {
        public Decision Decide(World world, Request request) => new(new Reply.Run([new Command.DeclareImage(image), new Command.Close(Window1)]));

        public IReadOnlyList<Command> Notify(World world, Event e) => [new Command.DeclareImage(image)];

        public IReadOnlyList<Command> Connected(World world) => [new Command.DeclareImage(image), new Command.UiDeclare(new UiSlotId(1), 1, null)];
    }

    static W.World WireWorld => new() { Serial = 1, KeyboardOwnerKind = W.OwnerKind.None };

    [Fact]
    public void TheHostSendsAnImageAsItsOwnMessageBeforeTheCommands()
    {
        var image = Image(5);
        var serving = Hosts.Serving(new Images(image), "koke-policy-test");
        var opening = serving.Start(3, null);
        Assert.Equal(2, opening.Count);
        Assert.Equal(W.FromPolicy.MsgOneofCase.DeclareImage, opening[0].MsgCase);
        Assert.Equal(image.Key.Bytes, opening[0].DeclareImage.Key.ToByteArray());
        Assert.Equal(image.Rgba.ToArray(), opening[0].DeclareImage.Rgba.ToByteArray());
        Assert.Equal((2u, 2u, 120u), (opening[0].DeclareImage.Width, opening[0].DeclareImage.Height, opening[0].DeclareImage.Scale120));
        Assert.Contains(opening[1].Commands.Commands_, c => c.KindCase == W.Command.KindOneofCase.UiDeclare);
        serving.See(WireWorld);
        var answer = serving.Decide(new W.Request { Seq = 3, BudgetMs = 50, Binding = new W.Binding { Callback = new W.CallbackId { Value = 1 } } });
        Assert.Equal([W.FromPolicy.MsgOneofCase.DeclareImage, W.FromPolicy.MsgOneofCase.Answer], answer.Select(f => f.MsgCase));
        Assert.Equal([W.FromPolicy.MsgOneofCase.DeclareImage], serving.Notify(new W.Event { ModifiersReleased = new W.Empty() }).Select(f => f.MsgCase));
        // Stage 2 has no images (warned once).
        var stage2 = Hosts.Serving(new Images(image), "koke-policy-test");
        Assert.DoesNotContain(stage2.Start(2, null), f => f.MsgCase == W.FromPolicy.MsgOneofCase.DeclareImage);
    }
}
