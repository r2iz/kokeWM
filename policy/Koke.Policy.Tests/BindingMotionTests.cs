// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// A live angle's chase and spin back in the SDK (stage 5 amended; m8-stage5-freeze 1.1, 1.4,
/// 1.5; judgment-log 132.4): <see cref="InteractionValue.Chase"/> and
/// <see cref="InteractionValue.SpinBack"/> carry their animation and milliseconds per degree into
/// the declared <see cref="UiBinding"/> and onto the wire, in either order with the stages; off
/// the angle, and a spin back of the pointer's angle, they are refused at once in kokeWM's words
/// (a rule before a number, as kokeWM checks them); a raw cursor tree is refused as kokeWM refuses
/// it, the rules of its kind of tree first. The cursor-turning wire fixture is this SDK's.
/// </summary>
public class BindingMotionTests
{
    static readonly UiColor Ring = Colour.FromHex("#3366FFFF");

    static PolicyContext Stage5() => new() { ProtocolVersion = 5, Log = TextWriter.Null, Ui = new UiSession() };

    // An osu!-like cursor's rotation: a press's angle through a map of slope 1, chased along
    // 120 ms of OutQuint, spun back along 200 ms of OutElasticQuarter and 400/960 ms a degree.
    static InteractionValue Turning() => Interaction.Press.Angle.Map(0, 1, -65.7, -64.7)
        .Chase(Animation.Timed(120, Easing.OutQuint))
        .SpinBack(Animation.Timed(200, Easing.OutElasticQuarter), millisecondsPerDegree: 400.0 / 960);

    static Command.DeclareCursor Declared(InteractionValue rotation) =>
        Assert.IsType<Command.DeclareCursor>(Assert.Single(new PolicyBuilder(Stage5()).Cursors(new Cursor(new Box
        {
            Width = 24,
            Height = 24,
            CornerRadius = 12,
            BorderWidth = 2,
            BorderColour = Ring,
            Rotation = rotation,
        }, new Point(12, 12))
        {
            Live = new CursorLive { Buttons = CursorButtons.Left },
        }).Build().Connected(new World { Serial = 1 })));

    static UiBinding Bound(InteractionValue rotation) =>
        Assert.Single(Assert.IsType<CursorLook.Tree>(Declared(rotation).Cursor!.Look).Root.Bindings);

    static W.UiBinding Wired(InteractionValue rotation) =>
        Assert.Single(WireMapping.ToWire(Declared(rotation)).DeclareCursor.Look.Tree.Bindings);

    static Curve.Lut Table(Easing easing) => Assert.IsType<Curve.Lut>(Assert.IsType<UiAnimation.Timed>(Animation.Timed(1, easing)).Curve);

    /// <summary>
    /// A chase is the binding's, as given, and goes on the wire as the node's animations do (a
    /// timed one's duration and its 64 values, a spring, none); a binding without one has none.
    /// </summary>
    [Fact]
    public void AChasedAngleCarriesItsChaseOnTheWire()
    {
        Assert.Equal(Animation.Timed(120, Easing.OutQuint), Bound(Turning()).Chase);
        var chase = Wired(Turning()).Chase;
        Assert.Equal(W.UiAnimation.KindOneofCase.Timed, chase.KindCase);
        Assert.Equal(120u, chase.Timed.DurationMs);
        Assert.Equal(Table(Easing.OutQuint).Values, chase.Timed.Curve.Lut.Values);

        var spring = Wired(Interaction.Pointer.Angle.Chase(Spring.With(0.3, 0.9))).Chase;
        Assert.Equal(new W.UiAnimation { Spring = new W.UiSpring { Response = 0.3f, DampingFraction = 0.9f } }, spring);
        Assert.Equal(new W.UiAnimation { None = new W.Empty() }, Wired(Interaction.Press.Angle.Chase(Animation.None)).Chase);

        var plain = Bound(Interaction.Press.Angle);
        Assert.Null(plain.Chase);
        Assert.Null(plain.SpinBack);
        Assert.Equal(0f, plain.SpinBackMillisecondsPerDegree);
        var wired = Wired(Interaction.Press.Angle);
        Assert.Null(wired.Chase);
        Assert.Null(wired.SpinBack);
        Assert.Equal(0f, wired.SpinBackMsPerDegree);
    }

