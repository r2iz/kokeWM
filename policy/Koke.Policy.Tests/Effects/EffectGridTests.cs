// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using System.Runtime.CompilerServices;
using System.Text;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// The E0/E1 join (m7-plan 4.3): the sample effects' programs as the SDK records them, and the C#
/// reference evaluation of their Build methods on a grid of inputs, are koke-ir's data file
/// <c>crates/koke-ir/testdata/effects-sdk-grid.txt</c>, which koke-ir solves bit for bit
/// (<c>tests/effects_sdk.rs</c>) and kokewm-core holds to its fx look. KOKE_REGEN=1 writes it.
/// </summary>
public class EffectGridTests
{
    static readonly (string Name, Func<WindowEffect> Make)[] Samples =
        [("zoom", () => new Zoom()), ("fade", () => new Fade()), ("zap", () => new Zap()), ("squeezimize", () => new Squeezimize()),
         ("untaken", () => new Untaken(swapped: false)), ("untaken-swapped", () => new Untaken(swapped: true))];

    static Dictionary<EffectSymbolCode, double> Scenario(double left, double top, double right, double bottom, double zoomFrom, double showing, double[] target) => new()
    {
        [EffectSymbolCode.RestLeft] = left,
        [EffectSymbolCode.RestTop] = top,
        [EffectSymbolCode.RestRight] = right,
        [EffectSymbolCode.RestBottom] = bottom,
        [EffectSymbolCode.ZoomFrom] = zoomFrom,
        [EffectSymbolCode.Showing] = showing,
        [EffectSymbolCode.TargetLeft] = target[0],
        [EffectSymbolCode.TargetTop] = target[1],
        [EffectSymbolCode.TargetRight] = target[2],
        [EffectSymbolCode.TargetBottom] = target[3],
    };

    // A window on an output, one smaller than a zap's line (2 px) down, one partly off the
    // output's left, and one exactly the line wide; each edge's width is exact (right = left + width).
    static readonly Dictionary<EffectSymbolCode, double>[] Scenarios =
    [
        Scenario(100, 50, 900, 650, 1.0 / 3, 1, [860, 1040, 1060, 1080]),
        Scenario(12.25, 7.5, 13.5, 8, 0.5, 0, [0, 0, 1, 1]),
        Scenario(-300, 20, 1, 1080, 0, 1, [-10, -10, 10, 10]),
        Scenario(0.5, -7.25, 2.5, 1.75, 2.5, 0, [1, 2, 3, 4]),
    ];

    // Each driven value's values: its usual ends and between, and past them both ways (the looks clamp).
    static readonly double[] Driven = [-0.25, -0.0, 0.0, 0.125, 0.25, 1.0 / 3, 0.5, 0.75, 0.9999999999999999, 1.0, 1.5, 2.0];

    static string Number(double value) => value switch
    {
        double.NaN => "nan",
        double.PositiveInfinity => "inf",
        double.NegativeInfinity => "-inf",
        _ => value.ToString("R", CultureInfo.InvariantCulture),
    };

    static string Input(IrInput input) => input switch
    {
        IrInput.Start s => $"start:{s.Symbol}",
        IrInput.Driven d => $"driven:{d.Place}",
        IrInput.StartOutput o => $"start-output:{o.Place}",
        _ => throw new NotSupportedException($"the grid gives no {input}"),
    };

    static string Channel(EffectProp prop) => prop.Look != 0 ? prop.Look.ToString() : $"User{prop.Key}";

    const string Head = """
        # SPDX-License-Identifier: GPL-3.0-or-later
        # The E0/E1 join (m7-plan 4.3): the SDK's sample effects (Koke.Policy.Tests' SampleEffects.cs:
        # zoom, fade, zap and squeezimize, the programs of the wire fixture effects-sdk, and CX2-1's
        # untaken and untaken-swapped, whose looks choose a finite value over a start value that is
        # not) as its IrBuilder records them, and the C# reference evaluation of their Build methods (every
        # operation by KIR1's meaning, IrBuilder.Evaluating) on a grid of inputs. Koke.Policy.Tests'
        # EffectGridTests writes it (KOKE_REGEN=1); koke-ir's tests/effects_sdk.rs solves the programs
        # against these values bit for bit, and kokewm-core's fx join test against kokeWM's look.
        #
        #   effect <name>
        #   case <mask>                       a combination of the facts its Build reads
        #   start <hex>                       the start program (KIR1)
        #   start-inputs <input>...           what it reads, in order: start:<symbol>
        #   frame <hex>                       the frame program
        #   frame-inputs <input>...           driven:<value>, start-output:<slot>
        #   cost <start> <frame>              the SDK's weighted cost of each (koke-ir's weights)
        #   value <channel> <from> <to>       each driven value in order: the start slots of its ends
        #   driven-places <n>                 the driven values' places (ends, velocities, segments'
        #                                     targets) are the start slots below n; the frame's start
        #                                     values come after them
        #   outputs <field>...                the frame's outputs, in order
        #   scenario <symbol>=<number>...     the start symbols' values
        #   ends <number>...                  the reference's from and to of each value
        #   point <number>... = <number>...   the driven values and the reference's outputs
        #
        # A number is the shortest decimal that reads back exactly, or nan, inf or -inf.

        """;

