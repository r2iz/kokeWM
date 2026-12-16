// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// The record of an effect (m7-plan 4.2; P0-4): Build run once per combination of the facts it
/// reads, split into the start program and the frame program, made twice to see that it is
/// pure, and refused clearly past the contract's caps (m7-stage4-freeze 1.2, 1.7; the sample
/// effect-limits: the SDK refuses what kokeWM would).
/// </summary>
public class EffectRecordTests
{
    static EffectBodyDecl Record(Func<EffectContext, EffectSpec> build, EffectKinds kinds = EffectKinds.Open) =>
        EffectDeclaration.Of(new Lambda(kinds, build)).Body;

    static EffectException Refused(Func<EffectContext, EffectSpec> build, EffectKinds kinds = EffectKinds.Open) =>
        Assert.Throws<EffectException>(() => Record(build, kinds));

    static EffectSpec Fading(EffectContext e, double from)
    {
        var alpha = new EffectValue(EffectProp.Opacity, from, 1.0);
        return new EffectSpec { Values = { alpha }, Opacity = alpha.Current };
    }

    /// <summary>A fact first read down a branch is found too: Build runs again for every combination, and each is a case of its own (bit i: the i-th fact read).</summary>
    [Fact]
    public void BuildRunsOncePerCombinationOfTheFactsItReads()
    {
        int runs = 0;
        var body = Record(e =>
        {
            runs++;
            if (!e.HasTarget) return Fading(e, 0.0);
            return Fading(e, e.Maximized ? 0.75 : 0.5);
        });
        Assert.Equal([EffectAtomKind.HasTarget, EffectAtomKind.Maximized], body.Atoms);
        Assert.Equal([0u, 1u, 2u, 3u], body.Cases.Select(c => c.Mask));
        string FromOf(EffectCaseDecl c) => Kir1Listing.Of(c.Start.Code).Split('\n')[2];
        Assert.Equal(["  r0 = const.f64 0", "  r0 = const.f64 0.5", "  r0 = const.f64 0", "  r0 = const.f64 0.75"], body.Cases.Select(FromOf));
        // Each record: one run that finds the first fact, two that find the second, then four; twice.
        Assert.Equal(2 * (1 + 2 + 4), runs);
    }

    [Fact]
    public void ABuildThatGivesAnotherEffectWhenItRunsAgainIsRefused()
    {
        int calls = 0;
        var refused = Refused(e => Fading(e, calls++ * 0.25));
        Assert.Contains("gives another effect when it runs again", refused.Message);
        Assert.StartsWith("Lambda", refused.Message);
    }

    [Fact]
    public void ABuildThatThrowsOrGivesNothingIsNamed()
    {
        var threw = Refused(_ => throw new InvalidOperationException("no luck"));
        Assert.Equal("Lambda's Build threw: no luck", threw.Message);
        Assert.IsType<InvalidOperationException>(threw.InnerException);
        Assert.Equal("Lambda's Build gave no effect", Refused(_ => null!).Message);
    }

    /// <summary>What the start program gives is known at the start: the values' ends may not read a frame's symbol or a driven value.</summary>
    [Fact]
    public void WhatKokeWmNeedsAtTheStartIsNotReadEveryFrame()
    {
        Assert.Contains("the start of its Alpha is read every frame", Refused(e =>
        {
            var alpha = new EffectValue(EffectProp.Opacity, e.Time, 1.0);
            return new EffectSpec { Values = { alpha } };
        }).Message);
        Assert.Contains("the velocity of its Scale is read every frame", Refused(e =>
        {
            var scale = new EffectValue(EffectProp.Scale, 0.5, 1.0) { Velocity = e.Drag.X };
            return new EffectSpec { Values = { scale } };
        }).Message);
    }

    [Fact]
    public void TheLookReadsOnlyTheValuesItsSpecLists()
    {
        Assert.Contains("reads a driven value (its Alpha) that its Values do not list", Refused(e =>
        {
            var alpha = new EffectValue(EffectProp.Opacity, 0.0, 1.0);
            return new EffectSpec { Opacity = alpha.Current };
        }).Message);
    }