    /// <summary>
    /// A spin back is the binding's timed animation and its milliseconds per degree (a float, as
    /// the contract's), and goes on the wire as an AnimationSpec of its duration and curve alone;
    /// without milliseconds per degree, 0.
    /// </summary>
    [Fact]
    public void ASpinBackCarriesItsCurveAndMillisecondsPerDegree()
    {
        var bound = Bound(Turning());
        Assert.Equal(Animation.Timed(200, Easing.OutElasticQuarter), bound.SpinBack);
        Assert.Equal((float)(400.0 / 960), bound.SpinBackMillisecondsPerDegree);
        var wired = Wired(Turning());
        Assert.Equal(new W.AnimationSpec { DurationMs = 200, Curve = new W.Curve { Lut = new W.Lut { Values = { Table(Easing.OutElasticQuarter).Values } } } }, wired.SpinBack);
        Assert.Equal(0.41666666f, wired.SpinBackMsPerDegree);

        var linear = Wired(Interaction.Press.Angle.SpinBack(Animation.Timed(300)));
        Assert.Equal(new W.AnimationSpec { DurationMs = 300 }, linear.SpinBack);
        Assert.Equal(0f, linear.SpinBackMsPerDegree);
    }

    /// <summary>A chase and a spin back are not stages: they come before or after the maps alike, the last of each kept.</summary>
    [Fact]
    public void MapAndChaseComeInEitherOrder()
    {
        var chase = Animation.Timed(120, Easing.OutQuint);
        var spin = Animation.Timed(200, Easing.OutElasticQuarter);
        var first = Bound(Interaction.Press.Angle.Chase(chase).SpinBack(spin, 0.5).Map(0, 1, 90, 89));
        var last = Bound(Interaction.Press.Angle.Map(0, 1, 90, 89).SpinBack(spin, 0.5).Chase(chase));
        var between = Bound(Interaction.Press.Angle.Chase(Spring.Snappy).Map(0, 1, 90, 89).SpinBack(Animation.Timed(50), 3).Chase(chase).SpinBack(spin, 0.5));
        Assert.Equal(first, last);
        Assert.Equal(first, between);
        Assert.Equal([new UiStage.Map(0, 1, 90, 89)], first.Stages);
        Assert.Equal(chase, first.Chase);
        Assert.Equal(spin, first.SpinBack);
        Assert.Equal(0.5f, first.SpinBackMillisecondsPerDegree);
        var four = Interaction.Press.Angle.Chase(chase).Map(0, 1, 0, 1).Map(0, 1, 0, 1).Map(0, 1, 0, 1).Map(0, 1, 0, 1);
        Assert.Throws<InvalidOperationException>(() => four.Map(0, 1, 0, 1));
    }

    /// <summary>
    /// A chase or a spin back off the angle, and a spin back of the pointer's angle (whose source
    /// never ends in a live cursor's tree), are refused at once in kokeWM's words (its
    /// <c>InvalidUi::Turning</c>), before the numbers, as kokeWM checks a binding's rules before
    /// them; a spin back is timed, and its milliseconds per degree finite as a float (1e39 is not:
    /// judgment-log 132.6's J-9094) and not negative.
    /// </summary>
    [Fact]
    public void AChaseOrSpinBackOffTheAngleIsRefusedInKokeWmsWords()
    {
        const string Off = "a binding with a chase or a spin back but no angle";
        const string OfThePointer = "a binding with a spin back of the pointer's angle";
        var timed = Animation.Timed(200, Easing.OutElasticQuarter);
        Assert.Equal(Off, Assert.Throws<InvalidOperationException>(() => Interaction.Press.X.Chase(Spring.Smooth)).Message);
        Assert.Equal(Off, Assert.Throws<InvalidOperationException>(() => Interaction.WindowDrag.Length.Map(0, 1, 0, 1).Chase(Animation.None)).Message);
        Assert.Equal(Off, Assert.Throws<InvalidOperationException>(() => Interaction.Pointer.Speed.SpinBack(timed)).Message);
        Assert.Equal(OfThePointer, Assert.Throws<InvalidOperationException>(() => Interaction.Pointer.Angle.SpinBack(timed)).Message);
        Assert.Equal(Off, Assert.Throws<InvalidOperationException>(() => Interaction.Press.X.SpinBack(Spring.Smooth, double.NaN)).Message);
        Assert.Equal(OfThePointer, Assert.Throws<InvalidOperationException>(() => Interaction.Pointer.Angle.SpinBack(Spring.Smooth, -1)).Message);

        Assert.Throws<ArgumentException>(() => Interaction.Press.Angle.SpinBack(Spring.Smooth));
        Assert.Throws<ArgumentException>(() => Interaction.Press.Angle.SpinBack(Animation.None));
        foreach (double ms in new[] { double.NaN, double.PositiveInfinity, double.NegativeInfinity, -0.5, 1e39 })
        {
            var e = Assert.Throws<ArgumentOutOfRangeException>(() => Interaction.Press.Angle.SpinBack(timed, ms));
            Assert.StartsWith("a spin back's milliseconds per degree", e.Message);
        }
        Assert.Throws<ArgumentNullException>(() => Interaction.Press.Angle.Chase(null!));
        Assert.Throws<ArgumentNullException>(() => Interaction.Press.Angle.SpinBack(null!));
        Assert.Equal(12f, Bound(Interaction.Press.Angle.SpinBack(timed, 12)).SpinBackMillisecondsPerDegree);
        Assert.Equal(Spring.Smooth, Bound(Interaction.Pointer.Angle.Chase(Spring.Smooth)).Chase);
    }

