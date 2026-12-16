// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Defaults;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Sdk.Simulations;
using Koke.Policy.Wire;
using W = Koke.Policy.Wire.V1;
using static Koke.Policy.Tests.Overview.TodaysOverview;

namespace Koke.Policy.Tests.Overview;

/// <summary>
/// The seams of the default package's overview modes (O4): the wire fixture
/// <c>overview-default</c> (proto/kokewm/policy/v1/testdata/tier4), the four modes as the default
/// package declares them on a connection of stage 4 (ids 1–4 when the policy declares none of
/// its own) with the C# reference values of their programs at fixed times of each mode, in
/// overview-sample's format, which koke-policy reads and kokeWM's tests evaluate through koke-ir
/// and the app's checks; and koke-ir's golden <c>crates/koke-ir/testdata/overview-default.txt</c>,
/// the same programs and values for koke-ir's own test. KOKE_REGEN=1 writes both; each test fails
/// when its file is stale.
/// </summary>
public class DefaultOverviewFixtureTests
{
    static bool Regenerating => Environment.GetEnvironmentVariable("KOKE_REGEN") == "1";

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    static string Repo(params string[] parts) => Path.GetFullPath(Path.Combine([Here(), "..", "..", "..", .. parts]));

    const string About =
        "Added by O4 (DEF): kokeWM's default package's four overview modes (Koke.Policy.Defaults' Overview/: today's expo, cube, switcher and fast-switcher, " +
        "frame programs translated to KIR1, targets recorded) as a connection of stage 4 declares them when the policy declares no mode of its own (ids 1-4, " +
        "the default package's mark), in overview-sample's format. \"reference\" holds the C# reference values of each mode's frame program and targets " +
        "at fixed times of that mode (the expo opening and closing on a 4x3 grid, the cube at rest, open and turned, and closing, the switcher fading in and " +
        "sliding, the fast switcher on its chosen window and another), on inputs by name (the OverviewSymbol's, value:N for overview_value N, config:PATH; " +
        "outputs in the program's output order, output_names their lanes; targets the mode's values then the item's), for kokeWM's tests to evaluate through " +
        "koke-ir and compare. Koke.Policy.Tests' DefaultOverviewFixtureTests writes it and fails when it is stale; koke-policy reads it (its shape is taken, " +
        "nothing refused). Not on the product path until O4's stage 3. M8 (W-O's O3): the expo's drop (version 5) is left out by the host's TierGate, " +
        "as a session of stage 4 gets the expo; its revision is the SDK's of the whole mode.";

    /// <summary>The default package as the fixture declares it: the four modes and nothing else.</summary>
    sealed class OnlyModes : IDefaultPackage
    {
        public IReadOnlyList<WindowEffect> Effects() => [];

        public IReadOnlyList<SimulationRule> SimulationRules() => [];

        public IReadOnlyList<OverviewMode> OverviewModes() => DefaultOverviewModes.All();
    }

    static readonly string[] Names = ["expo", "cube", "switcher", "fast-switcher"];

    static readonly Dictionary<string, double> NoConfig = [];

    static double[] Symbols(double open, double index, double count, double choice, double choiceMotion, double dragX, double dragY, double wheel,
        double outputWidth, double outputHeight, double left, double top, double right, double bottom, double rows, double columns) =>
        [open, index, count, choice, choiceMotion, dragX, dragY, wheel, outputWidth, outputHeight, left, top, right, bottom, rows, columns];

