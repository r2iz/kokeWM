// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using static Koke.Policy.Tests.Decorated;

namespace Koke.Policy.Tests;

/// <summary>
/// The decoration layer compiled into declarations (m6-plan K4; ADR-031 decisions 30-37, 44, 46):
/// the tree of <c>Build</c> with structural ids, the state it reads precomputed into the slot's
/// combinations (present, cases, insets' cases), what cannot be precomputed degraded into the
/// rebuild's inputs, and the properties' lambdas, transforms, bindings and animations.
/// </summary>
public class DecorationTests
{
    static readonly UiColor Red = Colour.FromHex("#FF0000"), Blue = Colour.FromHex("#0000FF"), Grey = Colour.FromHex("#808080");

    static Node Plain(params Node[] above) => new Column { Children = [.. above, new ClientArea { Grow = 1 }] };

    [Fact]
    public void ATreeThatReadsNoStateIsOneCombinationWithStructuralIds()
    {
        var plain = new Lambda(_ => new ResizeFrame
        {
            Direction = UiDirection.Column,
            Children = [new Row { Role = UiRole.Title, Height = 25, Children = [new WindowTitle { Grow = 1 }] }, new ClientArea()],
        });
        var session = new UiSession();
        var first = Declare(Set(Stage3(session), plain).Open(World()));
        Assert.Equal(new UiSlotId(1), first.Slot);
        var decoration = first.Decoration!;
        Assert.Null(decoration.Space);
        Assert.Null(decoration.RebuildOn);
        var ids = Nodes(decoration.Root).Select(n => n.Id.Value).ToList();
        Assert.Equal(4, ids.Count);
        Assert.DoesNotContain(0u, ids);
        Assert.Equal(ids.Count, ids.Distinct().Count());
        Assert.Equal(UiRole.ResizeEdge, decoration.Root.Role);
        Assert.Equal(new UiStyle { Direction = UiDirection.Column }, decoration.Root.Style);
        Assert.IsType<UiText.WindowTitle>(Assert.IsType<UiContent.Text>(Only(decoration, n => n.Content is UiContent.Text).Content).Value);
        // A hot reload's generation, on the same connection, declares the same ids anew.
        var again = Declare(Set(Stage3(session), plain).Open(World()));
        Assert.NotEqual(first.Revision, again.Revision);
        Assert.Equal(ids, Nodes(again.Decoration!.Root).Select(n => n.Id.Value));
    }

    [Fact]
    public void TheAtomsBuildReadsAreTheSpaceAndEachCombinationIsDeclared()
    {
        var decoration = Declared(new Lambda(
            s => new ResizeFrame
            {
                Background = s.Focused ? Red : Blue,
                Children =
                [
                    s.Maximized ? new Icon(UiIcon.Restore) { Role = UiRole.Maximize } : new Icon(UiIcon.Maximize) { Role = UiRole.Maximize },
                    new ClientArea(),
                ],
            },
            s => s.Maximized ? new Insets(top: 28) : new Insets(28, 3, 3, 3)));
        // The insets' atom first, then what Build reads in the order it reads it.
        Assert.Equal([State(UiStateAtom.Maximized), State(UiStateAtom.Focused)], decoration.Space!.Atoms);
        Assert.Equal(new UiInsets(28, 3, 3, 3), decoration.Insets);
        var maximized = Assert.Single(decoration.InsetsCases);
        Assert.Equal(UiMask.Of(1, 3), maximized.When);
        Assert.Equal(new UiInsets(28, 0, 0, 0), maximized.Insets);
        // Focused (bit 1) is the base, as the highest combination has it; unfocused is a case.
        Assert.Equal(new UiFill.Solid(Red), decoration.Root.Style!.Fill);
        var unfocused = Assert.Single(decoration.Root.Cases);
        Assert.Equal(UiMask.Of(0, 1), unfocused.When);
        Assert.Equal(new UiStyle { Fill = new UiFill.Solid(Blue) }, unfocused.Style);
        // The icons are two nodes, present apart.
        Assert.Equal(UiMask.Of(0, 2), Only(decoration, n => n.Content is UiContent.Icon { Value: UiIcon.Maximize }).Present);
        Assert.Equal(UiMask.Of(1, 3), Only(decoration, n => n.Content is UiContent.Icon { Value: UiIcon.Restore }).Present);
        Assert.Null(Content<UiContent.ClientArea>(decoration).Present);
    }

