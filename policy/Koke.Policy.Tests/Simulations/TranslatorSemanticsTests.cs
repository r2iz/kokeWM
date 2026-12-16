// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using System.Text;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// E0's done criterion on the translator's side (m7-plan 4.3, CX1-6): every case of koke-ir's
/// typed-op semantics (crates/koke-ir/testdata/kir1-semantics.txt) written as the C# a
/// simulation would write it, translated, and its program solved by the C# reference gives the
/// case's result, both on constants (locals of literals: the translator's and the SDK's folding)
/// and on run-time values (the state's slots, loaded); a case kokeWM refuses does not compile.
/// The constant table's own cases (const.*) have no C# form.
/// </summary>
public class TranslatorSemanticsTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    sealed record Case(int Line, string Op, string Type, (string Type, string Value)[] Operands, (string Type, string Value)? Result);

    static List<Case> Cases()
    {
        var cases = new List<Case>();
        int n = 0;
        foreach (var raw in File.ReadLines(Path.Combine(AppContext.BaseDirectory, "kir1", "kir1-semantics.txt")))
        {
            n++;
            var line = raw.Split('#')[0].Trim();
            if (line.Length == 0 || line.StartsWith("const.", StringComparison.Ordinal)) continue;
            int eq = line.IndexOf(" = ", StringComparison.Ordinal);
            var words = line[..eq].Split(' ');
            var result = line[(eq + 3)..];
            (string, string) Typed(string w) => (w[..w.IndexOf(':')], w[(w.IndexOf(':') + 1)..]);
            var opType = words[0].Split('.');
            cases.Add(new(n, opType[0], opType[1], [.. words[1..].Select(Typed)], result == "refused" ? null : Typed(result)));
        }
        return cases;
    }

    static string Literal((string Type, string Value) v) => v.Type switch
    {
        "f64" => v.Value switch
        {
            "nan" => "double.NaN",
            "inf" => "double.PositiveInfinity",
            "-inf" => "double.NegativeInfinity",
            var d => d.Contains('e') || d.Contains('.') ? d : d + ".0",
        },
        "bool" => v.Value == "1" ? "true" : "false",
        _ => v.Value == "-2147483648" ? "int.MinValue" : v.Value,
    };

    static string Field(string type, int nth) => (type switch { "f64" => "ABC", "i32" => "IJK", _ => "PQU" })[nth].ToString();

    // The case's expression over its operands' names (the i32 divisor always the literal).
    static string Expression(Case c, IReadOnlyList<string> x) => c.Op switch
    {
        "add" => $"{x[0]} + {x[1]}",
        "sub" => $"{x[0]} - {x[1]}",
        "mul" => $"{x[0]} * {x[1]}",
        "div" when c.Type == "i32" => $"{x[0]} / ({Literal(c.Operands[1])})",
        "rem" => $"{x[0]} % ({Literal(c.Operands[1])})",
        "div" => $"{x[0]} / {x[1]}",
        "neg" => $"-{x[0]}",
        "lt" => $"{x[0]} < {x[1]}",
        "le" => $"{x[0]} <= {x[1]}",
        "eq" => $"{x[0]} == {x[1]}",
        "ne" => $"{x[0]} != {x[1]}",
        "and" => $"{x[0]} & {x[1]}",
        "or" => $"{x[0]} | {x[1]}",
        "not" => $"!{x[0]}",
        "select" => $"{x[0]} ? {x[1]} : {x[2]}",
        "sqrt" => $"Math.Sqrt({x[0]})",
        "hypot" => $"SimulationMath.Hypot({x[0]}, {x[1]})",
        "abs" => $"Math.Abs({x[0]})",
        "min" => $"Math.Min({x[0]}, {x[1]})",
        "max" => $"Math.Max({x[0]}, {x[1]})",
        "floor" => $"Math.Floor({x[0]})",
        "sin" => $"Math.Sin({x[0]})",
        "cos" => $"Math.Cos({x[0]})",
        "exp" => $"Math.Exp({x[0]})",
        "tan" => $"Math.Tan({x[0]})",
        "atan2" => $"Math.Atan2({x[0]}, {x[1]})",
        "round_even" => $"Math.Round({x[0]})",
        "round_away" => $"Math.Round({x[0]}, MidpointRounding.AwayFromZero)",
        "rem_euclid" => $"SimulationMath.RemEuclid({x[0]}, {x[1]})",
        "clamp" => $"SimulationMath.Clamp({x[0]}, {x[1]}, {x[2]})",
        "i2f" => $"(double){x[0]}",
        _ => throw new FormatException(c.Op),
    };

    static string ResultField(string type) => type switch { "f64" => "R", "i32" => "RI", _ => "RB" };

    // Case N: init writes its operands into the state and the result on locals of literals into R*0;
    // step computes the result on the state's operands into R*.
    static string Simulation(Case c)
    {
        var counts = new Dictionary<string, int>();
        var fields = new List<string>();
        var locals = new List<string>();
        var init = new StringBuilder();
        for (int i = 0; i < c.Operands.Length; i++)
        {
            var (type, _) = c.Operands[i];
            int nth = counts.GetValueOrDefault(type);
            counts[type] = nth + 1;
            string field = Field(type, nth);
            fields.Add($"s.{field}");
            string cs = type switch { "f64" => "double", "i32" => "int", _ => "bool" };
            locals.Add($"l{i}");
            init.Append($"        {cs} l{i} = {Literal(c.Operands[i])};\n        s.{field} = l{i};\n");
        }
        string result = ResultField(c.Result?.Type ?? (c.Type == "bool" ? "bool" : c.Type));
        return $$"""
            public sealed class Case{{c.Line}} : WindowSimulation<CaseState>
            {
                protected override void Init(ref CaseState s, in SimulationInput i)
                {
            {{init}}        s.{{result}}0 = {{Expression(c, locals)}};
                }

                protected override void Step(ref CaseState s, in SimulationInput i) => s.{{result}} = {{Expression(c, fields)}};
            }

            """;
    }

    const string Header = """
        using System;
        using Koke.Policy.Sdk.Simulations;

        public struct CaseState
        {
            public double A, B, C, R, R0;
            public int I, J, K, RI, RI0;
            public bool P, Q, U, RB, RB0;
        }

        """;

    /// <summary>The runtime value of a result: an f64 by its bits (any NaN for nan), an i32, a bool.</summary>
    static void AssertResult(Case c, string path, double actual)
    {
        var (type, value) = c.Result!.Value;
        string where = $"line {c.Line} ({c.Op}.{c.Type}) on {path}";
        if (type == "f64" && value == "nan")
        {
            Assert.True(double.IsNaN(actual), $"{where}: {actual:R}, not NaN");
            return;
        }
        double expected = type switch
        {
            "f64" => value switch { "inf" => double.PositiveInfinity, "-inf" => double.NegativeInfinity, _ => double.Parse(value, CultureInfo.InvariantCulture) },
            _ => double.Parse(value, CultureInfo.InvariantCulture),
        };
        Assert.True(BitConverter.DoubleToInt64Bits(expected) == BitConverter.DoubleToInt64Bits(actual), $"{where}: {actual:R}, not {expected:R}");
    }

    [Fact]
    public async Task EveryCaseHoldsOnConstantsAndOnRunTimeValues()
    {
        var cases = Cases().Where(c => c.Result is not null).ToList();
        Assert.True(cases.Count > 190);
        var translated = await Translated.CompileAsync(shared, Header + string.Concat(cases.Select(Simulation)));
        var input = new SimulationInput { Dt = 1.0 / 240, Scale = 1 };
        foreach (var c in cases)
        {
            var sim = translated.Of($"Case{c.Line}");
            var slots = sim.NewSlots();
            sim.RunProgram("init", slots, input);
            sim.RunProgram("step", slots, input);
            string field = ResultField(c.Result!.Value.Type);
            AssertResult(c, "constants", slots[sim.Programs.SlotNames.ToList().IndexOf(field + "0")]);
            AssertResult(c, "run-time values", slots[sim.Programs.SlotNames.ToList().IndexOf(field)]);
        }
    }

    public static TheoryData<int> Refused() => [.. Cases().Where(c => c.Result is null).Select(c => c.Line)];

    [Theory]
    [MemberData(nameof(Refused))]
    public async Task ACaseKokeWmRefusesDoesNotCompile(int line)
    {
        var c = Cases().Single(x => x.Line == line);
        var (image, diagnostics) = await Translated.DiagnosticsAsync(shared, Header + Simulation(c with { Result = (c.Type, "0") }));
        Assert.Null(image);
        Assert.Contains(diagnostics, d => d.Contains(": error KOKE7099: ") || d.Contains(": error CS0020: "));
    }

    /// <summary>
    /// CX3-5: the built-ins, the SDK's operators and its layouts are the referenced assemblies'
    /// types, not whatever bears their names: a source's own System.Math (C# calls it, warning
    /// CS0436) and its own Koke.Policy.Sdk.Simulations.Vec2 are the compilation's types, inlined
    /// and laid out by their fields, and compute what the C# computes.
    /// </summary>
    [Fact]
    public async Task ASourcesOwnMathAndVec2AreItsOwnTypes()
    {
        const string source = """
            namespace System
            {
                public static class Math
                {
                    public static double Sqrt(double x) => x * 2;
                }
            }

            namespace Koke.Policy.Sdk.Simulations
            {
                public struct Vec2
                {
                    public double Y, X, Z;

                    public static Vec2 operator +(Vec2 a, Vec2 b)
                    {
                        Vec2 r = default;
                        r.X = a.X - b.X;
                        r.Y = a.Y * b.Y;
                        r.Z = 3;
                        return r;
                    }
                }
            }

            namespace Shadowed
            {
                using Koke.Policy.Sdk.Simulations;

                public struct State
                {
                    public double Root;
                    public Vec2 P, Q;
                }

                public sealed class Mine : WindowSimulation<State>
                {
                    protected override void Step(ref State s, in SimulationInput i)
                    {
                        s.Root = System.Math.Sqrt(i.Dt);
                        s.Q.X = i.Scale;
                        s.Q.Y = 2;
                        s.P = s.P + s.Q;
                    }
                }
            }
            """;
        var sim = (await Translated.CompileAsync(shared, source)).Of("Shadowed.Mine");
        Assert.Equal(["Root", "P.Y", "P.X", "P.Z", "Q.Y", "Q.X", "Q.Z"], sim.Programs.SlotNames);
        AssertSameAsCSharp(sim, "step", 3);
    }

    /// <summary>
    /// CX3-7: the step the translator takes is the one WindowSimulation.Run calls, the override of
    /// the SDK's own virtual slot: not an override of a `new virtual` Step that hides it, nor of
    /// another overload with two parameters.
    /// </summary>
    [Theory]
    [InlineData("Hidden")]
    [InlineData("Overloaded")]
    public async Task TheEntryIsTheOverrideOfTheSdksSlot(string name)
    {
        const string source = """
            using Koke.Policy.Sdk.Simulations;

            public struct EntryState
            {
                public double A;
            }

            public abstract class Shadow : WindowSimulation<EntryState>
            {
                protected new virtual void Step(ref EntryState s, in SimulationInput i)
                {
                }
            }

            public sealed class Hidden : Shadow
            {
                protected override void Step(ref EntryState s, in SimulationInput i)
                {
                    s.A = 7;
                }
            }

            public abstract class Overloads : WindowSimulation<EntryState>
            {
                protected virtual void Step(ref EntryState s, double k)
                {
                }
            }

            public sealed class Overloaded : Overloads
            {
                protected override void Step(ref EntryState s, double k)
                {
                    s.A = 5;
                }

                protected override void Step(ref EntryState s, in SimulationInput i)
                {
                    s.A = 3;
                }
            }
            """;
        AssertSameAsCSharp((await Translated.CompileAsync(shared, source)).Of(name), "step", 2);
    }

    // Runs `entry` `times` in C# and as its program from the same state, comparing every slot's bits after each.
    static void AssertSameAsCSharp(Translated.Simulation sim, string entry, int times)
    {
        var slots = sim.NewSlots();
        for (int n = 0; n < times; n++)
        {
            var input = new SimulationInput { Dt = 0.25 + n, Scale = 1.5 + n };
            sim.RunNative(entry, input);
            sim.RunProgram(entry, slots, input);
            var native = sim.NativeSlots();
            for (int i = 0; i < slots.Length; i++)
            {
                if (BitConverter.DoubleToInt64Bits(native[i]) != BitConverter.DoubleToInt64Bits(slots[i]))
                    Assert.Fail($"{entry} #{n}: {sim.Programs.SlotNames[i]} is {native[i]:R} in C#, {slots[i]:R} translated");
            }
        }
    }
}
