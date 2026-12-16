// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Sdk.Effects;
using static Koke.Policy.Tests.Decorated;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The SDK's live cursor (stage 5; m8-plan 3.2's C# SDK and L1 rows, m8-stage5-freeze 1.2, 1.4,
/// 1.5): <see cref="Cursor.Live"/> and its <see cref="CursorButtons"/> as the contract's
/// CursorLive (every button: 0), refused on an image look; a live cursor's tree refused as kokeWM
/// refuses it, in kokeWM's words (koke-policy's), and with a pressed style that changes its root's
/// size (J-8452: kokeWM draws such a tree in its rest box, the SDK refuses it); the trees a
/// cursor at rest takes unchanged; the angle refused outside a live cursor's tree (a decoration,
/// a cursor at rest, an effect: J-8407, J-8512).
/// </summary>
public class CursorLiveTests
{
    static readonly UiColor Ring = Colour.FromHex("#3366FFFF");

    static World Empty => new() { Serial = 1 };

    static PolicyContext Stage5() => new() { ProtocolVersion = 5, Log = TextWriter.Null, Ui = new UiSession() };

    static Box Ringed() => new() { Width = 24, Height = 24, CornerRadius = 12, BorderWidth = 2, BorderColour = Ring };

    static Command.DeclareCursor Declared(PolicyContext context, Cursor cursor) =>
        Assert.IsType<Command.DeclareCursor>(Assert.Single(new PolicyBuilder(context).Cursors(cursor).Build().Connected(Empty)));

    static W.DeclareCursor Wire(Command.DeclareCursor declared) => WireMapping.ToWire(declared).DeclareCursor;

    [Fact]
    public void ALiveCursorDeclaresItsButtonsAndEveryButtonIsTheContracts0()
    {
        var both = Declared(Stage5(), new Cursor(Ringed(), new Point(12, 12))
        {
            Form = CursorForm.Decorate,
            Live = new CursorLive { Buttons = CursorButtons.Left | CursorButtons.Right },
        });
        Assert.Equal(new CursorLive { Buttons = CursorButtons.Left | CursorButtons.Right }, both.Cursor!.Live);
        Assert.Equal(new W.CursorLive { Buttons = 0b11 }, Wire(both).Live);

        var every = Declared(Stage5(), new Cursor(Ringed(), new Point(12, 12)) { Live = new CursorLive() });
        Assert.Equal(CursorButtons.All, every.Cursor!.Live!.Buttons);
        Assert.Equal(new W.CursorLive(), Wire(every).Live);

        var still = Declared(Stage5(), new Cursor(Ringed(), new Point(12, 12)));
        Assert.Null(still.Cursor!.Live);
        Assert.Null(Wire(still).Live);

        foreach (var (button, bit) in new[] { (CursorButtons.Left, 1u), (CursorButtons.Right, 2u), (CursorButtons.Middle, 4u), (CursorButtons.Side, 8u), (CursorButtons.Extra, 16u) })
            Assert.Equal(bit, Wire(Declared(Stage5(), new Cursor(Ringed(), new Point(0, 0)) { Live = new CursorLive { Buttons = button } })).Live.Buttons);
    }

    [Fact]
    public void AButtonPastTheFiveOrNoneIsRefused()
    {
        var past = Assert.Throws<ArgumentOutOfRangeException>(() => new CursorLive { Buttons = (CursorButtons)0x20 });
        Assert.StartsWith("a live cursor's buttons 0x20, past bits 0 to 4", past.Message);
        Assert.Throws<ArgumentOutOfRangeException>(() => new CursorLive { Buttons = CursorButtons.Left | (CursorButtons)0x40 });
        Assert.Throws<ArgumentOutOfRangeException>(() => new CursorLive { Buttons = 0 });
    }

    [Fact]
    public void AnImageCursorIsNoLiveOne()
    {
        var e = Assert.Throws<InvalidOperationException>(() => new Cursor(Image(1), new Point(0, 0)) { Live = new CursorLive() });
        Assert.StartsWith("a live cursor of an image look", e.Message);
        Assert.Null(new Cursor(Image(1), new Point(0, 0)) { Live = null }.Live);
    }