    /// <summary>
    /// The split (m7-plan 4.4): what the frame needs of the start symbols is given by the start
    /// program as start outputs, after the values' ends; the frame program reads them, the driven
    /// values and the frame's symbols, and computes what changes every frame.
    /// </summary>
    [Fact]
    public void TheStartSymbolsTheFrameNeedsBecomeStartOutputs()
    {
        var body = Record(e =>
        {
            var x = new EffectValue(EffectProp.User(1, EffectPrecision.Px), 0.0, e.Rest.Width);
            return new EffectSpec
            {
                Values = { x },
                Drawn = e.Rest.Moved(new SymVec2(x.Current, e.Time)),
            };
        });
        var only = Assert.Single(body.Cases);
        Assert.Equal(
            [new IrInput.Start(EffectSymbolCode.RestLeft), new IrInput.Start(EffectSymbolCode.RestTop), new IrInput.Start(EffectSymbolCode.RestRight), new IrInput.Start(EffectSymbolCode.RestBottom)],
            only.Start.Inputs);
        Assert.Equal(new EffectValueDecl(EffectProp.User(1, EffectPrecision.Px), 0, 1, null, new EffectMotionDecl.Animation(Spring.Smooth)), Assert.Single(only.Values));
        Assert.Equal(
            """
            slots 5: f64 f64 f64 f64 f64; inputs 4
            entry start: 12 instructions
              r0 = const.f64 0
              r1 = input 0
              r2 = input 1
              r3 = input 2
              r4 = input 3
              r5 = sub.f64 r3 r1
              r6 = sub.f64 r4 r2
              store.f64 s0 <- r0
              store.f64 s1 <- r5
              store.f64 s2 <- r1
              store.f64 s3 <- r2
              store.f64 s4 <- r6

            """.ReplaceLineEndings("\n"),
            Kir1Listing.Of(only.Start.Code));
        Assert.Equal(
            [new IrInput.StartOutput(2), new IrInput.StartOutput(3), new IrInput.StartOutput(1), new IrInput.Driven(0), new IrInput.Frame(FrameSymbolCode.Time), new IrInput.StartOutput(4)],
            only.Frame.Inputs);
        Assert.Equal([EffectOutputField.DrawnLeft, EffectOutputField.DrawnTop, EffectOutputField.DrawnRight, EffectOutputField.DrawnBottom], only.Outputs);
    }

    [Fact]
    public void ACaseDrivesAtMost16ValuesEachOfItsOwnProp()
    {
        EffectSpec Values(EffectContext e, int n)
        {
            var spec = new EffectSpec();
            for (uint key = 1; key <= n; key++) spec.Values.Add(new EffectValue(EffectProp.User(key, EffectPrecision.Px), 0.0, 1.0));
            return spec;
        }
        Assert.Equal(16, Assert.Single(Record(e => Values(e, 16)).Cases).Values.Count);
        Assert.Contains("drives 17 values, more than 16", Refused(e => Values(e, 17)).Message);
        Assert.Contains("drives its Alpha twice", Refused(e => new EffectSpec
        {
            Values = { new EffectValue(EffectProp.Opacity, 0.0, 1.0), new EffectValue(EffectProp.Opacity, 1.0, 0.0) },
        }).Message);
        Assert.Contains("a default EffectProp", Refused(e => new EffectSpec { Values = { new EffectValue(default, 0.0, 1.0) } }).Message);
        Assert.Throws<ArgumentOutOfRangeException>(() => EffectProp.User(0, EffectPrecision.Px));
    }

