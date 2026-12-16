// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Defaults;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Wire;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// kokeWM's default package of effects (m7-plan E4): the six built-in looks fx draws (zoom, zap,
/// squeezimize, fade, slide, crossfade) written as WindowEffects, each of the default package's
/// mark and standing for its built-in, driving the four channels of fx's Look (J-6170) and drawing
/// what fx draws of them; declared by every PolicyBuilder on a connection of stage 4 unless the
/// policy opts out (12.16 (c)), and written as a stage-4 connection sends them to the wire fixture
/// <c>effects-default</c>, which koke-policy reads (KOKE_REGEN=1 writes it).
/// </summary>
public class DefaultEffectsTests
{
    static PolicyContext Stage(uint version, IDefaultPackage? package = null, TextWriter? log = null) =>
        new() { ProtocolVersion = version, Log = log ?? TextWriter.Null, DefaultPackage = package };

    static readonly Effect[] Order = [Effect.Zoom, Effect.Zap, Effect.Squeezimize, Effect.Fade, Effect.Slide, Effect.Crossfade];

    static WindowEffect Of(Effect builtIn) => DefaultEffects.All().Single(e => e.StandsFor == builtIn);

    static EffectBodyDecl Body(Effect builtIn) => EffectDeclaration.Of(Of(builtIn)).Body;

    const EffectKinds ShowAndHide = EffectKinds.Open | EffectKinds.Close | EffectKinds.Minimize | EffectKinds.Restore;

    // Each built-in's triggers as fx draws them today: a show or hide draws Look::hidden of any of
    // the four (a close only from the snapshot, which the default tier asks of a closing effect),
    // a squeezimize's own target never on a close; a group switch slides or fades; a state change
    // cross-fades.
    public static TheoryData<Effect, EffectKinds, EffectInput> Shapes() => new()
    {
        { Effect.Zoom, ShowAndHide, EffectInput.Snapshot },
        { Effect.Zap, ShowAndHide, EffectInput.Snapshot },
        { Effect.Squeezimize, EffectKinds.Open | EffectKinds.Minimize | EffectKinds.Restore, EffectInput.Window },
        { Effect.Fade, ShowAndHide | EffectKinds.GroupSwitch, EffectInput.Snapshot },
        { Effect.Slide, EffectKinds.GroupSwitch, EffectInput.Window },
        { Effect.Crossfade, EffectKinds.State, EffectInput.OldAndNew },
    };

    [Fact]
    public void TheDefaultPackageIsTheSixBuiltInsInTheirOrder()
    {
        Assert.Equal(Order, DefaultEffects.All().Select(e => e.StandsFor!.Value));
        Assert.Equal(Order, DefaultEffects.Package.Effects().Select(e => e.StandsFor!.Value));
        Assert.All(DefaultEffects.All(), e => Assert.True(e.DefaultPackage));
        Assert.NotSame(DefaultEffects.All()[0], DefaultEffects.All()[0]);
    }

    [Theory]
    [MemberData(nameof(Shapes))]
    public void EachEffectIsTheDefaultPackagesStandingForItsBuiltIn(Effect builtIn, EffectKinds kinds, EffectInput input)
    {
        var effect = Of(builtIn);
        var body = Body(builtIn);
        Assert.True(body.DefaultPackage);
        Assert.Equal(builtIn, body.StandsFor);
        Assert.Equal(kinds, body.Kinds.Aggregate((EffectKinds)0, (all, k) => all | k));
        Assert.Equal(input, body.Input);
        Assert.Empty(body.Atoms);
        Assert.Empty(body.Bindings);
        Assert.Equal(0f, body.Reach);
        Assert.Null(effect.Fallback);
        var only = Assert.Single(body.Cases);
        Assert.Equal(0u, only.Mask);
    }

