// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// What the translator gives computes what the C# computes (m7-plan 4.3, 7 L1): each correct
/// sample's entries run as C# and as their translated programs (by the C# reference semantics)
/// through one scenario, and every slot is the same, bit for bit, after every entry. (hypot is
/// SimulationMath.Hypot on both sides, koke-ir's algorithm: kokeWM gives the same bits.)
/// </summary>
public class TranslatorEquivalenceTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    public static readonly IReadOnlyDictionary<string, double> Config = new Dictionary<string, double> { ["effects.wobbly.spring_k"] = 8 };

    /// <summary>
    /// P0-1's scenario: rest 800×600 at (100, 100); init; a step and a grab at (500, 120); 240
    /// steps each with a drag 3 px to the right; a step and a release; 120 steps; a scale change,
    /// a resize, a jump.
    /// </summary>
    public static IEnumerable<(string Entry, SimulationInput Input)> Scenario(double scale, int drags = 240, int settle = 120)
    {
        var rest = new Edges(100, 100, 900, 700);
        SimulationInput At(Edges r, Vec2 anchor, Vec2 pointer, Vec2 velocity, double s) => new()
        {
            Rest = r, Anchor = anchor, Pointer = pointer, PointerVelocity = velocity, Dt = 1.0 / 240, Scale = s, ConfigValues = Config,
        };
        var grab = new Vec2(500, 120);
        yield return ("init", At(rest, default, default, default, scale));
        yield return ("step", At(rest, grab, grab, default, scale));
        yield return ("grab", At(rest, grab, grab, default, scale));
        for (int t = 1; t <= drags; t++)
        {
            var pointer = new Vec2(500 + 3 * t, 120);
            var moved = new Edges(100 + 3 * t, 100, 900 + 3 * t, 700);
            yield return ("step", At(moved, grab, pointer, new Vec2(720, 0), scale));
            yield return ("drag", At(moved, grab, pointer, new Vec2(720, 0), scale));
        }
        var end = new Edges(100 + 3 * drags, 100, 900 + 3 * drags, 700);
        var last = new Vec2(500 + 3 * drags, 120);
        yield return ("step", At(end, grab, last, new Vec2(720, 0), scale));
        yield return ("release", At(end, grab, last, new Vec2(720, -40), scale));
        for (int t = 0; t < settle; t++) yield return ("step", At(end, grab, last, default, scale));
        yield return ("scale", At(end, grab, default, default, scale * 1.5));
        yield return ("resize", At(new Edges(end.Left, 100, end.Left + 600, 500), grab, default, default, scale * 1.5));
        yield return ("jump", At(new Edges(10, 20, 610, 420), grab, default, default, scale * 1.5));
        yield return ("step", At(new Edges(10, 20, 610, 420), grab, default, default, scale * 1.5));
    }

    [Theory]
    [InlineData("Jelly4", 1.0)]
    [InlineData("Jelly4", 2.0)]
    [InlineData("Jelly8", 1.0)]
    [InlineData("Features", 1.0)]
    [InlineData("Features", 2.0)]
    public async Task TheProgramsComputeWhatTheCSharpComputes(string sample, double scale)
    {
        var translated = await Translated.CompileAsync(shared, Samples.Text($"Simulations/{sample}"));
        var sim = translated.Of($"Samples.{sample}");
        var slots = sim.NewSlots();
        int n = 0;
        foreach (var (entry, input) in Scenario(scale))
        {
            if (entry == "jump" && !sim.Programs.Entries.ContainsKey("jump"))
            {
                sim.RunNative("init", input);
                sim.RunProgram("init", slots, input, Config);
            }
            else
            {
                sim.RunNative(entry, input);
                sim.RunProgram(entry, slots, input, Config);
            }
            var native = sim.NativeSlots();
            for (int i = 0; i < slots.Length; i++)
            {
                if (BitConverter.DoubleToInt64Bits(native[i]) != BitConverter.DoubleToInt64Bits(slots[i]))
                    Assert.Fail($"{sample} after {entry} #{n}: {sim.Programs.SlotNames[i]} is {native[i]:R} in C#, {slots[i]:R} translated");
            }
            n++;
        }
        Assert.True(n > 600);
    }
}