    /// <summary>The file's text, made anew.</summary>
    static string Grid()
    {
        var text = new StringBuilder(Head.ReplaceLineEndings("\n"));
        foreach (var (name, make) in Samples)
        {
            var effect = make();
            var body = EffectDeclaration.Of(effect).Body;
            text.Append($"effect {name}\n");
            foreach (var c in body.Cases)
            {
                text.Append($"case {c.Mask}\n");
                text.Append($"start {Convert.ToHexStringLower([.. c.Start.Code])}\n");
                text.Append($"start-inputs {string.Join(" ", c.Start.Inputs.Select(Input))}\n");
                text.Append($"frame {Convert.ToHexStringLower([.. c.Frame.Code])}\n");
                text.Append($"frame-inputs {string.Join(" ", c.Frame.Inputs.Select(Input))}\n");
                text.Append($"cost {IrCost.Of(c.Start.Code).Units} {IrCost.Of(c.Frame.Code).Units}\n");
                foreach (var v in c.Values) text.Append($"value {Channel(v.Prop)} {v.From} {v.To}\n");
                text.Append($"driven-places {DrivenPlaces(c)}\n");
                text.Append($"outputs {string.Join(" ", c.Outputs)}\n");
                var props = c.Values.Select(v => (v.Prop.Look, v.Prop.Key)).ToList();
                var read = c.Start.Inputs.Cast<IrInput.Start>().Select(s => s.Symbol).ToList();
                foreach (var scenario in Scenarios)
                {
                    text.Append($"scenario {string.Join(" ", read.Select(s => $"{s}={Number(scenario[s])}"))}\n");
                    bool ends = false;
                    foreach (var driven in Points(props.Count))
                    {
                        var (from, outputs) = EffectReference.Evaluate(effect, body.Atoms, c.Mask, leaf => leaf switch
                        {
                            StartLeaf s => scenario[s.Symbol],
                            DrivenLeaf d => driven[props.IndexOf((d.Value.Prop.Look, d.Value.Prop.Key))],
                            _ => throw new NotSupportedException($"the grid gives no {leaf}"),
                        });
                        if (!ends)
                        {
                            text.Append($"ends {string.Join(" ", from.Select(Number))}\n");
                            ends = true;
                        }
                        text.Append($"point {string.Join(" ", driven.Select(Number))} = {string.Join(" ", outputs.Select(Number))}\n");
                    }
                }
            }
        }
        return text.ToString();
    }

    /// <summary>How many start slots the driven values' places take: they come first (J-5650), the frame's start values after.</summary>
    internal static uint DrivenPlaces(EffectCaseDecl c) => c.Values
        .SelectMany(v => new[] { v.From, v.To }
            .Concat(v.Velocity is { } velocity ? [velocity] : [])
            .Concat(v.Motion is EffectMotionDecl.Segments s ? s.Steps.Select(step => step.To) : []))
        .Select(place => place + 1)
        .DefaultIfEmpty(0u)
        .Max();

    // Every combination of the driven values' grid values, the first value slowest.
    static IEnumerable<double[]> Points(int values)
    {
        int count = (int)Math.Pow(Driven.Length, values);
        for (int n = 0; n < count; n++)
        {
            var point = new double[values];
            for (int i = values - 1, rest = n; i >= 0; i--, rest /= Driven.Length) point[i] = Driven[rest % Driven.Length];
            yield return point;
        }
    }

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    [Fact]
    public void TheGridIsTheReferenceEvaluationOfTheSampleEffects()
    {
        string made = Grid();
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1")
            File.WriteAllText(Path.GetFullPath(Path.Combine(Here(), "..", "..", "..", "crates", "koke-ir", "testdata", "effects-sdk-grid.txt")), made);
        Assert.Equal(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "kir1", "effects-sdk-grid.txt")).ReplaceLineEndings("\n"), made);
    }

    /// <summary>The reference evaluation is Build on values: a zoom halfway at scale 0.5 draws the window's middle half, at alpha 0.25.</summary>
    [Fact]
    public void TheReferenceEvaluatesBuildOnValues()
    {
        var rest = Scenario(0, 0, 100, 40, 0.5, 1, [0, 0, 0, 0]);
        var (ends, outputs) = EffectReference.Evaluate(new Zoom(), [], 0, leaf => leaf switch
        {
            StartLeaf s => rest[s.Symbol],
            DrivenLeaf d => d.Value.Prop.Look == EffectLookChannel.Scale ? 0.5 : 0.25,
            _ => throw new NotSupportedException(),
        });
        Assert.Equal([0.5, 1.0, 0.0, 1.0], ends);
        Assert.Equal([25.0, 10.0, 75.0, 30.0, 0.25], outputs);
    }
}