    /// <summary>Each mode's runs: its symbols, driven values and config values at fixed times (see About).</summary>
    static OverviewSample.Inputs[] Runs(string mode)
    {
        switch (mode)
        {
            case "expo":
            {
                var layout = ExpoLayout.Of(1920, 1080, 4, 3);
                var (shown, chosen) = (layout.Middle(1, 1), layout.Middle(2, 1));
                double half = Circle(0.5), third = Circle(1.0 / 3.0);
                var focus = (X: shown.X + (chosen.X - shown.X) * third, Y: shown.Y + (chosen.Y - shown.Y) * third);
                return
                [
                    new(Symbols(0, 5, 12, 5, 5, 0, 0, 0, 1920, 1080, 0, 0, 1920, 1080, 3, 4), [shown.X, shown.Y], [1], NoConfig),
                    new(Symbols(half, 2, 12, 5, 5, 0, 0, 0, 2880, 1620, 0, 0, 1920, 1080, 3, 4), [shown.X, shown.Y], [0.7], NoConfig),
                    new(Symbols(1 - third, 6, 12, 6, 6, 0, 0, 0, 1920, 1080, 0, 0, 1920, 1080, 3, 4), [focus.X, focus.Y], [1], NoConfig),
                ];
            }
            case "cube":
            {
                double c = Circle(0.5);
                return
                [
                    new(Symbols(0, 0, 4, 0, 0, 0, 0, 0, 3840, 2160, 0, 0, 1920, 1080, 1, 4), [], [], Config(0.1, 1)),
                    new(Symbols(1, 1, 4, 0, 0, 0.7, 0.2, 0, 3840, 2160, 0, 0, 1920, 1080, 1, 4), [], [], Config(0.1, 1)),
                    new(Symbols(1 - c, 3, 4, 3, 0, 1.0 + (Math.PI / 2 - 1.0) * c, 0.2, -0.5, 3840, 2160, 0, 0, 1920, 1080, 1, 4), [], [], Config(0.1, 0)),
                ];
            }
            case "switcher":
                return
                [
                    new(Symbols(Circle(0.5), 1, 5, 1, 1, 0, 0, 0, 2000, 1000, 200, 100, 1400, 500, 1, 5), [2000, 1000], [], NoConfig),
                    new(Symbols(1, 3, 5, 1, 1.4, 0, 0, 0, 2000, 1000, 0, 0, 100, 50, 1, 5), [2000, 1000], [], NoConfig),
                    new(Symbols(1, 0, 5, 2, 2, 0, 0, 0, 3000, 1500, 300, 20, 1100, 920, 1, 5), [2000, 1000], [], NoConfig),
                ];
            case "fast-switcher":
                return
                [
                    new(Symbols(1, 0, 3, 0, 0, 0, 0, 0, 2400, 1350, 100, 40, 900, 640, 1, 3), [1920], [], NoConfig),
                    new(Symbols(1, 2, 3, 0, 0, 0, 0, 0, 2400, 1350, 0, 0, 1920, 1080, 1, 3), [1920], [], NoConfig),
                ];
            default:
                throw new ArgumentOutOfRangeException(nameof(mode));
        }
    }

    static Dictionary<string, double> Config(double zoom, double light) => new() { ["effects.cube.zoom"] = zoom, ["effects.cube.light"] = light };

    static JsonArray Strings(IEnumerable<string> values) => new([.. values.Select(v => (JsonNode)v)]);

    static JsonArray Numbers(IEnumerable<double> values) => new([.. values.Select(v => (JsonNode)v)]);

    // What koke-policy's tier4_fixtures.rs says of a declared mode (overview_declared).
    static JsonNode Summary(W.DeclareOverview declare)
    {
        var body = declare.Body;
        static string Screaming(string name) => string.Concat(name.Select((c, i) => i > 0 && char.IsUpper(c) ? $"_{c}" : $"{char.ToUpperInvariant(c)}"));
        string Input(W.IrSymbol s) => s.KindCase switch
        {
            W.IrSymbol.KindOneofCase.Overview => OverviewSample.Symbols[(int)s.Overview - 1],
            W.IrSymbol.KindOneofCase.OverviewValue => $"value:{s.OverviewValue}",
            W.IrSymbol.KindOneofCase.Config => "config:" + s.Config,
            _ => throw new ArgumentOutOfRangeException(nameof(s)),
        };
        return new JsonObject
        {
            ["declare"] = declare.Id.Value,
            ["revision"] = declare.Revision,
            ["source"] = Screaming(body.Source.ToString()),
            ["closing"] = Screaming(body.Closing.ToString()),
            ["nodes"] = body.Nodes.Count,
            ["for_each"] = body.Nodes.Count(n => n.ForEach),
            ["inputs"] = body.Inputs.Count,
            ["mode_values"] = body.ModeValues.Count,
            ["item_values"] = body.ItemValues.Count,
            ["frame_inputs"] = Strings(body.Frame.Inputs.Select(Input)),
            ["drag"] = body.Drag is null ? null : body.Drag.SnapToCase switch
            {
                W.OverviewDrag.SnapToOneofCase.Snap => "snap",
                W.OverviewDrag.SnapToOneofCase.Pages => "pages",
                _ => "free",
            },
            ["wheel"] = body.Wheel is not null,
            ["default_package"] = declare.DefaultPackage,
        };
    }

