// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Overview;
using Koke.Policy.Wire;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Overview;

/// <summary>
/// The seams of O1's overview sample (<see cref="OverviewSample"/>): the wire fixture
/// <c>overview-sample</c> (proto/kokewm/policy/v1/testdata/tier4), the sample's four modes as a
/// connection of stage 4 declares them with the C# reference values of their programs on fixed
/// inputs, which koke-policy reads and kokeWM's tests evaluate through koke-ir (JOIN); and
/// koke-ir's golden <c>crates/koke-ir/testdata/overview-sdk.txt</c>, the same programs and
/// values for koke-ir's own test. KOKE_REGEN=1 writes both; each test fails when its file is
/// stale.
/// </summary>
public class OverviewFixtureTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    static bool Regenerating => Environment.GetEnvironmentVariable("KOKE_REGEN") == "1";

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    static string Repo(params string[] parts) => Path.GetFullPath(Path.Combine([Here(), "..", "..", "..", .. parts]));

    const string About =
        "O1's overview sample (KO): four small overview modes, one per source kind (GROUP_GRID, GROUP_ROW, OUTPUT_WINDOWS, SHOWN_OUTPUT_WINDOWS), " +
        "between them every closing kind, a key and a pointer entry, a drag with pages and one with a snap, a wheel, mode and item values, Custom actions " +
        "and config paths over the background, the motions, the drag's scales and the wheel's step, as a connection of stage 4 declares them " +
        "(Koke.Policy.Tests' Overview/OverviewSample.cs over Samples/Overview/SampleFrames.cs, frame programs translated to KIR1, targets recorded). " +
        "Not the default package's modes (O4). \"reference\" holds the C# reference values of each mode's frame program and targets on fixed inputs " +
        "(inputs by name: the OverviewSymbol's, value:N for overview_value N, config:PATH; outputs in the program's output order, output_names their " +
        "lanes; targets the mode's values then the item's), for kokeWM's tests to evaluate through koke-ir and compare. Koke.Policy.Tests' " +
        "OverviewFixtureTests writes it and fails when it is stale; koke-policy reads it (its shape is taken, nothing refused).";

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

    static async Task<(IReadOnlyList<OverviewMode> Modes, List<W.Command> Commands)> SampleAsync(CompilerFixture shared)
    {
        var modes = await OverviewSample.ModesAsync(shared);
        var policy = new PolicyBuilder(new PolicyContext { ProtocolVersion = 4, Log = TextWriter.Null }).OverviewModes([.. modes]).Build();
        return (modes, [.. policy.Connected(new World()).Select(WireMapping.ToWire)]);
    }

    [Fact]
    public async Task TheSampleAsAStage4ConnectionDeclaresItIsTheWireFixture()
    {
        var (modes, commands) = await SampleAsync(shared);
        Assert.Equal(4, commands.Count);
        Assert.All(commands, c => Assert.Equal(W.Command.KindOneofCase.DeclareOverview, c.KindCase));
        var made = new W.FromPolicy { Commands = new W.Commands { Commands_ = { commands } } };
        var expect = new JsonArray(new JsonObject
        {
            ["read"] = "commands",
            ["refused"] = new JsonArray(),
            ["rejected"] = new JsonArray(),
            ["overviews"] = new JsonArray([.. commands.Select(c => Summary(c.DeclareOverview))]),
        });
        var references = new JsonArray();
        for (int m = 0; m < modes.Count; m++)
        {
            var mode = modes[m];
            var decl = OverviewDeclaration.Of(mode);
            foreach (var run in OverviewSample.Runs)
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
        var fixture = Repo("proto", "kokewm", "policy", "v1", "testdata", "tier4", "overview-sample.json");
        if (Regenerating) File.WriteAllText(fixture, text);
        Assert.True(File.Exists(fixture), $"{fixture} is missing: KOKE_REGEN=1 writes it");
        Assert.Equal(text, File.ReadAllText(fixture));
        Assert.InRange(made.CalculateSize(), 1, Frames.DefaultMaxFrame);
    }

    [Fact]
    public async Task TheSampleIsKoIrsOverviewGolden()
    {
        var modes = await OverviewSample.ModesAsync(shared);
        var text = new StringBuilder();
        text.Append("""
            # SPDX-License-Identifier: GPL-3.0-or-later
            # The translator's KIR1 of overview frame programs (m7-plan 4.3, 4.6; O1): the four frame
            # programs of O1's overview sample (Koke.Policy.Tests' Samples/Overview/SampleFrames.cs) translated
            # by Koke.Policy.Translate and replayed by the SDK, and the targets of their modes' driven values
            # recorded by the SDK, each with its C# reference outputs on fixed inputs (the same as the wire
            # fixture overview-sample's "reference"). Koke.Policy.Tests' OverviewFixtureTests writes it
            # (KOKE_REGEN=1); koke-ir's tests/overview_sdk.rs checks each program against an interface of the
            # freeze table 1.4 (the frame: one entry "frame" that stores every output and loads none, f64
            # outputs, OverviewSymbol, overview_value and config inputs, 8,192 units; a target: one entry
            # "target" of one output, OverviewSymbol and config inputs) and solves the runs against these
            # outputs, bit for bit.
            #
            #   program <name> <entry> <hex>   a program (KIR1, one entry: frame or target)
            #   inputs <name> <input>...       what it reads, in order: an OverviewSymbol's name, value:N or config:PATH
            #   outputs <name> <output>...     its outputs, in order (a frame's lanes; a target's one, target)
            #   run <name> <number>...         a run with its inputs' values, in its inputs' order
            #   expect <number>...             the C# outputs of the run
            #
            # A number is the shortest decimal that reads back exactly.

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
        string[] names = ["grid", "row", "cards", "in-place"];
        for (int m = 0; m < modes.Count; m++)
        {
            var mode = modes[m];
            var decl = OverviewDeclaration.Of(mode);
            Program($"{names[m]}.frame", "frame", decl.Frame, decl.Outputs, OverviewSample.Runs.Select(run => (
                decl.Frame.Inputs.Select(i => OverviewSample.ValueOf(run, i, mode.ModeValues.Count)).ToArray(),
                OverviewSample.Reference(mode.Frame, run, mode.ModeValues.Count, mode.ItemValues.Count))));
            var values = mode.ModeValues.Concat(mode.ItemValues).ToList();
            var decls = decl.ModeValues.Concat(decl.ItemValues).ToList();
            for (int v = 0; v < values.Count; v++)
            {
                var value = values[v];
                var target = decls[v].Target;
                Program($"{names[m]}.value{v}", "target", target, ["target"], OverviewSample.Runs.Select(run => (
                    target.Inputs.Select(i => OverviewSample.ValueOf(run, i, 0)).ToArray(),
                    new[] { OverviewSample.Target(value, run) })));
            }
        }
        var golden = Repo("crates", "koke-ir", "testdata", "overview-sdk.txt");
        if (Regenerating) File.WriteAllText(golden, text.ToString());
        Assert.True(File.Exists(golden), $"{golden} is missing: KOKE_REGEN=1 writes it");
        Assert.Equal(text.ToString(), File.ReadAllText(golden));
    }
}
