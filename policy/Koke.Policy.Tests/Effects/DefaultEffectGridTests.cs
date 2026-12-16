// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using System.Runtime.CompilerServices;
using System.Text;
using Koke.Policy.Defaults;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// The default package's golden (J-6301, after J-6226): the six effects of
/// <c>Koke.Policy.Defaults</c> (the wire fixture effects-default's programs) as the SDK records
/// them, and the C# reference evaluation of their Build methods on a grid of inputs, are koke-ir's
/// data file <c>crates/koke-ir/testdata/effects-default-grid.txt</c>, which koke-ir solves bit for
/// bit (<c>tests/effects_default.rs</c>). The form is <see cref="EffectGridTests"/>'s; its points are
/// fewer, since the default effects drive four to six values: every value at each grid value, and
/// each value alone at each grid value with the others halfway. KOKE_REGEN=1 writes it.
/// </summary>
public class DefaultEffectGridTests
{
    static Dictionary<EffectSymbolCode, double> Scenario(double[] rest, double[] output, double[] target, double[] old, double zoomFrom, double showing, double dx, double dy) => new()
    {
        [EffectSymbolCode.RestLeft] = rest[0],
        [EffectSymbolCode.RestTop] = rest[1],
        [EffectSymbolCode.RestRight] = rest[2],
        [EffectSymbolCode.RestBottom] = rest[3],
        [EffectSymbolCode.OutputLeft] = output[0],
        [EffectSymbolCode.OutputTop] = output[1],
        [EffectSymbolCode.OutputRight] = output[2],
        [EffectSymbolCode.OutputBottom] = output[3],
        [EffectSymbolCode.OriginX] = (rest[0] + rest[2]) / 2,
        [EffectSymbolCode.OriginY] = (rest[1] + rest[3]) / 2,
        [EffectSymbolCode.OriginVelocityX] = 0,
        [EffectSymbolCode.OriginVelocityY] = 0,
        [EffectSymbolCode.PointerX] = (rest[0] + rest[2]) / 2,
        [EffectSymbolCode.PointerY] = (rest[1] + rest[3]) / 2,
        [EffectSymbolCode.TargetLeft] = target[0],
        [EffectSymbolCode.TargetTop] = target[1],
        [EffectSymbolCode.TargetRight] = target[2],
        [EffectSymbolCode.TargetBottom] = target[3],
        [EffectSymbolCode.SwitchDx] = dx,
        [EffectSymbolCode.SwitchDy] = dy,
        [EffectSymbolCode.Scale] = 1,
        [EffectSymbolCode.Showing] = showing,
        [EffectSymbolCode.Duration] = 0.3,
        [EffectSymbolCode.ZoomFrom] = zoomFrom,
        [EffectSymbolCode.SlideGap] = 20,
        [EffectSymbolCode.OldLeft] = old[0],
        [EffectSymbolCode.OldTop] = old[1],
        [EffectSymbolCode.OldRight] = old[2],
        [EffectSymbolCode.OldBottom] = old[3],
    };

    // A window on an output shown, one smaller than a zap's line hidden toward a taskbar, one
    // partly off the output switched across and down, and one exactly the line wide.
    static readonly Dictionary<EffectSymbolCode, double>[] Scenarios =
    [
        Scenario([100, 50, 900, 650], [0, 0, 1920, 1080], [860, 1040, 1060, 1080], [7, 13, 208, 162], 1.0 / 3, 1, 1940, 0),
        Scenario([12.25, 7.5, 13.5, 8], [0, 0, 1920, 1080], [0, 0, 1, 1], [33.25, 71.5, 674, 551.625], 0.5, 0, -1940, 0),
        Scenario([-300, 20, 1, 1080], [-1280, 0, 0, 800], [-10, -10, 10, 10], [-300, 20, 1, 1080], 0, 1, 0, 820),
        Scenario([0.5, -7.25, 2.5, 1.75], [0, 0, 1920, 1080], [1, 2, 3, 4], [0, 0, 1920, 1080], 2.5, 0, -3880, -1100),
    ];

    // Each driven value's grid values: its usual ends and between, and past them both ways.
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
        # The default package's golden (J-6301): the six effects of Koke.Policy.Defaults (zoom, zap,
        # squeezimize, fade, slide and crossfade, the programs of the wire fixture effects-default) as
        # the SDK's IrBuilder records them, and the C# reference evaluation of their Build methods
        # (every operation by KIR1's meaning, IrBuilder.Evaluating) on a grid of inputs: every driven
        # value at each grid value, then each alone at each grid value with the others at 0.5.
        # Koke.Policy.Tests' DefaultEffectGridTests writes it (KOKE_REGEN=1); koke-ir's
        # tests/effects_default.rs solves the programs against these values bit for bit. The lines
        # are effects-sdk-grid.txt's.
        #
        # A number is the shortest decimal that reads back exactly, or nan, inf or -inf.

        """;

    /// <summary>The file's text, made anew.</summary>
    static string Grid()
    {
        var text = new StringBuilder(Head.ReplaceLineEndings("\n"));
        foreach (var effect in DefaultEffects.All())
        {
            var body = EffectDeclaration.Of(effect).Body;
            text.Append($"effect {Name(effect)}\n");
            foreach (var c in body.Cases)
            {
                text.Append($"case {c.Mask}\n");
                text.Append($"start {Convert.ToHexStringLower([.. c.Start.Code])}\n");
                text.Append($"start-inputs {string.Join(" ", c.Start.Inputs.Select(Input))}\n");
                text.Append($"frame {Convert.ToHexStringLower([.. c.Frame.Code])}\n");
                text.Append($"frame-inputs {string.Join(" ", c.Frame.Inputs.Select(Input))}\n");
                text.Append($"cost {IrCost.Of(c.Start.Code).Units} {IrCost.Of(c.Frame.Code).Units}\n");
                foreach (var v in c.Values) text.Append($"value {Channel(v.Prop)} {v.From} {v.To}\n");
                text.Append($"driven-places {EffectGridTests.DrivenPlaces(c)}\n");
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

    // The effect's name in the file: its class's, less "Effect", in lower case.
    static string Name(WindowEffect effect) => effect.GetType().Name.Replace("Effect", "").ToLowerInvariant();

    // Every value at each grid value, then each value alone at each grid value, the others at 0.5.
    static IEnumerable<double[]> Points(int values)
    {
        foreach (var d in Driven) yield return Enumerable.Repeat(d, values).ToArray();
        for (int i = 0; i < values; i++)
        {
            foreach (var d in Driven)
            {
                var point = Enumerable.Repeat(0.5, values).ToArray();
                point[i] = d;
                yield return point;
            }
        }
    }

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    [Fact]
    public void TheGridIsTheReferenceEvaluationOfTheDefaultEffects()
    {
        string made = Grid();
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1")
            File.WriteAllText(Path.GetFullPath(Path.Combine(Here(), "..", "..", "..", "crates", "koke-ir", "testdata", "effects-default-grid.txt")), made);
        Assert.Equal(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "kir1", "effects-default-grid.txt")).ReplaceLineEndings("\n"), made);
    }
}