    [Fact]
    public void AValueMovesIn1To32SegmentsOfAtMost5Seconds()
    {
        EffectSpec Steps(EffectContext e, int n, TimeSpan each)
        {
            var steps = Enumerable.Range(1, n).Select(i => new EffectSegment(i == n ? 1.0 : i / (double)n, each) { Delay = each }).ToArray();
            return new EffectSpec { Values = { new EffectValue(EffectProp.Opacity, 0.0, 1.0) { Motion = EffectMotion.Segments(steps) } } };
        }
        var five = TimeSpan.FromMilliseconds(5000);
        var value = Assert.Single(Assert.Single(Record(e => Steps(e, 32, five)).Cases).Values);
        var segments = Assert.IsType<EffectMotionDecl.Segments>(value.Motion);
        Assert.Equal(32, segments.Steps.Count);
        Assert.Equal(new EffectSegmentDecl(5000, 5000, value.To, null), segments.Steps[^1]);
        Assert.Contains("in 33 segments, not 1 to 32", Refused(e => Steps(e, 33, five)).Message);
        Assert.Contains("in 0 segments", Refused(e => Steps(e, 0, five)).Message);
        Assert.Contains("takes 5001 ms, not 0 to 5000", Refused(e => Steps(e, 2, TimeSpan.FromMilliseconds(5001))).Message);
        Assert.Contains("the last segment of its Alpha goes elsewhere than its end", Refused(e => new EffectSpec
        {
            Values = { new EffectValue(EffectProp.Opacity, 0.0, 1.0) { Motion = EffectMotion.Segments(new EffectSegment(0.5, five)) } },
        }).Message);
    }

    /// <summary>AU-C-6: a configuration path is at most 256 bytes of UTF-8, as kokeWM's MAX_NAME (m7-stage4-freeze 1.7).</summary>
    [Fact]
    public void AConfigurationPathIsAtMost256Bytes()
    {
        string Path(int bytes) => "effects." + new string('a', bytes - "effects.".Length);
        Assert.Single(Record(e => new EffectSpec { Opacity = Config.Number(Path(256)) }).Cases);
        Assert.NotNull(EffectMotion.FromConfig(Path(256)));
        Assert.NotNull(EffectMotion.FromConfig("animations.x" + new string('é', 122)));
        Assert.Contains("at most 256 bytes", Assert.Throws<ArgumentException>(() => EffectMotion.FromConfig(Path(257))).Message);
        Assert.Throws<ArgumentException>(() => EffectMotion.FromConfig("animations.x" + new string('é', 123)));
    }

    /// <summary>A program reads at most 64 inputs and is at most 64 KiB (the stage's announced caps, which kokeWM never lowers).</summary>
    [Fact]
    public void AProgramReadsAtMost64InputsAndIsAtMost64KiBAndItsCostFirst()
    {
        EffectSpec Reading(EffectContext e, int n)
        {
            Sym sum = 0.0;
            for (int i = 0; i < n; i++) sum = sum * Config.Number($"effects.path{i}");
            return new EffectSpec { Values = { new EffectValue(EffectProp.Opacity, sum, 1.0) } };
        }
        Assert.Equal(64, Assert.Single(Record(e => Reading(e, 64)).Cases).Start.Inputs.Count);
        Assert.Contains("start program reads 65 inputs, more than 64", Refused(e => Reading(e, 65)).Message);
        EffectSpec Long(EffectContext e, int n)
        {
            Sym x = e.Time;
            for (int i = 0; i < n; i++) x = x * 1.5 + e.Time;
            return new EffectSpec { Opacity = x };
        }
        // The cost binds first (J-5668): 64 KiB holds about 8,000 instructions, twice the 4,096
        // units of an effect's program even at one unit each.
        Assert.InRange(Assert.Single(Record(e => Long(e, 2040)).Cases).Frame.Code.Count, 32_000, 33_000);
        Assert.Contains("frame program costs 8003 units", Refused(e => Long(e, 4000)).Message);
        Assert.Contains("frame program is 65", Refused(e => Long(e, 4100)).Message);
    }

