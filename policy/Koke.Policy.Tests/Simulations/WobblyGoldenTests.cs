// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using System.Runtime.InteropServices;
using Koke.Policy.Defaults;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// The default package's Wobbly held to koke_anim's (m7-plan 4.5, chapter 7's "S: wobbly" row):
/// run as plain C#, as kokeWM runs a declared simulation (its entries on the 1/240 s grid, then
/// koke_anim's rest rule), it makes the trajectories of koke-anim's golden
/// (<c>crates/koke-anim/testdata/wobbly-golden.txt</c>: N2's eight scenarios, scales n/120 and
/// config.toml's <c>[effects.wobbly]</c> values) bit for bit; and its translated programs (KIR1,
/// as kokeWM gets them) leave the state the C# leaves after every entry, bit for bit (S2's
/// guarantee, on the eight scenarios).
/// </summary>
public class WobblyGoldenTests
{
    [DllImport("libm.so.6", EntryPoint = "hypot")]
    static extern double GlibcHypot(double x, double y);

    sealed record Happening(int Point, string Kind, double[] Args);

    sealed record Scenario(string Name, Edges Rest, Vec2 Grab, List<Happening> Events);

    sealed record GoldenRun(string Scenario, int N, double Friction, double SpringK, int Points, int? Settled, ulong Fnv, Dictionary<int, ulong[]> Checks);

    static double Num(string text) => double.Parse(text, NumberStyles.Float, CultureInfo.InvariantCulture);

    static (Dictionary<string, Scenario> Scenarios, List<GoldenRun> Runs) Golden()
    {
        var scenarios = new Dictionary<string, Scenario>();
        var runs = new List<GoldenRun>();
        foreach (var line in File.ReadLines(Path.Combine(AppContext.BaseDirectory, "anim", "wobbly-golden.txt")))
        {
            if (line.StartsWith('#') || line.Length == 0) continue;
            var f = line.Split(' ');
            switch (f[0])
            {
                case "scenario":
                    scenarios[f[1]] = new(f[1], new Edges(Num(f[3]), Num(f[4]), Num(f[5]), Num(f[6])), new Vec2(Num(f[8]), Num(f[9])), []);
                    break;
                case "event":
                    scenarios.Values.Last().Events.Add(new(int.Parse(f[1], CultureInfo.InvariantCulture), f[2], [.. f.Skip(3).Select(Num)]));
                    break;
                case "run":
                    runs.Add(new(f[1], int.Parse(f[2], CultureInfo.InvariantCulture), Num(f[3]), Num(f[4]), int.Parse(f[6], CultureInfo.InvariantCulture),
                        f[8] == "-" ? null : int.Parse(f[8], CultureInfo.InvariantCulture), ulong.Parse(f[10], NumberStyles.HexNumber, CultureInfo.InvariantCulture), []));
                    break;
                case "check":
                    runs[^1].Checks[int.Parse(f[1], CultureInfo.InvariantCulture)] = [.. f.Skip(2).Select(h => ulong.Parse(h, NumberStyles.HexNumber, CultureInfo.InvariantCulture))];
                    break;
                default:
                    throw new InvalidDataException($"no line of the golden: {line}");
            }
        }
        return (scenarios, runs);
    }

    /// <summary>A simulation as kokeWM holds it: its entries run on its state, and its mesh read and put at rest.</summary>
    interface ISimulated
    {
        void Run(string entry, in SimulationInput input);

        /// <summary>x0 y0 x1 y1 ...</summary>
        double[] Positions();

        double[] Velocities();

        /// <summary>The mesh at <paramref name="places"/> with no velocity, the rest of the state kept.</summary>
        void Rest(double[] places);
    }

    /// <summary>The Wobbly's C#.</summary>
    sealed class Native : ISimulated
    {
        readonly Wobbly _wobbly = new();
        public WobblyState State;

        public void Run(string entry, in SimulationInput input) => _wobbly.Run(entry, ref State, in input);

        public double[] Positions() => [.. Enumerable.Range(0, 16).SelectMany(n => new[] { State.Position[n].X, State.Position[n].Y })];

        public double[] Velocities() => [.. Enumerable.Range(0, 16).SelectMany(n => new[] { State.Velocity[n].X, State.Velocity[n].Y })];

        public void Rest(double[] places)
        {
            for (int n = 0; n < 16; n++)
            {
                State.Position[n] = new Vec2(places[2 * n], places[2 * n + 1]);
                State.Velocity[n] = Vec2.Zero;
            }
        }
    }

    /// <summary>The Wobbly's translated programs, as kokeWM gets them, on slots by its declared mesh.</summary>
    sealed class Kir1 : ISimulated
    {
        public readonly SimulationDeclaration Declared = SimulationDeclaration.Of(new Wobbly());
        public readonly double[] Slots;
        readonly IReadOnlyDictionary<string, double> _config;