    [Fact]
    public void AnAtomFirstReadDownABranchIsFound()
    {
        var decoration = Declared(new Lambda(s => Plain(new Text(s.Maximized ? (s.Urgent ? "max urgent" : "max") : "normal") { Key = "label" })));
        Assert.Equal([State(UiStateAtom.Maximized), State(UiStateAtom.Urgent)], decoration.Space!.Atoms);
        // A text that differs is a node of its own, present where it is.
        Assert.Equal(UiMask.Of(0, 2), Text(decoration, "normal").Present);
        Assert.Equal(UiMask.Of(1), Text(decoration, "max").Present);
        Assert.Equal(UiMask.Of(3), Text(decoration, "max urgent").Present);
    }

    [Fact]
    public void ABuildThatIsNotPureIsRefused()
    {
        int calls = 0;
        var e = Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Text($"{++calls}")))));
        Assert.Contains("pure", e.Message);
    }

    [Fact]
    public void ReadingTheTitleMakesItARebuildInput()
    {
        var decoration = Declared(new Lambda(s => Plain(new Text(s.Title.StartsWith("vim") ? "editor" : "other"))));
        Assert.Null(decoration.Space);
        Assert.Equal(new UiRebuildInputs { Title = true }, decoration.RebuildOn);
        // The slot's tree is built with an empty title.
        Text(decoration, "other");
    }

    [Fact]
    public void AWindowTitleNodeIsNoRebuildInput()
    {
        var decoration = Declared(new Lambda(_ => Plain(new WindowTitle(), new WindowAppId())));
        Assert.Null(decoration.RebuildOn);
    }

    [Fact]
    public void TheNinthMatcherGoesToTheTitlesRebuild()
    {
        string[] names = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
        var decoration = Declared(new Lambda(s => Plain(new Text(names.Count(n => s.TitleIs(n)).ToString()))));
        Assert.Equal(names[..8].Select(n => (UiAtom)new UiAtom.Matcher(UiMatchField.Title, UiMatchKind.Exact, n)), decoration.Space!.Atoms);
        Assert.Equal(new UiRebuildInputs { Title = true }, decoration.RebuildOn);
    }

    [Fact]
    public void StateAtomsPastTheSpaceAreRebuildAtomsAndMatchersGoFirst()
    {
        UiStateAtom[] atoms =
        [
            UiStateAtom.Hovered, UiStateAtom.Pressed, UiStateAtom.Focused, UiStateAtom.Moving, UiStateAtom.Resizing,
            UiStateAtom.Urgent, UiStateAtom.Xwayland, UiStateAtom.SnappedTop, UiStateAtom.SnappedBottom,
        ];
        var decoration = Declared(new Lambda(s =>
        {
            bool app = s.AppIdIs("foot");
            int set = 0;
            foreach (var atom in atoms) set += Read(s, atom) ? 1 : 0;
            return Plain(new Text($"{set} {app}"));
        }));
        // State atoms before matchers; the ninth from the back goes first: the matcher.
        Assert.Equal(atoms[..8].Select(State), decoration.Space!.Atoms);
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.SnappedBottom)], AppId = true }, decoration.RebuildOn);
    }

    static bool Read(DecorationState s, UiStateAtom atom) => atom switch
    {
        UiStateAtom.Hovered => s.Hovered,
        UiStateAtom.Pressed => s.Pressed,
        UiStateAtom.Focused => s.Focused,
        UiStateAtom.Moving => s.Moving,
        UiStateAtom.Resizing => s.Resizing,
        UiStateAtom.Urgent => s.Urgent,
        UiStateAtom.Xwayland => s.Xwayland,
        UiStateAtom.SnappedTop => s.SnappedTop,
        UiStateAtom.SnappedBottom => s.SnappedBottom,
        _ => throw new ArgumentOutOfRangeException(nameof(atom)),
    };

    [Fact]
    public void InsetsThatReadMoreThanTheWindowsStateAreRefused()
    {
        var e = Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(), s => s.Focused ? new Insets(top: 30) : default)));
        Assert.Contains("Insets", e.Message);
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(), s => s.Title == "" ? default : new Insets(top: 1))));
    }

    [Fact]
    public void AClientAreaWhoseParentAnAtomChangesMakesTheAtomARebuildInput()
    {
        var decoration = Declared(new Lambda(s => s.Focused
            ? new Column { Children = [new ClientArea()] }
            : new Row { Children = [new ClientArea()] }));
        Assert.Null(decoration.Space);
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Focused)] }, decoration.RebuildOn);
        Assert.IsType<UiContent.ClientArea>(Assert.Single(decoration.Root.Children).Content);
        Assert.Null(decoration.Root.Present);
    }

    [Fact]
    public void AClientAreaWhoseParentTheInsetsAtomChangesIsRefused()
    {
        var e = Assert.Throws<DecorationException>(() => Declared(new Lambda(
            s => s.Maximized ? new Column { Children = [new ClientArea()] } : new Row { Children = [new ClientArea()] },
            s => s.Maximized ? default : Insets.All(2))));
        Assert.Contains("ClientArea", e.Message);
    }

    [Fact]
    public void ATreeWithoutOneClientAreaIsRefused()
    {
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => new Box())));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => new Box { Children = [new ClientArea(), new ClientArea()] })));
    }

    [Fact]
    public void PastTheCombinedNodesAtomsMoveToTheRebuildFromTheBack()
    {
        // 4 nodes a combination: 4 combinations are 16 nodes, past 10; 2 combinations are 8.
        var limits = new PrecomputeLimits { CombinedNodes = 10, Clock = new StepClock() };
        var commands = Set(Stage3(), limits, new Lambda(s => Plain(new Text(s.Focused ? "f" : "-"), new Text(s.Urgent ? "u" : "-")))).Open(World());
        var decoration = Declare(commands).Decoration!;
        Assert.Equal([State(UiStateAtom.Focused)], decoration.Space!.Atoms);
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Urgent)] }, decoration.RebuildOn);
    }

    [Fact]
    public void PastTheBuildCallsAndTheTimeAtomsMoveToo()
    {
        // One call: past it the first attempt (its purity's two), then the one of 2 combinations.
        var calls = new PrecomputeLimits { BuildCalls = 1, Clock = new StepClock() };
        var decoration = Declare(Set(Stage3(), calls, new Lambda(s => Plain(new Text($"{s.Focused} {s.Urgent}")))).Open(World())).Decoration!;
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Urgent), State(UiStateAtom.Focused)] }, decoration.RebuildOn);
        var clock = new SteppingClock(TimeSpan.FromMilliseconds(100));
        var slow = new PrecomputeLimits { Clock = clock };
        decoration = Declare(Set(Stage3(), slow, new Lambda(s => Plain(new Text($"{s.Focused} {s.Urgent}")))).Open(World())).Decoration!;
        Assert.NotNull(decoration.RebuildOn);
        Assert.True((decoration.Space?.Atoms.Count ?? 0) < 2);
    }

    [Fact]
    public void PastTheSlotsNodesTheAtomsMoveAndAloneTheTreeIsRefused()
    {
        var limits = PrecomputeLimits.Plan(nodeLimit: 4) with { Clock = new StepClock() };
        var decoration = Declare(Set(Stage3(), limits, new Lambda(s => Plain(new Text("a"), s.Focused ? new Text("b") : new Icon(UiIcon.Close)))).Open(World())).Decoration!;
        Assert.Null(decoration.Space);
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Focused)] }, decoration.RebuildOn);
        Assert.Throws<DecorationException>(() => Set(Stage3(), limits, new Lambda(_ => Plain(new Text("a"), new Text("b"), new Text("c")))).Open(World()));
    }

    [Fact]
    public void PropertyLambdasAreTheNodesHoverAndPressedOverrides()
    {
        var decoration = Declared(new Lambda(_ => Plain(new IconButton(UiRole.Close, UiIcon.Close)
        {
            Background = Prop.Look(n => n.Pressed ? Red : n.Hovered ? Blue : Grey),
            Opacity = Prop.Look(n => n.Hovered ? 1f : 0.5f),
            CornerRadius = 4,
        })));
        var button = Only(decoration, n => n.Role == UiRole.Close);
        Assert.Equal(new UiStyle { Fill = new UiFill.Solid(Grey), Opacity = 0.5f, CornerRadius = 4 }, button.Style);
        Assert.Equal(new UiStyle { Fill = new UiFill.Solid(Blue), Opacity = 1f }, button.Hover);
        Assert.Equal(new UiStyle { Fill = new UiFill.Solid(Red) }, button.Pressed);
        Assert.IsType<UiContent.Icon>(Assert.Single(button.Children).Content);
    }

    [Fact]
    public void AClickedNodeIsCustom()
    {
        var decoration = Declared(new Lambda(_ => Plain(new IconButton(UiRole.Custom, UiIcon.Close) { Clicked = (_, _) => { } }, new Box { Clicked = (_, _) => { } })));
        Assert.Equal(2, Nodes(decoration.Root).Count(n => n.Role == UiRole.Custom));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { Role = UiRole.Close, Clicked = (_, _) => { } }))));
    }

    // osu!framework's OutQuint, 1 - (1 - t)^5, in 64 values (the SDK's Easing.OutQuint since
    // judgment-log 132.4; a cubic-bezier fit before).
    static Curve OsuOutQuint => new Curve.Lut([.. Enumerable.Range(0, 64).Select(i => (float)(1 - Math.Pow(1 - i / 63.0, 5)))]);

    [Fact]
    public void TransformChainsAreTracks()
    {
        var decoration = Declared(new Lambda(_ => Plain(new Box
        {
            Key = "b",
            OnHover = t => t.ScaleTo(1.1, 120, Easing.OutQuint).Then().ScaleTo(1.0, 80),
            OnAppear = t => t.FadeTo(0).Delay(50).FadeTo(1, 100).MoveTo(0, -4, 100).Loop(3),
        })));
        var tracks = Only(decoration, n => n.Content is UiContent.Box && n.Children.Count == 0).Motion!.Tracks;
        Assert.Equal(3, tracks.Count);
        var hover = Assert.Single(tracks, t => t.Trigger == UiTrigger.HoverEnter);
        Assert.Null(hover.Repeat);
        Assert.Equal(
            [
                new UiSegment(new UiMotionValue.Scale(new UiVec2(1.1f, 1.1f))) { Duration = TimeSpan.FromMilliseconds(120), Curve = OsuOutQuint },
                new UiSegment(new UiMotionValue.Scale(new UiVec2(1f, 1f))) { Duration = TimeSpan.FromMilliseconds(80) },
            ],
            hover.Segments);
        var fade = Assert.Single(tracks, t => t.Trigger == UiTrigger.Appear && t.Segments[0].Value is UiMotionValue.Opacity);
        Assert.Equal(3u, fade.Repeat);
        Assert.Equal(
            [
                new UiSegment(new UiMotionValue.Opacity(0)),
                new UiSegment(new UiMotionValue.Opacity(1)) { Delay = TimeSpan.FromMilliseconds(50), Duration = TimeSpan.FromMilliseconds(100) },
            ],
            fade.Segments);
        var move = Assert.Single(tracks, t => t.Trigger == UiTrigger.Appear && t.Segments[0].Value is UiMotionValue.Offset);
        Assert.Equal(TimeSpan.FromMilliseconds(50), Assert.Single(move.Segments).Delay);
    }

    [Fact]
    public void ALoopWithoutACountAndOverlappingTransformsAreRefused()
    {
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { OnClick = t => t.RotateTo(10, 100).Loop() }))));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { OnClick = t => t.RotateTo(10, 100).RotateTo(0, 100) }))));
    }

    [Fact]
    public void InteractionsAreBindings()
    {
        var decoration = Declared(new Lambda(_ => Plain(new IconButton(UiRole.Close, UiIcon.Close)
        {
            Rotation = Interaction.Pointer.X.Map(-1, 1, -8, 8).Clamp(-8, 8),
            OffsetY = Interaction.WindowDrag.VelocityY.Rubber(-4, 4, 10),
            MixBackground = Interaction.Press.Length.Map(0, 20, 0, 1).Mix(Red),
        })));
        var button = Only(decoration, n => n.Role == UiRole.Close);
        Assert.Null(button.Style);
        Assert.Equal(
            [
                new UiBinding(UiBindTarget.OffsetY, UiInteraction.WindowDrag, UiInputComponent.VelocityY, [new UiStage.Rubber(-4, 4, 10)]),
                new UiBinding(UiBindTarget.Rotation, UiInteraction.Pointer, UiInputComponent.X, [new UiStage.Map(-1, 1, -8, 8), new UiStage.Clamp(-8, 8)]),
                new UiBinding(UiBindTarget.FillMix, UiInteraction.Press, UiInputComponent.Length, [new UiStage.Map(0, 20, 0, 1)]) { MixTo = Red },
            ],
            button.Bindings);
        Assert.Throws<ArgumentException>(() => Interaction.Pointer.X.Map(1, 1, 0, 1));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { Background = (Prop<UiColor>)Interaction.Pointer.X }))));
    }

    [Fact]
    public void AnimationsAreTheNodesAndEachPropertys()
    {
        var decoration = Declared(new Lambda(_ => new Box
        {
            Animation = Spring.Snappy,
            Animations = { [Prop.Background] = Spring.Smooth, [Prop.Layout] = Animation.Timed(100, Easing.Out) },
            Children = [new ClientArea { Animation = Animation.None }],
        }));
        Assert.Equal(new UiAnimation.Spring(0.5f, 0.85f), decoration.Root.Animation);
        Assert.Equal(
            [
                new UiPropertyAnimation(UiProperty.Fill, new UiAnimation.Spring(0.5f, 1f)),
                new UiPropertyAnimation(UiProperty.Layout, new UiAnimation.Timed(TimeSpan.FromMilliseconds(100), new Curve.Bezier(0.33, 1, 0.68, 1))),
            ],
            decoration.Root.Animations);
        Assert.Equal(new UiAnimation.None(), Content<UiContent.ClientArea>(decoration).Animation);
    }

    [Fact]
    public void AComponentBuildsItsPartAndKeysKeepIds()
    {
        static UiDecoration Of(bool extra) => Declared(new Lambda(_ => new Column
        {
            Children = [.. extra ? [new Text("new") { Key = "x" }] : Array.Empty<Node>(), new Buttons(Red) { Key = "buttons" }, new ClientArea()],
        }));
        var before = Of(false);
        var after = Of(true);
        var close = Only(before, n => n.Role == UiRole.Close);
        Assert.Equal(new UiFill.Solid(Red), close.Style!.Fill);
        Assert.Equal(close.Id, Only(after, n => n.Role == UiRole.Close).Id);
    }

    sealed class Buttons(UiColor colour) : Component
    {
        protected override Node Build(DecorationState state) => new Row { Children = [new IconButton(UiRole.Close, UiIcon.Close) { Background = colour }] };
    }

    [Fact]
    public void TheStateIsReadOnlyWhileBuildRuns()
    {
        DecorationState? kept = null;
        Declared(new Lambda(s =>
        {
            kept = s;
            return Plain();
        }));
        Assert.Throws<InvalidOperationException>(() => kept!.Focused);
    }

    [Fact]
    public void TheSdkChecksTheCapsItCan()
    {
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Text(new string('x', 4097))))));
        Node deep = new ClientArea();
        for (int i = 0; i < 64; i++) deep = new Box { Children = [deep] };
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => deep)));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box
        {
            Rotation = Interaction.Pointer.X,
            Scale = Interaction.Pointer.Y,
            Opacity = Interaction.Press.X,
            OffsetX = Interaction.Press.Y,
            OffsetY = Interaction.WindowDrag.X,
        }))));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { Key = "k" }, new Box { Key = "k" }))));
    }

    [Fact]
    public void TheSdkChecksShadowsAndStops()
    {
        static UiShadow S(int radius) => new() { Color = Red, Radius = radius };
        Declared(new Lambda(_ => Plain(new Box { Shadows = Shadow.Of(S(1), S(2), S(3), S(4)) })));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { Shadows = Shadow.Of(S(1), S(2), S(3), S(4), S(5)) }))));
        // An override is checked too.
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box
        {
            Shadows = Prop.Look(n => n.Hovered ? Shadow.Of(S(1), S(2), S(3), S(4), S(5)) : Shadow.Of()),
        }))));
        static UiFill Stops(params float[] offsets) => new UiFill.Gradient([.. offsets.Select(o => new UiStop(o, Red))]);
        Declared(new Lambda(_ => Plain(new Box { Fill = Stops(0, 0.5f, 0.5f, 1) }, new Box { Fill = Stops(0, 0, 0, 0, 0, 0, 0, 1) })));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { Fill = Stops(0) }))));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { Fill = Stops(0, 0, 0, 0, 0, 0, 0, 0, 1) }))));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new Box { Fill = Stops(0, 1, 0.5f) }))));
    }

    [Fact]
    public void TheSdkChecksTheSlotsSums()
    {
        static Node[] Texts(int count, string last) => [.. Enumerable.Range(0, count).Select(i => new Text(new string('x', 4096)) { Key = $"t{i}" }), new Text(last) { Key = "last" }];
        Declared(new Lambda(_ => Plain(Texts(15, new string('y', 4096)))));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(Texts(16, "y")))));
        static Node[] Glass(int count) => [.. Enumerable.Range(0, count).Select(_ => new Box { Backdrop = new UiBackdrop { BlurRadius = 8 } })];
        Declared(new Lambda(_ => Plain(Glass(4))));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(Glass(5)))));
        static Node[] Bound(int count) => [.. Enumerable.Range(0, count).Select(_ => new Box
        {
            Opacity = Interaction.Pointer.X,
            Rotation = Interaction.Pointer.Y,
            OffsetX = Interaction.Press.X,
            OffsetY = Interaction.Press.Y,
        })];
        Declared(new Lambda(_ => Plain(Bound(64))));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain([.. Bound(64), new Box { Opacity = Interaction.Pointer.X }]))));
        // 16 tracks a node: two properties on each of the 8 triggers.
        static Transforms Two(Transforms t) => t.FadeTo(0.5f, 100).RotateTo(10, 100);
        static Node[] Moving(int count) => [.. Enumerable.Range(0, count).Select(_ => new Box
        {
            OnAppear = Two, OnHover = Two, OnHoverLost = Two, OnPress = Two, OnRelease = Two, OnFocus = Two, OnFocusLost = Two, OnClick = Two,
        })];
        Declared(new Lambda(_ => Plain(Moving(256))));
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain([.. Moving(256), new Box { OnClick = t => t.FadeTo(0, 100) }]))));
    }

    [Fact]
    public void PastTheSlotsTextTheAtomsMoveToTheRebuild()
    {
        var decoration = Declared(new Lambda(s => Plain([.. Enumerable.Range(0, 10).Select(i => new Text((s.Focused ? "a" : "b") + new string('x', 4000)) { Key = $"t{i}" })])));
        Assert.Null(decoration.Space);
        Assert.Equal([State(UiStateAtom.Focused)], decoration.RebuildOn!.Atoms);
    }

    [Fact]
    public void ScaleXAndScaleYAreTheScalesSidesAndBindings()
    {
        var decoration = Declared(new Lambda(_ => Plain(
            new Box { Key = "x", ScaleX = 2 },
            new Box { Key = "both", Scale = 2, ScaleY = 3 },
            new Box { Key = "bound", ScaleX = Interaction.Pointer.X.Map(-1, 1, 0.9, 1.1), ScaleY = Interaction.Pointer.Y })));
        var boxes = Nodes(decoration.Root).Where(n => n.Content is UiContent.Box && n != decoration.Root).ToList();
        Assert.Equal(new UiVec2(2, 1), boxes[0].Style!.Scale);
        Assert.Equal(new UiVec2(2, 3), boxes[1].Style!.Scale);
        Assert.Null(boxes[2].Style);
        Assert.Equal(
            [
                new UiBinding(UiBindTarget.ScaleX, UiInteraction.Pointer, UiInputComponent.X, [new UiStage.Map(-1, 1, 0.9f, 1.1f)]),
                new UiBinding(UiBindTarget.ScaleY, UiInteraction.Pointer, UiInputComponent.Y, []),
            ],
            boxes[2].Bindings);
    }

    [Fact]
    public void GradientsAndShadowsHaveBuilders()
    {
        Assert.Equal(
            new UiFill.Gradient([new UiStop(0, Red), new UiStop(0.5f, Grey), new UiStop(1, Blue)]) { Shape = new UiGradientShape.Linear(90) },
            Gradient.Linear(90, Red, Grey, Blue));
        Assert.Equal(
            new UiFill.Gradient([new UiStop(0, Red), new UiStop(0.25f, Blue)]) { Shape = new UiGradientShape.Radial(1.5f) },
            Gradient.Radial(1.5f, (0, Red), (0.25f, Blue)));
        Assert.Equal(new UiFill.Gradient([new UiStop(0.2f, Red), new UiStop(1, Blue)]) { Shape = new UiGradientShape.Linear(180) }, Gradient.Linear(180, (0.2f, Red), (1, Blue)));
        Assert.Equal(new UiFill.Gradient([new UiStop(0, Red), new UiStop(1, Blue)]) { Shape = new UiGradientShape.Radial(1) }, Gradient.Radial(1, Red, Blue));
        Assert.Throws<ArgumentException>(() => Gradient.Linear(0, Red));
        Assert.Equal(new UiShadow { Color = Grey, Radius = 12, OffsetY = 4 }, Shadow.Drop(Grey, 12, offsetY: 4));
        Assert.Equal(new UiShadow { Color = Red, Radius = 8, Spread = 2, Blend = UiBlend.Add }, Shadow.Glow(Red, 8, spread: 2));
        var decoration = Declared(new Lambda(_ => Plain(new Box
        {
            Fill = Gradient.Linear(90, Red, Blue),
            Shadows = Shadow.Of(Shadow.Drop(Grey, 12), Shadow.Glow(Red, 4)),
        })));
        var box = Only(decoration, n => n.Style?.Shadows is not null);
        Assert.Equal(2, box.Style!.Shadows!.Count);
        Assert.IsType<UiFill.Gradient>(box.Style.Fill);
        Assert.Empty(Shadow.Of());
    }
}

/// <summary>A clock each reading of which is <paramref name="step"/> later than the one before.</summary>
sealed class SteppingClock(TimeSpan step) : TimeProvider
{
    long _ticks;

    public override long TimestampFrequency => TimeSpan.TicksPerSecond;

    public override long GetTimestamp() => _ticks += step.Ticks;
}

/// <summary>A clock each reading of which is <see cref="Step"/> later than the one before (0: it stands).</summary>
sealed class StepClock : TimeProvider
{
    long _ticks;

    public TimeSpan Step { get; set; }

    public override long TimestampFrequency => TimeSpan.TicksPerSecond;

    public override long GetTimestamp() => _ticks += Step.Ticks;
}