    /// <summary>The trees kokeWM refuses as a live cursor's (m8-stage5-freeze 1.4, 1.5), each with koke-policy's words for it.</summary>
    public static TheoryData<string, Func<Node>> RefusedLiveTrees() => new()
    {
        { "a live cursor's tree with a hover style", () => new Box { Width = 24, Height = 24, Background = Prop.Look(n => n.Hovered ? Ring : Colour.White) } },
        { "a live cursor's tree with a hover or focus track", () => new Box { Background = Ring, OnHover = t => t.FadeTo(0.5, 100) } },
        { "a live cursor's tree with a hover or focus track", () => new Box { Background = Ring, Children = [new Box { OnFocusLost = t => t.FadeTo(0.5, 100) }] } },
        { "a live cursor's tree with a binding of a window's drag or resize", () => new Box { Background = Ring, OffsetX = Interaction.WindowDrag.X } },
        { "a live cursor's tree with a binding of a window's drag or resize", () => new Box { Background = Ring, Scale = Interaction.WindowResize.Length } },
        { "a live cursor's tree with a binding of the pointer's X, Y or LENGTH", () => new Box { Background = Ring, Opacity = Interaction.Pointer.X } },
        { "a live cursor's tree with a binding of the pointer's X, Y or LENGTH", () => new Box { Background = Ring, MixBackground = Interaction.Pointer.Length.Mix(Colour.White) } },
        { "an angle that drives another target than the rotation", () => new Box { Background = Ring, Opacity = Interaction.Pointer.Angle } },
        { "an angle through a stage other than a map of slope 1 or -1", () => new Box { Background = Ring, Rotation = Interaction.Pointer.Angle.Clamp(-30, 30) } },
        { "an angle through a stage other than a map of slope 1 or -1", () => new Box { Background = Ring, Rotation = Interaction.Press.Angle.Map(0, 1, 0, 2) } },
    };

    [Theory]
    [MemberData(nameof(RefusedLiveTrees))]
    public void ALiveTreeKokeWmWouldRefuseIsRefusedInItsWords(string words, Func<Node> tree)
    {
        Assert.Equal(words, Assert.Throws<DecorationException>(() => new Cursor(tree(), new Point(0, 0)) { Live = new CursorLive() }).Message);
        Assert.Equal(words, Assert.Throws<DecorationException>(() => CursorTree.Compile(tree(), live: true)).Message);
    }

    /// <summary>The trees of the live rules but the angle's are a cursor's at rest as before (kokeWM draws them once a scale).</summary>
    [Theory]
    [MemberData(nameof(RefusedLiveTrees))]
    public void ATreeOfAnotherLiveRuleIsTakenAtRest(string words, Func<Node> tree)
    {
        if (words.StartsWith("an angle", StringComparison.Ordinal)) return;
        Assert.Null(Declared(Stage5(), new Cursor(tree(), new Point(0, 0)) { Form = CursorForm.Decorate }).Cursor!.Live);
        CursorTree.Compile(tree(), live: false);
    }

    /// <summary>
    /// The angle drives a live tree's rotation, unstaged or through maps of slope 1 or -1 (one or
    /// two), from the pointer or the press; outside a live cursor's tree it is refused in kokeWM's
    /// words: a cursor at rest when the policy declares it (its liveness is set after its tree),
    /// a decoration when it is compiled, an effect when it is recorded.
    /// </summary>
    [Fact]
    public void TheAngleDrivesALiveTreesRotationAloneAndIsRefusedElsewhere()
    {
        foreach (var angle in new[]
        {
            Interaction.Pointer.Angle,
            Interaction.Press.Angle.Map(0, 1, 90, 89),
            Interaction.Pointer.Angle.Map(0, 10, 0, 10).Map(0, 1, 0, -1),
        })
        {
            var declared = Declared(Stage5(), new Cursor(new Box { Background = Ring, Rotation = angle }, new Point(0, 0)) { Live = new CursorLive() });
            var binding = Assert.Single(Assert.IsType<CursorLook.Tree>(declared.Cursor!.Look).Root.Bindings);
            Assert.Equal((UiBindTarget.Rotation, UiInputComponent.Angle), (binding.Target, binding.Component));
        }

        const string Outside = "an angle outside a live cursor's tree";
        Node Turning() => new Box { Background = Ring, Rotation = Interaction.Pointer.Angle };
        var atRest = new Cursor(Turning(), new Point(0, 0));
        Assert.Equal(Outside, Assert.Throws<DecorationException>(() => new PolicyBuilder(Stage5()).Cursors(atRest)).Message);
        Assert.Equal(Outside, Assert.Throws<DecorationException>(() => CursorTree.Compile(Turning(), live: false)).Message);

        var decoration = Assert.Throws<DecorationException>(() => Decorated.Declared(new Lambda(_ => new Column
        {
            Children = [new Box { Rotation = Interaction.Pointer.Angle }, new ClientArea { Grow = 1 }],
        })));
        Assert.Contains(Outside, decoration.Message);

        var effect = Assert.Throws<EffectException>(() => EffectDeclaration.Of(new Effects.Lambda(EffectKinds.Move, e =>
        {
            var turn = new EffectValue(EffectProp.User(1, EffectPrecision.Degrees), 0.0, 0.0) { Binding = Interaction.WindowDrag.Angle };
            return new EffectSpec { Values = { turn }, Rotation = turn.Current };
        })));
        Assert.Contains(Outside, effect.Message);
    }