        public Kir1(IReadOnlyDictionary<string, double> config)
        {
            Slots = new double[Declared.F64Slots + Declared.I32Slots];
            _config = config;
        }

        public void Run(string entry, in SimulationInput input)
        {
            var program = Declared.Entries[entry];
            var i = input;
            Kir1State.Run(program.Code, Slots, [.. program.Inputs.Select(p => Translated.Value(p, i, _config))]);
        }

        public double[] Positions() => [.. Declared.Position.Select(s => Slots[s])];

        public double[] Velocities() => [.. Declared.Velocity.Select(s => Slots[s])];

        public void Rest(double[] places)
        {
            for (int n = 0; n < 32; n++)
            {
                Slots[Declared.Position[n]] = places[n];
                Slots[Declared.Velocity[n]] = 0;
            }
        }
    }

    // koke_anim's rest places: thirds of the rest rectangle (right − left, as its Rect's width).
    static double[] RestPlaces(Edges rest) =>
        [.. Enumerable.Range(0, 16).SelectMany(n => new[] { rest.Left + n % 4 * rest.Width / 3, rest.Top + n / 4 * rest.Height / 3 })];

    // koke_anim's rest rule: every point within 0.25 physical px of its place, at no more than 1
    // physical px/s (in Compiz's unit, px per 15 ms step), with glibc's hypot as Rust's f64::hypot.
    static bool Settled(ISimulated simulated, Edges rest, double scale)
    {
        double distance = 0.25 / scale;
        double speed = 1.0 / scale * 0.015;
        var (p, v, r) = (simulated.Positions(), simulated.Velocities(), RestPlaces(rest));
        for (int n = 0; n < 16; n++)
        {
            if (!(GlibcHypot(p[2 * n] - r[2 * n], p[2 * n + 1] - r[2 * n + 1]) <= distance && GlibcHypot(v[2 * n], v[2 * n + 1]) <= speed))
                return false;
        }
        return true;
    }

    sealed class Fnv
    {
        public ulong Value = 0xcbf2_9ce4_8422_2325;

        public void Feed(double x)
        {
            ulong bits = (ulong)BitConverter.DoubleToInt64Bits(x);
            for (int b = 0; b < 8; b++) Value = (Value ^ ((bits >> (8 * b)) & 0xff)) * 0x0000_0100_0000_01b3;
        }
    }

    static Dictionary<string, double> Config(double friction, double springK) => new()
    {
        ["effects.wobbly.friction"] = friction,
        ["effects.wobbly.spring_k"] = springK,
        ["effects.wobbly.enabled"] = 1,
    };

    /// <summary>
    /// Drives <paramref name="simulated"/> through <paramref name="s"/> as kokeWM drives a declared
    /// simulation: init on the rest rectangle, the grab, then each grid point's step, the rest rule
    /// and that point's events; <paramref name="each"/> sees every entry run. Its points, the point it
    /// settled at after the last event, and its FNV-1a of the positions, as the golden's run has them.
    /// </summary>
    static (int Points, int? Settled, ulong Fnv, Dictionary<int, double[]> At) Drive(
        ISimulated simulated, Scenario s, int n, double friction, double springK, int most, Action<string>? each = null)
    {
        var input = new SimulationInput { Rest = s.Rest, Dt = 1.0 / 240, Scale = n / 120.0, ConfigValues = Config(friction, springK) };
        void Run(string entry)
        {
            simulated.Run(entry, in input);
            each?.Invoke(entry);
        }
        Run("init");
        input.Anchor = s.Grab;
        input.Pointer = s.Grab;
        Run("grab");
        int last = s.Events[^1].Point;
        var fnv = new Fnv();
        var at = new Dictionary<int, double[]>();
        for (int k = 1; k <= most; k++)
        {
            Run("step");
            if (Settled(simulated, input.Rest, input.Scale)) simulated.Rest(RestPlaces(input.Rest));
            var positions = simulated.Positions();
            foreach (var x in positions) fnv.Feed(x);
            at[k] = positions;
            foreach (var e in s.Events.Where(e => e.Point == k))
            {
                switch (e.Kind)
                {
                    case "drag":
                    case "resize":
                        input.Rest = new Edges(e.Args[0], e.Args[1], e.Args[2], e.Args[3]);
                        Run(e.Kind);
                        break;
                    case "release":
                        Run("release");
                        break;
                    case "grab":
                        input.Anchor = new Vec2(e.Args[0], e.Args[1]);
                        input.Pointer = input.Anchor;
                        Run("grab");
                        break;
                    default:
                        throw new InvalidDataException(e.Kind);
                }
            }
            if (k > last && Settled(simulated, input.Rest, input.Scale)) return (k, k, fnv.Value, at);
        }
        return (most, null, fnv.Value, at);
    }

