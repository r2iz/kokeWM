// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using static Koke.Policy.Tests.Decorated;

namespace Koke.Policy.Tests;

/// <summary>
/// The captured state (stage 5's <c>UI_STATE_ATOM_CAPTURED</c>; judgment-log 144.4, verify-feasibility
/// A-3 (d)): below stage 5 it reads false and is never declared; Insets and a cursor's tree refuse it
/// at every stage; in the space it sits right after the insets' atoms, so it never goes past the
/// space's 8; it is never a rebuild input: where it would move to the rebuild (past the deadline or a
/// limit, moving the ClientArea, or in place of an atom a full rebuild cannot take) it is fixed false
/// for the declaration instead, said once in the log, and a window's rebuild reads it false.
/// </summary>
public class DecorationCapturedTests
{
    static Node Plain(params Node[] above) => new Column { Children = [.. above, new ClientArea { Grow = 1 }] };

    static PolicyContext Stage(uint version, TextWriter? log = null) =>
        new() { ProtocolVersion = version, Log = log ?? TextWriter.Null, Ui = new UiSession() };

    static UiAtom Captured => State(UiStateAtom.Captured);

    static PrecomputeLimits Standing => new() { Clock = new StepClock() };

    // What `decoration` alone declares when a session of `version` opens.
    static UiDecoration DeclaredAt(uint version, DecorationComponent decoration, PrecomputeLimits? limits = null, TextWriter? log = null) =>
        Declare(Set(Stage(version, log), limits ?? Standing, decoration).Open(World())).Decoration!;