    /// <summary>
    /// J-8452: a live tree whose pressed style changes its root's width or height is refused
    /// (kokeWM draws it in the rest box, cutting what is past it); the same size, a child's
    /// pressed size and a cursor at rest are taken. The SDK's nodes give no pressed size (their
    /// sizes are plain values), so the check is of the compiled tree.
    /// </summary>
    [Fact]
    public void APressedStyleThatChangesTheRootsSizeIsRefused()
    {
        const string Resized = "a live cursor's tree with a pressed style that changes the root's width or height";
        UiNode Root(UiStyle? pressed, UiNode? child = null) => new()
        {
            Id = new UiNodeId(1),
            Style = new UiStyle { Width = new UiLength.Px(24), Height = new UiLength.Px(24), Fill = new UiFill.Solid(Ring) },
            Pressed = pressed,
            Children = child is null ? [] : [child],
        };
        Assert.Equal(Resized, Assert.Throws<DecorationException>(() => CursorTree.Check(Root(new UiStyle { Width = new UiLength.Px(32) }), live: true)).Message);
        Assert.Equal(Resized, Assert.Throws<DecorationException>(() => CursorTree.Check(Root(new UiStyle { Height = new UiLength.Fraction(1) }), live: true)).Message);
        CursorTree.Check(Root(new UiStyle { Width = new UiLength.Px(24), Opacity = 0.5f }), live: true);
        CursorTree.Check(Root(null, new UiNode { Id = new UiNodeId(2), Pressed = new UiStyle { Width = new UiLength.Px(40) } }), live: true);
        CursorTree.Check(Root(new UiStyle { Width = new UiLength.Px(32) }), live: false);
    }

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    /// <summary>
    /// The SDK's refusals of a live cursor are kokeWM's words (koke-policy's `InvalidUi` and
    /// `CursorRefusal` messages, read from its source): its prefixes and each detail, those of a
    /// binding's chase and spin back too (<see cref="BindingMotionTests"/>; judgment-log 132.4).
    /// </summary>
    [Fact]
    public void TheRefusalsAreKokeWmsWords()
    {
        string Source(string file) => File.ReadAllText(Path.Combine(Here(), "..", "..", "crates", "koke-policy", "src", file));
        var (ui, check, cursor) = (Source("ui.rs"), Source(Path.Combine("ui", "check.rs")), Source("cursor.rs"));
        string[] prefixes = ["an angle ", "a live cursor's tree with ", "a binding with "];
        Assert.Contains("#[error(\"a live cursor's tree with {0}\")]", ui);
        Assert.Contains("#[error(\"an angle {0}\")]", ui);
        Assert.Contains("#[error(\"a binding with {0}\")]", ui);
        Assert.Contains("#[error(\"a live cursor of an image look\")]", cursor);
        Assert.Contains("#[error(\"a live cursor's buttons {0:#x}, past bits 0 to 4\")]", cursor);
        Assert.Contains("\"outside a live cursor's tree\"", check);
        var words = RefusedLiveTrees().Select(row => (string)row[0])
            .Concat(BindingMotionTests.Breaking().SelectMany(row => new[] { row.Live, row.AtRest }))
            .Distinct()
            .ToList();
        Assert.Contains(words, w => w.StartsWith("a binding with ", StringComparison.Ordinal));
        foreach (var refusal in words)
        {
            string prefix = Assert.Single(prefixes, p => refusal.StartsWith(p, StringComparison.Ordinal));
            Assert.Contains($"\"{refusal[prefix.Length..]}\"", check);
        }
    }
}