    static UiNode Holding(UiBinding binding) => new()
    {
        Id = new UiNodeId(1),
        Style = new UiStyle { Width = new UiLength.Px(24), Height = new UiLength.Px(24), Fill = new UiFill.Solid(Ring) },
        Bindings = [binding],
    };

    static UiBinding Raw(UiBindTarget target, UiInteraction source, UiInputComponent component, params UiStage[] stages) =>
        new(target, source, component, [.. stages]);

    static UiBinding PressAngle => Raw(UiBindTarget.Rotation, UiInteraction.Press, UiInputComponent.Angle, new UiStage.Map(0, 1, -65.7f, -64.7f));

    /// <summary>
    /// koke-policy's <c>a_chase_or_a_spin_back_is_an_angle_s_alone</c>: each binding breaks one
    /// rule of a chase or a spin back, with kokeWM's words for it in a live cursor's tree and in a
    /// tree at rest (where the angle's rule comes first).
    /// </summary>
    public static IEnumerable<(string Name, UiBinding Binding, string Live, string AtRest)> Breaking()
    {
        const string Off = "a binding with a chase or a spin back but no angle";
        const string OfThePointer = "a binding with a spin back of the pointer's angle";
        const string Without = "a binding with milliseconds per degree but no spin back";
        const string Outside = "an angle outside a live cursor's tree";
        var spring = new UiAnimation.Spring(0.3f, 1);
        var timed = new UiAnimation.Timed(TimeSpan.FromMilliseconds(200), null);
        yield return ("a press's X chased", Raw(UiBindTarget.OffsetX, UiInteraction.Press, UiInputComponent.X) with { Chase = spring }, Off, Off);
        yield return ("a press's length spun back", Raw(UiBindTarget.OffsetY, UiInteraction.Press, UiInputComponent.Length) with { SpinBack = timed }, Off, Off);
        yield return ("the pointer's speed in milliseconds per degree", Raw(UiBindTarget.Scale, UiInteraction.Pointer, UiInputComponent.Speed) with { SpinBackMillisecondsPerDegree = 0.5f }, Without, Without);
        yield return ("the pointer's angle spun back", Raw(UiBindTarget.Rotation, UiInteraction.Pointer, UiInputComponent.Angle) with { SpinBack = timed }, OfThePointer, Outside);
        yield return ("a press's angle in milliseconds per degree", PressAngle with { SpinBackMillisecondsPerDegree = 0.5f }, Without, Outside);
    }