    // Through the host's gate of a session of version 4, as such a session gets them: the
    // expo without its drop (version 5's, m8-plan 3.3), its revision the SDK's of the whole mode.
    static List<W.Command> Declared()
    {
        var context = new PolicyContext { ProtocolVersion = 4, Log = TextWriter.Null, DefaultPackage = new OnlyModes() };
        return new TierGate(4, TextWriter.Null, "fixture").Commands(new PolicyBuilder(context).Build().Connected(new World()).Select(WireMapping.ToWire));
    }

    [Fact]
    public void TheModesAsAStage4ConnectionDeclaresThemAreTheWireFixture()
    {
        var modes = DefaultOverviewModes.All();
        var commands = Declared();
        Assert.Equal(4, commands.Count);
        Assert.All(commands, c => Assert.Equal(W.Command.KindOneofCase.DeclareOverview, c.KindCase));
        Assert.All(commands, c => Assert.True(c.DeclareOverview.DefaultPackage));
        var made = new W.FromPolicy { Commands = new W.Commands { Commands_ = { commands } } };
        var expect = new JsonArray(new JsonObject
        {
            ["read"] = "commands",
            ["refused"] = new JsonArray(),
            ["rejected"] = new JsonArray(),
            ["overviews"] = new JsonArray([.. commands.Select(c => Summary(c.DeclareOverview))]),
        });
        var references = new JsonArray();
        for (int m = 0; m < modes.Length; m++)
        {
            var mode = modes[m];
            var decl = OverviewDeclaration.Of(mode);
            foreach (var run in Runs(Names[m]))
            {
                var inputs = new JsonObject();
                for (int s = 0; s < OverviewSample.Symbols.Length; s++) inputs[OverviewSample.Symbols[s]] = run.Symbols[s];
                for (int v = 0; v < mode.ModeValues.Count; v++) inputs[$"value:{v}"] = run.ModeValues[v];
                for (int v = 0; v < mode.ItemValues.Count; v++) inputs[$"value:{mode.ModeValues.Count + v}"] = run.ItemValues[v];
                foreach (var (path, value) in run.Config.OrderBy(c => c.Key, StringComparer.Ordinal)) inputs["config:" + path] = value;
                references.Add(new JsonObject
                {
                    ["mode"] = m + 1,
                    ["inputs"] = inputs,
                    ["output_names"] = Strings(decl.Outputs),
                    ["outputs"] = Numbers(OverviewSample.Reference(mode.Frame, run, mode.ModeValues.Count, mode.ItemValues.Count)),
                    ["targets"] = Numbers(mode.ModeValues.Concat(mode.ItemValues).Select(v => OverviewSample.Target(v, run))),
                });
            }
        }
        var written = new JsonObject
        {
            ["about"] = About,
            ["direction"] = "from_policy",
            ["version"] = 4,
            ["frames"] = new JsonArray(JsonNode.Parse(JsonFormatter.Default.Format(made))),
            ["expect"] = expect,
            ["reference"] = references,
        };
        var options = new JsonSerializerOptions { WriteIndented = true, IndentSize = 1, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
        var text = written.ToJsonString(options) + "\n";
        var fixture = Repo("proto", "kokewm", "policy", "v1", "testdata", "tier4", "overview-default.json");
        if (Regenerating) File.WriteAllText(fixture, text);
        Assert.True(File.Exists(fixture), $"{fixture} is missing: KOKE_REGEN=1 writes it");
        Assert.Equal(text, File.ReadAllText(fixture));
        Assert.InRange(made.CalculateSize(), 1, Frames.DefaultMaxFrame);
    }

    /// <summary>Two builds of the modes give the same declarations, revisions included (the fixture regenerates the same).</summary>
    [Fact]
    public void TheDeclarationsAreTheSameEachTime()
    {
        Assert.Equal(Declared(), Declared());
    }

    [Fact]
    public void TheModesAreKoIrsOverviewDefaultGolden()
    {
        var modes = DefaultOverviewModes.All();
        var text = new StringBuilder();
        text.Append("""
            # SPDX-License-Identifier: GPL-3.0-or-later
            # The translator's KIR1 of the default package's overview frame programs (m7-plan 4.3, 4.6; O4): the
            # frame programs of Koke.Policy.Defaults' four overview modes (expo, cube, switcher, fast-switcher)
            # translated by Koke.Policy.Translate and replayed by the SDK, and the targets of their modes' driven
            # values recorded by the SDK, each with its C# reference outputs at fixed times of the mode (the same as
            # the wire fixture overview-default's "reference"). Koke.Policy.Tests' DefaultOverviewFixtureTests writes
            # it (KOKE_REGEN=1); koke-ir's tests/overview_sdk.rs checks each program as it checks overview-sdk.txt's
            # and solves the runs against these outputs, bit for bit. The format is overview-sdk.txt's.

            """);
        void Program(string name, string entry, IrProgramDecl program, IEnumerable<string> outputs, IEnumerable<(double[] Inputs, double[] Outputs)> runs)
        {
            text.Append($"program {name} {entry} {Convert.ToHexString([.. program.Code]).ToLowerInvariant()}\n");
            text.Append($"inputs {name}");
            foreach (var input in program.Inputs) text.Append(' ').Append(OverviewSample.NameOf(input));
            text.Append('\n');
            text.Append($"outputs {name} {string.Join(' ', outputs)}\n");
            foreach (var (inputs, want) in runs)
            {
                text.Append($"run {name}");
                foreach (var v in inputs) text.Append(' ').Append(OverviewSample.Number(v));
                text.Append("\nexpect");
                foreach (var v in want) text.Append(' ').Append(OverviewSample.Number(v));
                text.Append('\n');
            }
        }
        for (int m = 0; m < modes.Length; m++)
        {
            var mode = modes[m];
            var decl = OverviewDeclaration.Of(mode);
            var runs = Runs(Names[m]);
            Program($"{Names[m]}.frame", "frame", decl.Frame, decl.Outputs, runs.Select(run => (
                decl.Frame.Inputs.Select(i => OverviewSample.ValueOf(run, i, mode.ModeValues.Count)).ToArray(),
                OverviewSample.Reference(mode.Frame, run, mode.ModeValues.Count, mode.ItemValues.Count))));
            var values = mode.ModeValues.Concat(mode.ItemValues).ToList();
            var decls = decl.ModeValues.Concat(decl.ItemValues).ToList();
            for (int v = 0; v < values.Count; v++)
            {
                var value = values[v];
                var target = decls[v].Target;
                Program($"{Names[m]}.value{v}", "target", target, ["target"], runs.Select(run => (
                    target.Inputs.Select(i => OverviewSample.ValueOf(run, i, 0)).ToArray(),
                    new[] { OverviewSample.Target(value, run) })));
            }
        }
        var golden = Repo("crates", "koke-ir", "testdata", "overview-default.txt");
        if (Regenerating) File.WriteAllText(golden, text.ToString());
        Assert.True(File.Exists(golden), $"{golden} is missing: KOKE_REGEN=1 writes it");
        Assert.Equal(text.ToString(), File.ReadAllText(golden));
    }
}