    // The driven values each effect declares past fx's Look: the slide's view across and down
    // (logical px), the crossfade's progress.
    static (EffectLookChannel Look, uint Key, EffectPrecision Unit)[] Extra(Effect builtIn) => builtIn switch
    {
        Effect.Slide => [(0, 1, EffectPrecision.Px), (0, 2, EffectPrecision.Px)],
        Effect.Crossfade => [(0, 3, EffectPrecision.Fraction)],
        _ => [],
    };

    /// <summary>J-6170: every effect drives the four channels of fx's Look, so that an interruption carries them all as fx's Anim of Look does.</summary>
    [Theory]
    [MemberData(nameof(Shapes))]
    public void EachEffectDrivesTheFourLookChannelsByTheTriggersTiming(Effect builtIn, EffectKinds kinds, EffectInput input)
    {
        _ = (kinds, input);
        var values = Assert.Single(Body(builtIn).Cases).Values;
        (EffectLookChannel, uint, EffectPrecision)[] looks =
        [
            (EffectLookChannel.Scale, 0, EffectPrecision.Scale), (EffectLookChannel.Alpha, 0, EffectPrecision.Fraction),
            (EffectLookChannel.Squeeze, 0, EffectPrecision.Fraction), (EffectLookChannel.Zap, 0, EffectPrecision.Fraction),
        ];
        Assert.Equal([.. looks, .. Extra(builtIn)], values.Select(v => (v.Prop.Look, v.Prop.Key, v.Prop.Precision)));
        Assert.All(values, v => Assert.IsType<EffectMotionDecl.FromTrigger>(v.Motion));
        Assert.All(values, v => Assert.Null(v.Velocity));
    }

    /// <summary>Without a rule's or the configuration's duration and curve, each takes its configuration's default (Wayfire's: m4-plan E1–E4, E8).</summary>
    [Theory]
    [InlineData(Effect.Zoom, 400, "circle")]
    [InlineData(Effect.Zap, 250, "linear")]
    [InlineData(Effect.Squeezimize, 500, "sigmoid")]
    [InlineData(Effect.Fade, 300, "circle")]
    [InlineData(Effect.Slide, 300, "circle")]
    [InlineData(Effect.Crossfade, 300, "circle")]
    public void WithoutATriggersTimingEachTakesItsBuiltInsDefault(Effect builtIn, int ms, string curve)
    {
        var motion = Assert.IsType<EffectMotionDecl.FromTrigger>(Assert.Single(Body(builtIn).Cases).Values[0].Motion);
        var timed = Assert.IsType<UiAnimation.Timed>(motion.Otherwise);
        Assert.Equal(TimeSpan.FromMilliseconds(ms), timed.Duration);
        Assert.Equal(curve switch { "circle" => Curve.WayfireCircle, "sigmoid" => Curve.WayfireSigmoid, _ => null }, timed.Curve);
    }

    [Theory]
    [MemberData(nameof(Shapes))]
    public void EachEffectsProgramsAreWithinTheContractsCost(Effect builtIn, EffectKinds kinds, EffectInput input)
    {
        _ = (kinds, input);
        foreach (var c in Body(builtIn).Cases)
        {
            Assert.InRange(IrCost.Of(c.Start.Code).Units, 0, EffectRecorder.MaxProgramCost);
            Assert.InRange(IrCost.Of(c.Frame.Code).Units, 0, EffectRecorder.MaxProgramCost);
        }
    }

    // --- Declared on a connection of stage 4. ---

    sealed class Mine : WindowEffect
    {
        public Mine() : base(EffectKinds.Open) { }

        protected override EffectSpec Build(EffectContext e)
        {
            var alpha = new EffectValue(EffectProp.Opacity, 0.0, 1.0);
            return new EffectSpec { Values = { alpha }, Opacity = alpha.Current };
        }
    }

    static List<Command.DeclareEffect> Declared(IPolicy policy) => [.. policy.Connected(new World()).OfType<Command.DeclareEffect>()];

    static Effect?[] StandsFor(IEnumerable<Command.DeclareEffect> declared) => [.. declared.Select(d => d.Effect!.Body.StandsFor)];

