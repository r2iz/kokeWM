// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using System.Runtime.CompilerServices;
using System.Text;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// The translator's KIR1 for koke-ir (m7-plan 4.3, S2): the wobbly-like 4×4 sample (Jelly4)
/// translated, its programs and P0-1's scenario (shortened) with the C# entries' state after each
/// entry, as <c>crates/koke-ir/testdata/simulation-sdk.txt</c>, which koke-ir reads, checks
/// against an interface of the freeze table 1.3 and solves (<c>tests/simulation_sdk.rs</c>).
/// KOKE_REGEN=1 writes it.
/// </summary>
public class SimulationGoldenTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    static readonly string[] Symbols =
    [
        "rest_left", "rest_top", "rest_right", "rest_bottom", "anchor_x", "anchor_y", "pointer_x", "pointer_y",
        "pointer_velocity_x", "pointer_velocity_y", "dt", "scale",
    ];

    static string Number(double value) => value switch
    {
        double.NaN => "nan",
        double.PositiveInfinity => "inf",
        double.NegativeInfinity => "-inf",
        _ => value.ToString("R", CultureInfo.InvariantCulture),
    };

    static string Input(IrInput input) => input switch
    {
        IrInput.Simulation s => Symbols[(int)s.Symbol - 1],
        IrInput.Config c => "config:" + c.Path,
        _ => throw new ArgumentOutOfRangeException(nameof(input)),
    };

    async Task<string> Golden()
    {
        var translated = await Translated.CompileAsync(shared, Samples.Text("Simulations/Jelly4"));
        var sim = translated.Of("Samples.Jelly4");
        var text = new StringBuilder();
        text.Append("""
            # SPDX-License-Identifier: GPL-3.0-or-later
            # The translator's KIR1 (m7-plan 4.3, S2): the wobbly-like 4x4 sample of its tests
            # (Koke.Policy.Tests' Samples/Simulations/Jelly4.cs) translated by Koke.Policy.Translate and
            # replayed by the SDK, and P0-1's scenario with the C# entries' state after each entry.
            # Koke.Policy.Tests' SimulationGoldenTests writes it (KOKE_REGEN=1); koke-ir's
            # tests/simulation_sdk.rs checks the programs against an interface of the freeze table 1.3
            # (SimulationBody: f64 slots, then i32; SimulationSymbol and config inputs) and solves the
            # scenario against these states.
            #
            #   slot <type> <name>             the state's slots, in order
            #   program <entry> <hex>          an entry's program (KIR1, one entry)
            #   inputs <entry> <input>...      what it reads, in order: a SimulationSymbol's name or config:<path>
            #   config <path> <number>         a config value
            #   run <entry> <number> x 12      an entry run with the symbols' values (rest_left ... scale)
            #   state <number>...              the C# state's slots after it (i32 slots as their numbers)
            #
            # A number is the shortest decimal that reads back exactly. Jelly4's grab takes
            # SimulationMath.Hypot, koke-ir's own hypot: the states are bit for bit.

            """.ReplaceLineEndings("\n"));
        var programs = sim.Programs;
        for (int i = 0; i < programs.SlotNames.Count; i++)
            text.Append($"slot {(i < programs.F64Slots ? "f64" : "i32")} {programs.SlotNames[i]}\n");
        foreach (var (entry, program) in programs.Entries)
        {
            text.Append($"program {entry} {Convert.ToHexStringLower([.. program.Code])}\n");
            text.Append($"inputs {entry}{string.Concat(program.Inputs.Select(i => " " + Input(i)))}\n");
        }
        foreach (var (path, value) in TranslatorEquivalenceTests.Config.OrderBy(c => c.Key, StringComparer.Ordinal))
            text.Append($"config {path} {Number(value)}\n");
        foreach (var (entry, input) in TranslatorEquivalenceTests.Scenario(1.0, drags: 60, settle: 60))
        {
            var run = entry == "jump" && !programs.Entries.ContainsKey("jump") ? "init" : entry;
            if (!programs.Entries.ContainsKey(run)) continue;
            sim.RunNative(run, input);
            double[] symbols =
            [
                input.Rest.Left, input.Rest.Top, input.Rest.Right, input.Rest.Bottom, input.Anchor.X, input.Anchor.Y,
                input.Pointer.X, input.Pointer.Y, input.PointerVelocity.X, input.PointerVelocity.Y, input.Dt, input.Scale,
            ];
            text.Append($"run {run}{string.Concat(symbols.Select(v => " " + Number(v)))}\n");
            text.Append($"state{string.Concat(sim.NativeSlots().Select(v => " " + Number(v)))}\n");
        }
        return text.ToString();
    }

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    [Fact]
    public async Task TheGoldenIsTheTranslatedSampleAndItsCSharpStates()
    {
        string made = await Golden();
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1")
            File.WriteAllText(Path.GetFullPath(Path.Combine(Here(), "..", "..", "..", "crates", "koke-ir", "testdata", "simulation-sdk.txt")), made);
        Assert.Equal(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "kir1", "simulation-sdk.txt")).ReplaceLineEndings("\n"), made);
    }
}