    /// <summary>A continuing effect binds a value of every case to the window's drag or resize (m7-plan 4.4's Interaction), alike in every case.</summary>
    [Fact]
    public void AContinuingEffectBindsItsValuesToTheWindowsDrag()
    {
        var tilt = Interaction.WindowDrag.VelocityX.Map(-2000, 2000, -0.12, 0.12).Rubber(-0.06, 0.06, 0.04);
        EffectSpec Tilting(EffectContext e, InteractionValue binding)
        {
            var angle = new EffectValue(EffectProp.User(1, EffectPrecision.Degrees), 0.0, 0.0) { Binding = binding };
            return new EffectSpec { Values = { angle }, Rotation = angle.Current };
        }
        var body = Record(e => Tilting(e, tilt), EffectKinds.Move);
        var bound = Assert.Single(body.Bindings);
        Assert.Equal(new EffectBindingDecl(EffectProp.User(1, EffectPrecision.Degrees), UiInteraction.WindowDrag, UiInputComponent.VelocityX,
            [new UiStage.Map(-2000, 2000, -0.12f, 0.12f), new UiStage.Rubber(-0.06f, 0.06f, 0.04f)]), bound);
        Assert.Contains("only a continuing effect", Refused(e => Tilting(e, tilt)).Message);
        Assert.Contains("binds its value 1 to Pointer", Refused(e => Tilting(e, Interaction.Pointer.X), EffectKinds.Move).Message);
        Assert.Contains("binds its values otherwise in another combination", Refused(e => Tilting(e, e.Maximized ? tilt : Interaction.WindowDrag.X), EffectKinds.Move).Message);
        Assert.Contains("binds 5 values, more than 4", Refused(e =>
        {
            var spec = new EffectSpec();
            for (uint key = 1; key <= 5; key++) spec.Values.Add(new EffectValue(EffectProp.User(key, EffectPrecision.Px), 0.0, 0.0) { Binding = Interaction.WindowResize.X });
            return spec;
        }, EffectKinds.Move).Message);
    }

    /// <summary>The SDK's caps are the ones the sample effect-limits steps over (koke-policy refuses one past each alike).</summary>
    [Fact]
    public void TheCapsAreTheOnesOfTheSampleEffectLimits()
    {
        var steps = System.Text.Json.JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", "effect-limits.json")))
            .RootElement.GetProperty("recipe").GetProperty("steps").EnumerateArray()
            .Select(step => step.EnumerateObject().Single()).ToList();
        int Inside(string cap) => steps.Where(s => s.Name == cap).Min(s => s.Value.GetInt32());
        Assert.Equal(
            (EffectRecorder.MaxProgramBytes, EffectRecorder.MaxProgramInputs, EffectRecorder.MaxValues, EffectRecorder.MaxSegments),
            (Inside("code_bytes"), Inside("inputs"), Inside("values"), Inside("segments")));
    }

    /// <summary>A frame of <paramref name="sines"/> nested sines of the time: an input, the sines, a store.</summary>
    static EffectSpec Sines(EffectContext e, int sines)
    {
        var value = e.Time;
        for (int i = 0; i < sines; i++) value = Sym.Sin(value);
        return new EffectSpec { Opacity = value };
    }

    /// <summary>
    /// The SDK weighs a program as koke-ir does (J-5668: the weights of crates/koke-ir/data/kir1-ops.txt,
    /// sin 56 units) and refuses one over kokeWM's cap of an effect's program (4,096 units) when it
    /// records, naming what the cost is spent on, instead of leaving it to kokeWM's refusal.
    /// </summary>
    [Fact]
    public void AnEffectOverTheWeightedCostIsRefusedWhenItRecords()
    {
        Assert.Equal(4096, EffectRecorder.MaxProgramCost);
        var frame = Record(e => Sines(e, 73)).Cases[0].Frame;
        Assert.Equal(1 + 73 * 56 + 1, IrCost.Of(frame.Code).Units);
        var refused = Refused(e => Sines(e, 74));
        Assert.Equal(
            "Lambda's frame program costs 4146 units, more than kokeWM's 4096 for an effect's program (each op weighs its worst time in adds: here 74 sin at 56 units each)",
            refused.Message);
    }