    /// <summary>
    /// A raw cursor tree whose binding breaks a rule of a chase or a spin back is refused in
    /// kokeWM's words, live and at rest (koke-policy's table, row by row); a live tree's press angle
    /// with both, and the pointer's angle with a chase, are taken.
    /// </summary>
    [Fact]
    public void ARawCursorTreeWithAChaseOffTheAngleIsRefused()
    {
        foreach (var (name, binding, live, atRest) in Breaking())
        {
            Assert.True(live == Assert.Throws<DecorationException>(() => CursorTree.Check(Holding(binding), live: true)).Message, name);
            Assert.True(atRest == Assert.Throws<DecorationException>(() => CursorTree.Check(Holding(binding), live: false)).Message, name);
        }
        CursorTree.Check(Holding(PressAngle with
        {
            Chase = new UiAnimation.Timed(TimeSpan.FromMilliseconds(120), null),
            SpinBack = new UiAnimation.Timed(TimeSpan.FromMilliseconds(200), null),
            SpinBackMillisecondsPerDegree = 0.5f,
        }), live: true);
        CursorTree.Check(Holding(Raw(UiBindTarget.Rotation, UiInteraction.Pointer, UiInputComponent.Angle) with { Chase = new UiAnimation.Spring(0.3f, 1) }), live: true);
        CursorTree.Check(Holding(Raw(UiBindTarget.Rotation, UiInteraction.Pointer, UiInputComponent.Angle) with { Chase = new UiAnimation.None() }), live: true);
    }

    /// <summary>
    /// koke-policy's <c>a_binding_s_rules_come_before_its_chase_s_and_spin_back_s_numbers</c> and
    /// the rules of the tree's kind (judgment-log 132.2's J-9064): the angle's and a live tree's
    /// rules come first, then a chase's or a spin back's, and their numbers last (which the SDK does
    /// not read): NaN milliseconds per degree without a spin back, and a chase of a NaN spring off
    /// the angle, are refused by the rule, in the same words as kokeWM's.
    /// </summary>
    [Fact]
    public void ABindingsRulesComeBeforeItsChasesAndSpinBacksNumbers()
    {
        var nanSpring = new UiAnimation.Spring(float.NaN, 1);
        (string Name, UiBinding Binding, bool Live, string Words)[] cases =
        [
            ("NaN milliseconds per degree without a spin back", PressAngle with { SpinBackMillisecondsPerDegree = float.NaN }, true,
                "a binding with milliseconds per degree but no spin back"),
            ("a NaN spring's chase off the angle", Raw(UiBindTarget.OffsetX, UiInteraction.Press, UiInputComponent.X) with { Chase = nanSpring }, true,
                "a binding with a chase or a spin back but no angle"),
            ("the pointer's X chased in a live tree", Raw(UiBindTarget.OffsetX, UiInteraction.Pointer, UiInputComponent.X) with { Chase = nanSpring }, true,
                "a live cursor's tree with a binding of the pointer's X, Y or LENGTH"),
            ("a window's drag spun back in a live tree", Raw(UiBindTarget.OffsetX, UiInteraction.WindowDrag, UiInputComponent.X) with { SpinBack = new UiAnimation.Timed(TimeSpan.Zero, null) }, true,
                "a live cursor's tree with a binding of a window's drag or resize"),
            ("an angle driving the opacity, chased", Raw(UiBindTarget.Opacity, UiInteraction.Press, UiInputComponent.Angle) with { Chase = nanSpring }, true,
                "an angle that drives another target than the rotation"),
            ("a press's angle chased at rest", PressAngle with { Chase = nanSpring, SpinBackMillisecondsPerDegree = float.NaN }, false,
                "an angle outside a live cursor's tree"),
        ];
        foreach (var (name, binding, live, words) in cases)
            Assert.True(words == Assert.Throws<DecorationException>(() => CursorTree.Check(Holding(binding), live)).Message, name);
    }

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    const string FixtureAbout =
        "Stage 5's amended live angle (m8-stage5-freeze 1.1, 1.4, 1.5, 4; judgment-log 132.4): cursor 1, live for the left button, a ring whose rotation " +
        "a press's angle drives through a map of slope 1, chased along 120 ms of OutQuint (osu!framework's formula in 64 values) and spun back along 200 ms " +
        "of OutElasticQuarter (64 values past 1) and 400/960 ms a degree, as the SDK declares it on a connection of stage 5 (Koke.Policy.Tests' " +
        "BindingMotionTests writes it with KOKE_REGEN=1; its .frames are Tier5FixtureTests'). Then cursor 2 at rest (not live) whose ring's PRESS X binding " +
        "has a chase: of version 5 by that alone, refused by a session of version 5 (CURSOR, INVALID: a chase off the angle). Then both on a session of " +
        "version 4, which refuses each command whole (NotInVersion: the SDK's host strips the bindings first). The summary's \"turning\" lists each binding " +
        "with a chase or a spin back of the cursors after the batch: the cursor's id, the timed chase's milliseconds (null: a spring, none or no chase), " +
        "the spin back's milliseconds (null: none) and its microseconds per degree, rounded.";