    /// <summary>The C# Wobbly is koke_anim's model bit for bit: every run of the golden, its positions at every grid point.</summary>
    [Fact]
    public void TheCSharpWobblyIsKokeAnimsWobblyBitForBit()
    {
        var (scenarios, runs) = Golden();
        Assert.Equal(8, scenarios.Count);
        Assert.Equal(8 * 7 * 3, runs.Count);
        foreach (var run in runs)
        {
            var where = $"{run.Scenario} at {run.N}/120, friction {run.Friction}, spring_k {run.SpringK}";
            var (points, settled, fnv, at) = Drive(new Native(), scenarios[run.Scenario], run.N, run.Friction, run.SpringK, run.Points);
            foreach (var (point, bits) in run.Checks)
                Assert.True(bits.SequenceEqual(at[point].Select(x => (ulong)BitConverter.DoubleToInt64Bits(x))), $"{where}: point {point}");
            Assert.Equal((run.Points, run.Settled), (points, settled));
            Assert.True(run.Fnv == fnv, $"{where}: its positions are not koke_anim's (FNV {fnv:x16}, not {run.Fnv:x16})");
        }
    }

    /// <summary>
    /// The translated programs leave the state the C# leaves after every entry of N2's eight
    /// scenarios (at 1.0 and at Wayfire's and one other config.toml's values), every slot bit for
    /// bit (S2's guarantee for the default package's simulation).
    /// </summary>
    [Fact]
    public void TheWobblysProgramsAreItsCSharpBitForBit()
    {
        var (scenarios, runs) = Golden();
        foreach (var (friction, springK) in new[] { (3.0, 8.0), (1.5, 12.0) })
        {
            foreach (var s in scenarios.Values)
            {
                var golden = runs.Single(r => r.Scenario == s.Name && r.N == 120 && r.Friction == friction);
                var kir1 = new Kir1(Config(friction, springK));
                var native = new Native();
                int anchor = kir1.Declared.SlotNames.ToList().IndexOf("Anchor");
                var lockstep = new LockStep(native, kir1);
                Drive(lockstep, s, 120, friction, springK, golden.Points, entry =>
                {
                    var expected = NativeSlots(kir1, native, anchor);
                    for (int slot = 0; slot < kir1.Slots.Length; slot++)
                    {
                        if (BitConverter.DoubleToInt64Bits(expected[slot]) != BitConverter.DoubleToInt64Bits(kir1.Slots[slot]))
                            Assert.Fail($"{s.Name} at {friction}/{springK}: after {entry}, slot {kir1.Declared.SlotNames[slot]} is {kir1.Slots[slot]:R}, the C#'s {expected[slot]:R}");
                    }
                });
            }
        }
    }

    // The native state in the declared slots' order.
    static double[] NativeSlots(Kir1 kir1, Native native, int anchor)
    {
        var slots = new double[kir1.Slots.Length];
        var (p, v) = (native.Positions(), native.Velocities());
        for (int n = 0; n < 32; n++)
        {
            slots[kir1.Declared.Position[n]] = p[n];
            slots[kir1.Declared.Velocity[n]] = v[n];
        }
        slots[anchor] = native.State.Anchor;
        return slots;
    }

    /// <summary>Both at once: the entries run on each, the C#'s state read (the rest rule judges by it) and put at rest in each.</summary>
    sealed class LockStep(Native native, Kir1 kir1) : ISimulated
    {
        public void Run(string entry, in SimulationInput input)
        {
            native.Run(entry, in input);
            kir1.Run(entry, in input);
        }

        public double[] Positions() => native.Positions();

        public double[] Velocities() => native.Velocities();

        public void Rest(double[] places)
        {
            native.Rest(places);
            kir1.Rest(places);
        }
    }

    /// <summary>The golden's runs that do not settle within 3 s of the last event are the stiff and the loose values' at large scales, not Wayfire's.</summary>
    [Fact]
    public void AtWayfiresValuesEveryRunSettles()
    {
        var (_, runs) = Golden();
        Assert.All(runs.Where(r => r.Friction == 3.0 && r.SpringK == 8.0), r => Assert.NotNull(r.Settled));
    }

    /// <summary>The golden is complete: every check line's point is within its run.</summary>
    [Fact]
    public void TheGoldensChecksAreWithinTheirRuns()
    {
        var (_, runs) = Golden();
        Assert.All(runs, r => Assert.All(r.Checks.Keys, k => Assert.InRange(k, 1, r.Points)));
        Assert.Equal(8, runs.Count(r => r.Checks.Count > 0));
    }
}