    static string[] Lines(StringWriter log) => log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);

    static bool Shows(UiDecoration decoration, string text) =>
        Nodes(decoration.Root).Any(n => n.Content is UiContent.Text { Value: UiText.Literal { Value: var t } } && t == text);

    // A text for the focus and a badge while captured, each a node of its own.
    static Node Badges(DecorationState s)
    {
        List<Node> above = [];
        if (s.Focused) above.Add(new Text("focused") { Key = "focus" });
        if (s.Captured) above.Add(new Text("shared") { Key = "badge" });
        return Plain([.. above]);
    }

    [Fact]
    public void CapturedSitsRightAfterTheInsetsAtoms()
    {
        var decoration = DeclaredAt(5, new Lambda(
            s => Plain(new Text(s.Focused ? "f" : "-"), new Text(s.Captured ? "shared" : "-") { Key = "badge" }),
            s => s.Maximized ? default : new Insets(top: 28)));
        Assert.Equal([State(UiStateAtom.Maximized), Captured, State(UiStateAtom.Focused)], decoration.Space!.Atoms);
        Assert.Null(decoration.RebuildOn);
        // Bits 0 Maximized, 1 Captured, 2 Focused.
        Assert.Equal(UiMask.Of(2, 3, 6, 7), Text(decoration, "shared").Present);
        Assert.Equal([new UiInsetsCase(UiMask.Of(1, 3, 5, 7), new UiInsets(0, 0, 0, 0))], decoration.InsetsCases);
    }

    [Theory]
    [InlineData(3u)]
    [InlineData(4u)]
    public void BelowProtocol5CapturedReadsFalseAndIsNeverDeclared(uint version)
    {
        var decoration = DeclaredAt(version, new Lambda(s => Plain(new Text(s.Focused ? "f" : "-"), new Text(s.Captured ? "shared" : "alone") { Key = "badge" })));
        Assert.Equal([State(UiStateAtom.Focused)], decoration.Space!.Atoms);
        Assert.Null(decoration.RebuildOn);
        Assert.True(Shows(decoration, "alone"));
        Assert.False(Shows(decoration, "shared"));
    }

    [Theory]
    [InlineData(3u)]
    [InlineData(4u)]
    public void EarlierStagesOmitWindowIconsAndReadHasIconAsFalse(uint version)
    {
        var decoration = DeclaredAt(version, new Lambda(s => Plain(new WindowIcon(), new Text(s.HasIcon ? "icon" : "plain"))));
        Assert.Null(decoration.Space);
        Assert.Null(decoration.RebuildOn);
        Assert.True(Shows(decoration, "plain"));
        Assert.DoesNotContain(Nodes(decoration.Root), n => n.Content is UiContent.WindowAppIcon);
    }

    [Fact]
    public void HasIconIsFixedFalseWhenItsNodeWouldExceedTheSlotLimit()
    {
        var log = new StringWriter();
        var decoration = DeclaredAt(5, new Lambda(s => Plain(new WindowIcon { Present = s.HasIcon })),
            PrecomputeLimits.Plan(nodeLimit: 2) with { Clock = new StepClock() }, log);
        Assert.Null(decoration.Space);
        Assert.Null(decoration.RebuildOn);
        Assert.DoesNotContain(Nodes(decoration.Root), n => n.Content is UiContent.WindowAppIcon);
        Assert.Contains("HasIcon is left out of this declaration", Assert.Single(Lines(log)));
    }

    [Theory]
    [InlineData(3u)]
    [InlineData(4u)]
    [InlineData(5u)]
    public void AWindowIconAndItsFallbackCanShareAKey(uint version)
    {
        var decoration = DeclaredAt(version, new Lambda(s => new Column
        {
            Children =
            [
                new WindowIcon { Key = "app", Present = s.HasIcon },
                .. s.HasIcon ? [] : new Node[] { new Text("fallback") { Key = "app" } },
                new ClientArea(),
            ],
        }));
        Assert.True(Shows(decoration, "fallback"));
        Assert.Equal(version == 5, Nodes(decoration.Root).Any(n => n.Content is UiContent.WindowAppIcon));
    }

    [Fact]
    public void PresentWindowIconsCannotShareASiblingKey()
    {
        var error = Assert.Throws<DecorationException>(() => DeclaredAt(5,
            new Lambda(_ => Plain(new WindowIcon { Key = "app" }, new Text("fallback") { Key = "app" }))));
        Assert.Contains("two siblings have the key \"app\"", error.Message);
    }

    [Fact]
    public void HasIconIsFixedBeforeCapturedWhenTheyMoveTheClientAreaTogether()
    {
        var log = new StringWriter();
        var decoration = DeclaredAt(5, new Lambda(s =>
        {
            Node client = new ClientArea();
            return new Column
            {
                Children = [new Text(s.Captured ? "shared" : "alone"), s.Captured && s.HasIcon ? new Box { Children = [client] } : client],
            };
        }), log: log);
        Assert.NotNull(decoration.Space);
        Assert.Equal([Captured], decoration.Space.Atoms);
        Assert.Null(decoration.RebuildOn);
        Assert.True(Shows(decoration, "shared"));
        Assert.Contains("HasIcon is left out of this declaration (it moves the ClientArea)", Assert.Single(Lines(log)));
    }

    [Fact]
    public void CapturedIsNeverRebuiltEvenPastTheDeadline()
    {
        // The first Build makes each reading of the clock 300 ms later: the precompute is past its
        // 250 ms with Focused and Captured in the space. Focused moves to the rebuild, Captured is
        // fixed false.
        var clock = new StepClock();
        var log = new StringWriter();
        var decoration = DeclaredAt(5, new Lambda(s =>
        {
            clock.Step = TimeSpan.FromMilliseconds(300);
            return Plain(new Text(s.Focused ? "f" : "-"), new Text(s.Captured ? "shared" : "alone") { Key = "badge" });
        }), new PrecomputeLimits { Clock = clock }, log);
        Assert.Null(decoration.Space);
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Focused)] }, decoration.RebuildOn);
        Assert.True(Shows(decoration, "alone"));
        Assert.False(Shows(decoration, "shared"));
        var line = Assert.Single(Lines(log));
        Assert.StartsWith("Lambda: Captured is left out of this declaration (", line);
        Assert.EndsWith("): the window's look while shared does not change", line.TrimEnd());
    }

    [Fact]
    public void CapturedIsTheLastToGoPastALimit()
    {
        // The space's atoms add a node each: past a slot of 3 nodes Focused goes first and Captured
        // stays; past a slot of 2 it goes too, fixed false.
        var log = new StringWriter();
        var three = DeclaredAt(5, new Lambda(Badges), PrecomputeLimits.Plan(nodeLimit: 3) with { Clock = new StepClock() }, log);
        Assert.Equal([Captured], three.Space!.Atoms);
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Focused)] }, three.RebuildOn);
        Assert.Empty(Lines(log));
        var two = DeclaredAt(5, new Lambda(Badges), PrecomputeLimits.Plan(nodeLimit: 2) with { Clock = new StepClock() }, log);
        Assert.Null(two.Space);
        Assert.Equal(new UiRebuildInputs { Atoms = [State(UiStateAtom.Focused)] }, two.RebuildOn);
        Assert.False(Shows(two, "shared"));
        Assert.Contains("Captured is left out of this declaration (2 nodes of a slot)", Assert.Single(Lines(log)));
    }

    [Fact]
    public void CapturedIsFixedFalseWhenTheRebuildIsFull()
    {
        // 3 nodes a combination: 4 combinations are 12 nodes, past 8. The rebuild takes no atom, so
        // Focused cannot move: Captured leaves the space instead, and 2 combinations (6 nodes) fit.
        var log = new StringWriter();
        var limits = new PrecomputeLimits { CombinedNodes = 8, RebuildAtoms = 0, Clock = new StepClock() };
        var decoration = DeclaredAt(5, new Lambda(s => Plain(new Text($"{s.Focused} {s.Captured}"))), limits, log);
        Assert.Equal([State(UiStateAtom.Focused)], decoration.Space!.Atoms);
        Assert.Null(decoration.RebuildOn);
        Assert.True(Shows(decoration, "False False"));
        Assert.True(Shows(decoration, "True False"));
        Assert.False(Shows(decoration, "False True"));
        Assert.Contains("Captured is left out of this declaration", Assert.Single(Lines(log)));
    }

    [Fact]
    public void CapturedThatMovesTheClientAreaIsFixedFalse()
    {
        var log = new StringWriter();
        var decoration = DeclaredAt(5, new Lambda(Across), log: log);
        Assert.Null(decoration.Space);
        Assert.Equal(new UiRebuildInputs { Title = true }, decoration.RebuildOn);
        Assert.True(Shows(decoration, "other"));
        Assert.DoesNotContain(Nodes(decoration.Root), n => n.Children.Any(c => c.Content is UiContent.ClientArea) && n != decoration.Root);
        Assert.Contains("Captured is left out of this declaration (it moves the ClientArea)", Assert.Single(Lines(log)));
    }

    // A column of the title's kind over the client area, which goes into a box of its own while
    // captured (the ClientArea moves to another parent).
    static Node Across(DecorationState s)
    {
        var kind = new Text(s.Title.StartsWith("vim") ? "editor" : "other") { Key = "kind" };
        var client = new ClientArea { Key = "client" };
        return s.Captured
            ? new Column { Children = [kind, new Box { Key = "frame", Children = [client] }] }
            : new Column { Children = [kind, client] };
    }

    [Fact]
    public void AWindowsRebuildReadsAFixedCapturedAsFalse()
    {
        // Captured fixed false in the slot's declaration stays false in a window's rebuild: not an
        // atom the slot does not know (no declaration again to learn it).
        var log = new StringWriter();
        var set = Set(Stage(5, log), Standing, new Lambda(Across));
        var declared = Declare(set.Open(World()));
        Assert.Equal(new UiRebuildInputs { Title = true }, declared.Decoration!.RebuildOn);
        var commands = Handle(set, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 1), World(title: "vim notes"));
        Assert.DoesNotContain(commands, c => c is Command.UiDeclare);
        var patch = Assert.Single(commands.OfType<Command.UiPatch>());
        Assert.Equal((Window1, 1u), (patch.Window!.Value, patch.RebuildId!.Value));
        Assert.Equal(new UiOp.SetText(Text(declared.Decoration, "other").Id, new UiText.Literal("editor")), Assert.Single(patch.Ops));
        Assert.Single(Lines(log));
    }

    // The client area goes into a box of its own while captured and `other` (the two together move it).
    static Node BoxedWith(DecorationState s, Func<DecorationState, bool> other, string label)
    {
        var kind = new Text(other(s) ? label : "-") { Key = "kind" };
        var client = new ClientArea { Key = "client" };
        return s.Captured && other(s)
            ? new Column { Children = [kind, new Box { Key = "frame", Children = [client] }] }
            : new Column { Children = [kind, client] };
    }

    [Theory]
    [InlineData(8)]
    [InlineData(0)]
    public void CapturedThatMovesTheClientAreaWithAnotherAtomIsFixedAlone(int rebuildAtoms)
    {
        // Fixed false, Captured leaves Focused nothing to move: Focused stays in the space.
        var log = new StringWriter();
        var limits = new PrecomputeLimits { RebuildAtoms = rebuildAtoms, Clock = new StepClock() };
        var decoration = DeclaredAt(5, new Lambda(s => BoxedWith(s, s => s.Focused, "focused")), limits, log);
        Assert.Equal([State(UiStateAtom.Focused)], decoration.Space!.Atoms);
        Assert.Null(decoration.RebuildOn);
        Assert.Contains("Captured is left out of this declaration (it moves the ClientArea)", Assert.Single(Lines(log)));
    }

    [Fact]
    public void CapturedThatMovesTheClientAreaWithAnInsetsAtomIsFixedAlone()
    {
        var log = new StringWriter();
        var decoration = DeclaredAt(5, new Lambda(s => BoxedWith(s, s => s.Maximized, "maximized"), s => s.Maximized ? default : new Insets(top: 28)), log: log);
        Assert.Equal([State(UiStateAtom.Maximized)], decoration.Space!.Atoms);
        Assert.Null(decoration.RebuildOn);
        Assert.Contains("Captured is left out of this declaration (it moves the ClientArea)", Assert.Single(Lines(log)));
    }

    // A label that reads Captured once Enabled: past a slot of 3 nodes Captured is fixed false.
    sealed class Switched : DecorationComponent
    {
        public Bindable<bool> Enabled { get; } = new(false);

        public Bindable<int> Count { get; } = new(0);

        protected override Node Build(DecorationState state) =>
            new Column { Children = [new Text(Enabled.Value && state.Captured ? "shared" : $"other {Count.Value}") { Key = "label" }, new ClientArea { Grow = 1 }] };
    }

    [Fact]
    public void CapturedFixedInAFlushIsSaidOnce()
    {
        // The flush that fixes it sends nothing (the same tree) and says it; a later one does not.
        var log = new StringWriter();
        var switched = new Switched();
        var set = Set(Stage(5, log), PrecomputeLimits.Plan(nodeLimit: 3) with { Clock = new StepClock() }, switched);
        var declared = Declare(set.Open(World()));
        Assert.Null(declared.Decoration!.Space);
        Assert.Empty(Lines(log));
        switched.Enabled.Value = true;
        Assert.Empty(Flush(set));
        Assert.Contains("Captured is left out of this declaration (3 nodes of a slot)", Assert.Single(Lines(log)));
        switched.Count.Value = 1;
        var patch = Assert.Single(Flush(set).OfType<Command.UiPatch>());
        Assert.Equal(new UiOp.SetText(Text(declared.Decoration, "other 0").Id, new UiText.Literal("other 1")), Assert.Single(patch.Ops));
        Assert.Single(Lines(log));
    }

    [Fact]
    public void InsetsThatReadCapturedAreRefused()
    {
        var e = Assert.Throws<DecorationException>(() => DeclaredAt(5, new Lambda(_ => Plain(), s => s.Captured ? new Insets(top: 30) : default)));
        Assert.Contains("not Captured (ADR-031 decision 33)", e.Message);
    }

    [Fact]
    public void InsetsThatReadCapturedAreRefusedBelowProtocol5Too()
    {
        var e = Assert.Throws<DecorationException>(() => DeclaredAt(3, new Lambda(_ => Plain(), s => s.Captured ? new Insets(top: 30) : default)));
        Assert.Contains("not Captured (ADR-031 decision 33)", e.Message);
    }

    sealed class SharedLook : Component
    {
        protected override Node Build(DecorationState state) => new Box { Background = state.Captured ? Colour.White : Colour.FromHex("#000000") };
    }

    [Fact]
    public void ACursorsTreeThatReadsCapturedIsRefused()
    {
        var e = Assert.Throws<DecorationException>(() => new Cursor(new SharedLook(), new Point(0, 0)));
        Assert.Contains("not Captured", e.Message);
    }
}