    const string FixtureExpect = """
        [
          {
           "read": "commands",
           "versions": [5],
           "refused": [],
           "rejected": [],
           "cursors": [{"id": 1, "live": 1}],
           "turning": [{"id": 1, "chase_ms": 120, "spin_back_ms": 200, "us_per_degree": 417}]
          },
          {
           "read": "commands",
           "versions": [5],
           "refused": [{"kind": "CURSOR", "reason": "INVALID", "index": 0}],
           "rejected": [],
           "cursors": [],
           "turning": []
          },
          {
           "read": "commands",
           "session": 4,
           "versions": [5],
           "refused": [],
           "rejected": [{"index": 0, "why": "NotInVersion"}],
           "cursors": []
          },
          {
           "read": "commands",
           "session": 4,
           "versions": [5],
           "refused": [],
           "rejected": [{"index": 0, "why": "NotInVersion"}],
           "cursors": []
          }
        ]
        """;

    // The fixture's frames: the turning cursor as the SDK declares it, then cursor 2 at rest with
    // a chase off the angle (which the SDK does not make: from the wire's types), then both again.
    static W.FromPolicy[] TurningFrames()
    {
        var live = WireMapping.ToWire(Declared(Turning()));
        var atRest = live.Clone();
        atRest.DeclareCursor.Id = new W.CursorId { Value = 2 };
        atRest.DeclareCursor.Live = null;
        var tree = atRest.DeclareCursor.Look.Tree;
        tree.Bindings.Clear();
        tree.Bindings.Add(new W.UiBinding
        {
            Target = W.UiBindTarget.OffsetX,
            Source = W.UiInteraction.Press,
            Component = W.UiInputComponent.X,
            Chase = new W.UiAnimation { Spring = new W.UiSpring { Response = 0.3f, DampingFraction = 1 } },
        });
        W.FromPolicy Frame(W.Command command) => new() { Commands = new W.Commands { Commands_ = { command } } };
        return [Frame(live), Frame(atRest), Frame(live), Frame(atRest)];
    }

    /// <summary>
    /// m8-stage5-freeze 4's cursor-turning: the SDK's turning cursor, and the same frames as the
    /// fixture holds them byte for byte (koke-policy reads it too: tier5_fixtures.rs takes the first
    /// frame, refuses the second and rejects both in a session of version 4). KOKE_REGEN=1 writes
    /// the fixture's JSON (its .frames are Tier5FixtureTests').
    /// </summary>
    [Fact]
    public void TheTurningCursorIsTheWireFixtureCursorTurning()
    {
        var made = TurningFrames();
        Assert.Equal(1u, made[0].Commands.Commands_[0].DeclareCursor.Id.Value);
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1")
        {
            var written = new JsonObject
            {
                ["about"] = FixtureAbout,
                ["direction"] = "from_policy",
                ["version"] = 5,
                ["frames"] = new JsonArray([.. made.Select(f => JsonNode.Parse(JsonFormatter.Default.Format(f)))]),
                ["expect"] = JsonNode.Parse(FixtureExpect),
            };
            var options = new JsonSerializerOptions { WriteIndented = true, IndentSize = 1, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
            File.WriteAllText(Path.Combine(Here(), "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier5", "cursor-turning.json"), written.ToJsonString(options) + "\n");
        }
        var fixture = JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier5", "cursor-turning.json")))!;
        Assert.Equal(made, fixture["frames"]!.AsArray().Select(f => JsonParser.Default.Parse<W.FromPolicy>(f!.ToJsonString())));
        var bytes = new MemoryStream();
        foreach (var frame in made) frame.WriteDelimitedTo(bytes);
        Assert.Equal(bytes.ToArray(), File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "tier5", "cursor-turning.frames")));
        Assert.True(JsonNode.DeepEquals(JsonNode.Parse(FixtureExpect), fixture["expect"]), "the expectation is the test's");
        Assert.Equal(FixtureAbout, fixture["about"]!.GetValue<string>());
    }
}