    /// <summary>The cap is the one kokeWM announces at version 4 (the sample welcome-declaration-limits), and the samples cost what koke-ir counted (round 1).</summary>
    [Fact]
    public void TheCostCapIsKokeWmsAndTheSamplesCostWhatKokeIrCounts()
    {
        var limits = System.Text.Json.JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", "welcome-declaration-limits.json")))
            .RootElement.GetProperty("expect")[0].GetProperty("declaration_limits");
        Assert.Equal(EffectRecorder.MaxProgramCost, limits.GetProperty("effect_cost").GetInt32());
        var costs = new WindowEffect[] { new Zoom(), new Fade(), new Zap(), new Squeezimize() }
            .SelectMany(effect => EffectDeclaration.Of(effect).Body.Cases)
            .Select(c => (IrCost.Of(c.Start.Code).Units, IrCost.Of(c.Frame.Code).Units));
        Assert.Equal([(35L, 40L), (44L, 13L), (38L, 53L), (40L, 13L), (40L, 14L)], costs);
    }

    [Fact]
    public void TheReachIs0To512AndTheKindsSome()
    {
        Assert.Contains("reach is 0 to 512", Assert.Throws<EffectException>(() => EffectDeclaration.Of(new Lambda(e => new()) { Reach = 513 })).Message);
        Assert.Contains("reach is 0 to 512", Assert.Throws<EffectException>(() => EffectDeclaration.Of(new Lambda(e => new()) { Reach = double.NaN })).Message);
        Assert.Equal(16f, EffectDeclaration.Of(new Lambda(e => new()) { Reach = 16 }).Body.Reach);
        Assert.Throws<ArgumentException>(() => new Lambda(0, e => new()));
        Assert.Equal([EffectKinds.Open, EffectKinds.Minimize, EffectKinds.Move], Record(e => new(), EffectKinds.Move | EffectKinds.Open | EffectKinds.Minimize).Kinds);
    }

    /// <summary>
    /// CX2-1: a look that takes a finite value over an untaken start value that is not finite. The
    /// recorder cuts the untaken value into a start output after the driven values' places, so the
    /// start program stores it; the driven values' places stay finite, and the frame program, run on
    /// the start's outputs, draws what the C# reference draws (the taken value), finite.
    /// </summary>
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void AnUntakenStartValueThatIsNotFiniteStaysOutOfTheDrivenPlacesAndTheLook(bool swapped)
    {
        var effect = new Untaken(swapped);
        var c = Assert.Single(EffectDeclaration.Of(effect).Body.Cases);
        var rest = new Dictionary<EffectSymbolCode, double>
        {
            [EffectSymbolCode.RestLeft] = 100, [EffectSymbolCode.RestTop] = 50,
            [EffectSymbolCode.RestRight] = 900, [EffectSymbolCode.RestBottom] = 650,
        };
        static double[] Slots(IReadOnlyList<byte> code) => new double[code[4] | code[5] << 8];
        var started = Slots(c.Start.Code);
        Simulations.Kir1State.Run(c.Start.Code, started, [.. c.Start.Inputs.Select(i => rest[((IrInput.Start)i).Symbol])]);
        uint driven = EffectGridTests.DrivenPlaces(c);
        Assert.All(started.Take((int)driven), x => Assert.True(double.IsFinite(x)));
        Assert.Contains(started.Skip((int)driven), x => !double.IsFinite(x));
        foreach (var value in (double[])[-0.25, 0, 0.5, 1, 2])
        {
            var drawn = Slots(c.Frame.Code);
            Simulations.Kir1State.Run(c.Frame.Code, drawn, [.. c.Frame.Inputs.Select(i => i switch
            {
                IrInput.Driven => value,
                IrInput.StartOutput o => started[o.Place],
                _ => throw new NotSupportedException($"{i}"),
            })]);
            var (_, outputs) = EffectReference.Evaluate(effect, [], 0, leaf => leaf switch
            {
                StartLeaf s => rest[s.Symbol],
                DrivenLeaf => value,
                _ => throw new NotSupportedException($"{leaf}"),
            });
            Assert.Equal(outputs.Select(BitConverter.DoubleToInt64Bits), drawn.Select(BitConverter.DoubleToInt64Bits));
            Assert.All(drawn, x => Assert.True(double.IsFinite(x)));
        }
    }
}