    [Fact]
    public void ABuilderDeclaresTheDefaultPackageOnAConnectionOfStage4AfterThePolicysEffects()
    {
        var alone = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).Build());
        Assert.Equal([1u, 2u, 3u, 4u, 5u, 6u], alone.Select(d => d.Id.Value));
        Assert.Equal(Order.Cast<Effect?>(), StandsFor(alone));
        Assert.All(alone, d => Assert.True(d.Effect!.Body.DefaultPackage));
        var mine = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).Effects(new Mine()).Build());
        Assert.Equal([null, .. Order.Cast<Effect?>()], StandsFor(mine));
        Assert.Equal([1u, 2u, 3u, 4u, 5u, 6u, 7u], mine.Select(d => d.Id.Value));
    }

    /// <summary>A policy that gives some of the default package's effects itself (to name them by its ids) has them once.</summary>
    [Fact]
    public void ThePolicysOwnDefaultPackageEffectsAreNotDeclaredTwice()
    {
        var all = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).Effects(DefaultEffects.All()).Build());
        Assert.Equal(Order.Cast<Effect?>(), StandsFor(all));
        var some = DefaultEffects.All();
        var two = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).Effects(some[3], new Mine()).Build());
        Assert.Equal([Effect.Fade, null, Effect.Zoom, Effect.Zap, Effect.Squeezimize, Effect.Slide, Effect.Crossfade], StandsFor(two));
    }

    [Fact]
    public void APolicyThatOptsOutDeclaresNoneOfTheDefaultPackage()
    {
        Assert.Empty(Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).WithoutDefaultPackage().Build()));
        var mine = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).WithoutDefaultPackage().Effects(new Mine()).Build());
        Assert.Equal([(Effect?)null], StandsFor(mine));
    }

    [Fact]
    public void BeforeStage4NothingOfTheDefaultPackageIsDeclaredOrLogged()
    {
        foreach (uint version in new uint[] { 1, 2, 3 })
        {
            var log = new StringWriter();
            Assert.Empty(Declared(new PolicyBuilder(Stage(version, DefaultEffects.Package, log)).Build()));
            Assert.Empty(log.ToString());
        }
    }

    // --- The contract's 64: the policy's effects and the default package's together (CX6-1). ---

    static WindowEffect[] OfMine(int count) => [.. Enumerable.Range(0, count).Select(_ => (WindowEffect)new Mine())];

    [Fact]
    public void FiftyEightEffectsOfThePolicysAndTheDefaultPackagesSixBuild()
    {
        var declared = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).Effects(OfMine(58)).Build());
        Assert.Equal(64, declared.Count);
        Assert.Equal(Order.Cast<Effect?>(), StandsFor(declared.Skip(58)));
    }

    /// <summary>
    /// A policy whose own effects leave no room for the default package's does not lose them
    /// unasked: its Build throws, saying how to fit (the host's generation does not load and the
    /// one that runs goes on), as only WithoutDefaultPackage() opts out (12.16 (c), J-5685).
    /// </summary>
    [Fact]
    public void FiftyNineEffectsOfThePolicysAndTheDefaultPackagesSixDoNotBuild()
    {
        var log = new StringWriter();
        var builder = new PolicyBuilder(Stage(4, DefaultEffects.Package, log)).Effects(OfMine(59));
        var refused = Assert.Throws<EffectException>(() => builder.Build());
        Assert.Contains("WithoutDefaultPackage()", refused.Message);
        Assert.Contains("65", refused.Message);
        Assert.Empty(log.ToString());
    }

    [Fact]
    public void APolicyThatOptsOutBuildsWithSixtyFourEffectsOfItsOwn()
    {
        var declared = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).WithoutDefaultPackage().Effects(OfMine(64)).Build());
        Assert.Equal(64, declared.Count);
        Assert.All(declared, d => Assert.Null(d.Effect!.Body.StandsFor));
    }

    /// <summary>The default package's effects a policy gives itself count once towards the 64.</summary>
    [Fact]
    public void ThePolicysOwnDefaultPackageEffectsCountOnceTowardsThe64()
    {
        var some = DefaultEffects.All();
        var declared = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).Effects([.. OfMine(58), some[0], some[1], some[2]]).Build());
        Assert.Equal(64, declared.Count);
        Assert.Equal(Order.Cast<Effect?>(), StandsFor(declared.Skip(58)));
        var all = Declared(new PolicyBuilder(Stage(4, DefaultEffects.Package)).Effects([.. OfMine(58), .. DefaultEffects.All()]).Build());
        Assert.Equal(64, all.Count);
    }

    // The serving host: the built-in policy `create`, given the default package as the launchers give it.
    static GenerationalPolicy Serving(Func<PolicyContext, IPolicy> create, TextWriter? log = null) =>
        new(create, new GenerationLoader(), null, new ManualClock(), log ?? TextWriter.Null, "host", defaultPackage: DefaultEffects.Package);

    static List<W.Command> Opening(IReadOnlyList<W.FromPolicy> frames) => Assert.Single(frames).Commands.Commands_.ToList();

    [Fact]
    public void TheHostGivesEveryGenerationTheDefaultPackage()
    {
        var four = Opening(Serving(c => new PolicyBuilder(c).Build()).Start(4, null));
        Assert.Equal(W.Command.KindOneofCase.ResetDeclarations, four[0].KindCase);
        var effects = four.Where(c => c.KindCase == W.Command.KindOneofCase.DeclareEffect).ToList();
        Assert.Equal(6, effects.Count);
        Assert.All(effects, e => Assert.True(e.DeclareEffect.DefaultPackage));
        var three = Opening(Serving(c => new PolicyBuilder(c).Build()).Start(3, null));
        Assert.DoesNotContain(three, c => c.KindCase == W.Command.KindOneofCase.DeclareEffect);
    }

    /// <summary>
    /// 12.16 (a)'s WARN (kokeWM's, E5): a policy that opts out and declares nothing else opens a
    /// session of stage 4 with a batch that resets the declarations and declares no effect of the
    /// default package's mark: kokeWM, whose copy holds no default tier, warns of it once.
    /// </summary>
    [Fact]
    public void APolicyThatOptsOutOpensStage4WithABatchOfNoDefaultPackage()
    {
        var opening = Opening(Serving(c => new PolicyBuilder(c).WithoutDefaultPackage().Build()).Start(4, null));
        Assert.Equal(W.Command.KindOneofCase.ResetDeclarations, opening[0].KindCase);
        Assert.DoesNotContain(opening, c => c.KindCase == W.Command.KindOneofCase.DeclareEffect && c.DeclareEffect.DefaultPackage);
        Assert.DoesNotContain(opening, c => c.KindCase == W.Command.KindOneofCase.DeclareEffect);
    }

    // --- The seam: the wire fixture effects-default. ---

    static bool Regenerating => Environment.GetEnvironmentVariable("KOKE_REGEN") == "1";

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    const string About =
        "Added by E4 (DEF): kokeWM's default package of effects (Koke.Policy.Defaults' DefaultEffects: zoom, zap, squeezimize, fade, slide and crossfade, ids 1 to 6, " +
        "each of the default package's mark and standing for its built-in) as a connection of stage 4 opens with them: the host's opening batch of a policy that declares " +
        "nothing of its own (ResetDeclarations, its empty groups, the six effects). Koke.Policy.Tests' DefaultEffectsTests writes it from the SDK's recording and fails when it is stale; " +
        "koke-policy reads it (its shape is taken, nothing refused), and kokeWM's tests may run its programs (the seam of E4's DEF and JOIN).";

    const string Expect = """
        [
          {
           "read": "commands",
           "refused": [],
           "rejected": [],
           "effects": [
            "reset",
            {"declare": 1, "kinds": 4, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": true, "stands_for": "ZOOM"},
            {"declare": 2, "kinds": 4, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": true, "stands_for": "ZAP"},
            {"declare": 3, "kinds": 3, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": true, "stands_for": "SQUEEZIMIZE"},
            {"declare": 4, "kinds": 5, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": true, "stands_for": "FADE"},
            {"declare": 5, "kinds": 1, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": true, "stands_for": "SLIDE"},
            {"declare": 6, "kinds": 1, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": true, "stands_for": "CROSSFADE"}
           ]
          }
         ]
        """;

    /// <summary>
    /// The opening batch's commands up to the simulations (S3's simulation-default has those,
    /// O4's overview-default the overview modes: DefaultWobblyTests holds the three fixtures to
    /// one batch).
    /// </summary>
    [Fact]
    public void TheDefaultPackageAsAStage4ConnectionSendsItIsTheWireFixture()
    {
        var made = Serving(c => new PolicyBuilder(c).Build()).Start(4, null)
            .Select(m => new W.FromPolicy
            {
                Commands = new W.Commands
                {
                    Commands_ =
                    {
                        m.Commands.Commands_.Where(c => c.KindCase is not (W.Command.KindOneofCase.DeclareSimulation or W.Command.KindOneofCase.SetSimulationRules or W.Command.KindOneofCase.DeclareOverview)),
                    },
                },
            })
            .ToList();
        var source = Path.GetFullPath(Path.Combine(Here(), "..", "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier4", "effects-default.json"));
        if (Regenerating)
        {
            var written = new JsonObject
            {
                ["about"] = About,
                ["direction"] = "from_policy",
                ["version"] = 4,
                ["frames"] = new JsonArray([.. made.Select(m => JsonNode.Parse(JsonFormatter.Default.Format(m)))]),
                ["expect"] = JsonNode.Parse(Expect),
            };
            var options = new JsonSerializerOptions { WriteIndented = true, IndentSize = 1, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
            File.WriteAllText(source, written.ToJsonString(options) + "\n");
        }
        var fixture = JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", "effects-default.json")))!;
        var frames = fixture["frames"]!.AsArray();
        Assert.Equal(made.Count, frames.Count);
        for (int n = 0; n < made.Count; n++)
            Assert.Equal(made[n], JsonParser.Default.Parse<W.FromPolicy>(frames[n]!.ToJsonString()));
        Assert.True(JsonNode.DeepEquals(JsonNode.Parse(Expect), fixture["expect"]), "the expectation is the test's");
        Assert.All(made, m => Assert.InRange(m.CalculateSize(), 1, Frames.DefaultMaxFrame));
    }

    // --- The C# reference evaluation held to fx's looks. ---

    static Dictionary<EffectSymbolCode, double> Scenario(double[] rest, double[] old, double zoomFrom, double dx, double dy, bool showing)
    {
        var symbols = Enum.GetValues<EffectSymbolCode>().ToDictionary(s => s, _ => 0.0);
        (symbols[EffectSymbolCode.RestLeft], symbols[EffectSymbolCode.RestTop], symbols[EffectSymbolCode.RestRight], symbols[EffectSymbolCode.RestBottom]) = (rest[0], rest[1], rest[2], rest[3]);
        (symbols[EffectSymbolCode.OldLeft], symbols[EffectSymbolCode.OldTop], symbols[EffectSymbolCode.OldRight], symbols[EffectSymbolCode.OldBottom]) = (old[0], old[1], old[2], old[3]);
        (symbols[EffectSymbolCode.OutputLeft], symbols[EffectSymbolCode.OutputTop], symbols[EffectSymbolCode.OutputRight], symbols[EffectSymbolCode.OutputBottom]) = (0, 0, 1920, 1080);
        (symbols[EffectSymbolCode.TargetLeft], symbols[EffectSymbolCode.TargetTop], symbols[EffectSymbolCode.TargetRight], symbols[EffectSymbolCode.TargetBottom]) = (960, 1080, 960, 1080);
        symbols[EffectSymbolCode.ZoomFrom] = zoomFrom;
        (symbols[EffectSymbolCode.SwitchDx], symbols[EffectSymbolCode.SwitchDy]) = (dx, dy);
        symbols[EffectSymbolCode.Showing] = showing ? 1.0 : 0.0;
        symbols[EffectSymbolCode.Duration] = 0.3;
        symbols[EffectSymbolCode.Scale] = 1.0;
        return symbols;
    }

    // Windows on an output, one smaller than a zap's line down, one partly off the output's left,
    // and one exactly the line wide; each with an old place (a state change's) and a group switch's step.
    static IEnumerable<Dictionary<EffectSymbolCode, double>> Scenarios() =>
        from s in new (double[] At, double[] Old, double ZoomFrom, double Dx, double Dy)[]
        {
            ([100, 50, 900, 650], [0, 0, 1920, 1080], 1.0 / 3, 1940, 0),
            ([12.25, 7.5, 13.5, 8], [10, 7, 30.5, 9.25], 0.5, 0, -1100),
            ([-300, 20, 1, 1080], [-300, 20, 1, 1080], 0.25, -3880, 1100),
            ([0.5, -7.25, 2.5, 1.75], [400, 300, 1200, 900], 1.0, 0, 0),
        }
        from showing in new[] { true, false }
        select Scenario(s.At, s.Old, s.ZoomFrom, s.Dx, s.Dy, showing);

    static readonly double[] Scales = [0.0, 0.25, 1.0 / 3, 1.0, 1.5];
    static readonly double[] Alphas = [-0.25, 0.0, 0.5, 1.0, 1.5];
    static readonly double[] Squeezes = [-0.25, 0.0, 0.5, 1.0];
    static readonly double[] Zaps = [0.0, 0.25, 0.5, 0.75, 1.0, 1.25];
    static readonly double[] Views = [-1940.0, -37.5, 0.0, 1100.0];
    static readonly double[] Progress = [-0.25, 0.0, 0.5, 0.9999999999999999, 1.0, 1.5];

    static IEnumerable<double[]> Points(Effect builtIn)
    {
        var looks = from scale in Scales from alpha in Alphas from squeeze in Squeezes from zap in Zaps select new[] { scale, alpha, squeeze, zap };
        return builtIn switch
        {
            Effect.Slide => from look in looks.Where((_, i) => i % 7 == 0) from x in Views from y in Views select (double[])[.. look, x, y],
            Effect.Crossfade => from look in looks.Where((_, i) => i % 5 == 0) from p in Progress select (double[])[.. look, p],
            _ => looks,
        };
    }

    // What fx shows of the driven values `point` on `scenario` for `builtIn`, as the frame's outputs:
    // the drawn edges, alpha, squeeze (0: not squeezed) and, for a crossfade, its mix.
    static double[] Expected(Effect builtIn, Dictionary<EffectSymbolCode, double> scenario, double[] point)
    {
        double[] rest = [scenario[EffectSymbolCode.RestLeft], scenario[EffectSymbolCode.RestTop], scenario[EffectSymbolCode.RestRight], scenario[EffectSymbolCode.RestBottom]];
        var visual = FxLook.Of(new FxLook.Look(point[0], point[1], point[2], point[3]), rest);
        var drawn = visual.Drawn;
        double[] tail = [];
        if (builtIn == Effect.Slide)
        {
            bool showing = scenario[EffectSymbolCode.Showing] != 0.0;
            var (wallX, wallY) = showing ? (0.0, 0.0) : (-scenario[EffectSymbolCode.SwitchDx], -scenario[EffectSymbolCode.SwitchDy]);
            drawn = FxLook.Moved(drawn, wallX - point[4], wallY - point[5]);
        }
        if (builtIn == Effect.Crossfade)
        {
            double[] old = [scenario[EffectSymbolCode.OldLeft], scenario[EffectSymbolCode.OldTop], scenario[EffectSymbolCode.OldRight], scenario[EffectSymbolCode.OldBottom]];
            double t = FxLook.Clamp(point[4], 0.0, 1.0);
            drawn = FxLook.Between(old, rest, t);
            tail = [FxLook.Mix(point[4])];
        }
        return [.. drawn, visual.Alpha, visual.Squeeze ?? 0.0, .. tail];
    }

    // The outputs kokeWM takes of the frame program as fx draws them: alpha and squeeze clamped
    // (fx::declared's run does), a squeeze of 0 (either sign) none.
    static double[] AsFxTakesThem(double[] outputs, IReadOnlyList<EffectOutputField> fields) =>
        [.. outputs.Zip(fields, (v, f) => f switch
        {
            EffectOutputField.Alpha or EffectOutputField.Crossfade => FxLook.Clamp(v, 0.0, 1.0),
            EffectOutputField.Squeeze => v == 0.0 ? 0.0 : FxLook.Clamp(v, 0.0, 1.0),
            _ => v,
        })];

    // A built-in's look where it hides (fx's Look::hidden; squeezimize into its target, J-6169's (d)).
    static double[] Hidden(Effect builtIn, double zoomFrom) => builtIn switch
    {
        Effect.Zoom => [zoomFrom, 0, 0, 0],
        Effect.Zap => [1, 0, 0, 1],
        Effect.Squeezimize => [1, 1, 1, 0],
        Effect.Fade => [1, 0, 0, 0],
        _ => [1, 1, 0, 0],
    };

    static bool Same(double a, double b) => a == b || (double.IsNaN(a) && double.IsNaN(b));

    [Theory]
    [MemberData(nameof(Shapes))]
    public void TheReferenceEvaluationOfEachEffectIsWhatFxDraws(Effect builtIn, EffectKinds kinds, EffectInput input)
    {
        _ = (kinds, input);
        var effect = Of(builtIn);
        var body = EffectDeclaration.Of(effect).Body;
        var c = Assert.Single(body.Cases);
        var props = c.Values.Select(v => (v.Prop.Look, v.Prop.Key)).ToList();
        int compared = 0;
        foreach (var scenario in Scenarios())
        {
            bool showing = scenario[EffectSymbolCode.Showing] != 0.0;
            double[] identity = [1, 1, 0, 0];
            var hidden = Hidden(builtIn, scenario[EffectSymbolCode.ZoomFrom]);
            var (from, to) = showing ? (hidden, identity) : (identity, hidden);
            double[] extraEnds = builtIn switch
            {
                Effect.Slide => [-scenario[EffectSymbolCode.SwitchDx], 0, -scenario[EffectSymbolCode.SwitchDy], 0],
                Effect.Crossfade => [0, 1],
                _ => [],
            };
            double[] wantEnds = [.. from.Zip(to).SelectMany(p => new[] { p.First, p.Second }), .. extraEnds];
            foreach (var point in Points(builtIn))
            {
                var (ends, outputs) = EffectReference.Evaluate(effect, body.Atoms, c.Mask, leaf => leaf switch
                {
                    StartLeaf s => scenario[s.Symbol],
                    DrivenLeaf d => point[props.IndexOf((d.Value.Prop.Look, d.Value.Prop.Key))],
                    _ => throw new NotSupportedException($"the grid gives no {leaf}"),
                });
                Assert.Equal(wantEnds.Length, ends.Length);
                for (int i = 0; i < ends.Length; i++)
                    Assert.True(Same(wantEnds[i], ends[i]), $"{builtIn} end {i}: {ends[i]}, fx {wantEnds[i]}");
                var got = AsFxTakesThem(outputs, c.Outputs);
                var want = Expected(builtIn, scenario, point);
                Assert.Equal(want.Length, got.Length);
                for (int i = 0; i < got.Length; i++)
                {
                    Assert.True(Same(want[i], got[i]), $"{builtIn} {c.Outputs[i]} at [{string.Join(", ", point)}] showing {showing}: {got[i]:R}, fx {want[i]:R}");
                    compared++;
                }
            }
        }
        Assert.True(compared > 1000, $"only {compared} values compared");
    }
}
