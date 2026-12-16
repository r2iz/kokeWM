// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The cursor sample <c>policy/samples/ui-cursor</c> (m6-plan C5), as the launcher serves it: it
/// compiles against the SDK alone; on a connection of stage 3 it sends its cross-hair's image as a
/// frame of its own before the opening, whose reset of the declarations comes before its two
/// cursors (a cross-hair instead of the plain cursor over foot's windows, a ring behind it
/// everywhere); a save declares them again without the image; a connection of stage 2 declares
/// neither. On a connection of stage 5 the ring is live (m8-plan 3.2), and its declaration is the
/// wire fixture cursor-live; on one of stage 4 the host sends it at rest.
/// </summary>
public class UiCursorSampleTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    const string Name = "koke-policy-test";

    static string SampleDirectory => Path.Combine(AppContext.BaseDirectory, "samples", "ui-cursor");

    sealed class Nothing : IPolicy
    {
        public Decision Decide(World world, Request request) => new(new Reply.Run([]));

        public IReadOnlyList<Command> Notify(World world, Event e) => [];
    }

    async Task<PolicyImage> Compile(TempDir dir, string version, Func<string, string>? edit = null)
    {
        var path = dir.Sub(version);
        Directory.CreateDirectory(path);
        foreach (var file in Directory.GetFiles(SampleDirectory, "*.cs"))
            File.WriteAllText(Path.Combine(path, Path.GetFileName(file)), (edit ?? (t => t))(File.ReadAllText(file)));
        var source = SourceSet.Read(path);
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Empty(result.Diagnostics);
        return new PolicyImage(source, result.Assembly!);
    }

    static GenerationalPolicy Serving(TextWriter? log = null)
    {
        var serving = new GenerationalPolicy(_ => new Nothing(), new GenerationLoader(), null, new ManualClock(), log ?? TextWriter.Null, Name, long.MaxValue);
        serving.See(new W.World { Serial = 1, KeyboardOwnerKind = W.OwnerKind.None });
        return serving;
    }

    static List<W.Command> Commands(IEnumerable<W.FromPolicy> frames) => [.. frames.SelectMany(f => f.Commands?.Commands_ ?? [])];

    static List<W.DeclareCursor> Cursors(IEnumerable<W.FromPolicy> frames) =>
        [.. Commands(frames).Where(c => c.KindCase == W.Command.KindOneofCase.DeclareCursor).Select(c => c.DeclareCursor)];

    [Fact]
    public async Task TheSampleDeclaresItsCursorsAfterItsImageAndAgainOnASave()
    {
        using var dir = new TempDir();
        var serving = Serving();
        var opening = serving.Start(3, await Compile(dir, "first"));
        Assert.Equal([W.FromPolicy.MsgOneofCase.DeclareImage, W.FromPolicy.MsgOneofCase.Commands], opening.Select(f => f.MsgCase));
        var image = opening[0].DeclareImage;
        Assert.Equal((17u, 17u, 120u), (image.Width, image.Height, image.Scale120));
        var commands = Commands(opening);
        Assert.Equal(W.Command.KindOneofCase.ResetDeclarations, commands[0].KindCase);
        var cursors = Cursors(opening);
        Assert.Equal([1u, 2u], cursors.Select(c => c.Id.Value));
        var (crosshair, ring) = (cursors[0], cursors[1]);
        Assert.Equal(image.Key, crosshair.Look.Image);
        Assert.Equal("foot", crosshair.Scope.Windows.AppId);
        Assert.Equal(W.CursorForm.Replace, crosshair.Form);
        Assert.Equal(new W.Point { X = 8, Y = 8 }, crosshair.Hotspot);
        Assert.Equal(W.CursorLook.KindOneofCase.Tree, ring.Look.KindCase);
        Assert.Equal(W.CursorScope.KindOneofCase.Everywhere, ring.Scope.KindCase);
        Assert.Equal(W.CursorForm.Decorate, ring.Form);
        Assert.Equal(2, ring.Brightness);

        // A save: the next generation resets the declarations and declares both again, without the image.
        var reloaded = serving.Swap(await Compile(dir, "second", text => text.Replace("#3D8BFFCC", "#FF8B3DCC")));
        var frame = Assert.Single(reloaded);
        Assert.Equal(W.Command.KindOneofCase.ResetDeclarations, frame.Commands.Commands_[0].KindCase);
        var again = Cursors(reloaded);
        Assert.Equal(crosshair, again[0]);
        Assert.Equal(0xFF8B3DCCu, again[1].Look.Tree.Style.BorderColor);
    }

    /// <summary>
    /// m8-plan 3.2: on a connection of stage 5 the sample's ring is live for the left and right
    /// buttons (squashed while one is held, dimmed for a moment on the press, turned with the
    /// pointer's heading); on one of stage 4 the host sends it at rest, without its parts of
    /// version 5 (its pressed style and track stay, kokeWM draws them not), and says so once.
    /// </summary>
    [Fact]
    public async Task TheSamplesRingIsLiveAtStage5AndAtRestAtStage4()
    {
        using var dir = new TempDir();
        var image = await Compile(dir, "first");
        var ring = Cursors(Serving().Start(5, image))[1];
        Assert.Equal(new W.CursorLive { Buttons = 0b11 }, ring.Live);
        var tree = ring.Look.Tree;
        Assert.Equal(new W.UiVec2 { X = 0.85f, Y = 0.7f }, tree.Pressed.Scale);
        Assert.Equal(W.UiTrigger.Press, Assert.Single(tree.Motion.Tracks).Trigger);
        var turn = Assert.Single(tree.Bindings);
        Assert.Equal((W.UiBindTarget.Rotation, W.UiInteraction.Pointer, W.UiInputComponent.Angle), (turn.Target, turn.Source, turn.Component));

        var log = new StringWriter();
        var atRest = Cursors(Serving(log).Start(4, image))[1];
        Assert.Null(atRest.Live);
        Assert.Empty(atRest.Look.Tree.Bindings);
        Assert.Equal(tree.Pressed, atRest.Look.Tree.Pressed);
        var lines = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        Assert.Contains("DeclareCursor's parts of version 5", Assert.Single(lines, l => l.Contains("version 5")));
    }

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    const string FixtureAbout =
        "Stage 5's live cursor (m8-stage5-freeze 1.2-1.4, 4): the ring of the sample policy/samples/ui-cursor as the SDK declares it on a connection of stage 5 " +
        "(cursor 2: a DECORATE ring of 28 logical px, twice as bright on an HDR output, live for the left and right buttons (bits 0 and 1), squashed while pressed, " +
        "dimmed for a moment on PRESS, turned with the pointer's heading: POINTER's ANGLE driving the rotation). Koke.Policy.Tests' UiCursorSampleTests writes it with " +
        "KOKE_REGEN=1 (W-C's C3; K1's draft held ids and a brightness the SDK does not write). The summary's \"cursors\" are the cursors after the batch, " +
        "each its id and its live buttons (null: not live).";

    const string FixtureExpect = """
        [
          {
           "read": "commands",
           "versions": [5],
           "refused": [],
           "rejected": [],
           "cursors": [{"id": 2, "live": 3}]
          }
        ]
        """;

    /// <summary>
    /// m8-plan 3.2's L1 row: the sample's live ring as the SDK declares it on a connection of
    /// stage 5 is the wire fixture cursor-live (testdata/tier5) byte for byte, which koke-policy
    /// reads too (tier5_fixtures.rs: it takes it). KOKE_REGEN=1 writes the fixture's JSON (its
    /// .frames are Tier5FixtureTests').
    /// </summary>
    [Fact]
    public async Task TheSamplesLiveRingIsTheWireFixtureCursorLive()
    {
        using var dir = new TempDir();
        var ring = Assert.Single(Commands(Serving().Start(5, await Compile(dir, "first"))), c => c.DeclareCursor?.Live is not null);
        var made = new W.FromPolicy { Commands = new W.Commands { Commands_ = { ring } } };
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1")
        {
            var written = new JsonObject
            {
                ["about"] = FixtureAbout,
                ["direction"] = "from_policy",
                ["version"] = 5,
                ["frames"] = new JsonArray(JsonNode.Parse(JsonFormatter.Default.Format(made))),
                ["expect"] = JsonNode.Parse(FixtureExpect),
            };
            var options = new JsonSerializerOptions { WriteIndented = true, IndentSize = 1, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
            File.WriteAllText(Path.Combine(Here(), "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier5", "cursor-live.json"), written.ToJsonString(options) + "\n");
        }
        var fixture = JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier5", "cursor-live.json")))!;
        var frame = Assert.Single(fixture["frames"]!.AsArray());
        Assert.Equal(made, JsonParser.Default.Parse<W.FromPolicy>(frame!.ToJsonString()));
        var bytes = new MemoryStream();
        made.WriteDelimitedTo(bytes);
        Assert.Equal(bytes.ToArray(), File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "tier5", "cursor-live.frames")));
        Assert.True(JsonNode.DeepEquals(JsonNode.Parse(FixtureExpect), fixture["expect"]), "the expectation is the test's");
    }

    [Fact]
    public async Task OnAConnectionOfStage2TheSampleDeclaresNoCursor()
    {
        using var dir = new TempDir();
        var log = new StringWriter();
        var opening = Serving(log).Start(2, await Compile(dir, "first"));
        Assert.DoesNotContain(opening, f => f.MsgCase == W.FromPolicy.MsgOneofCase.DeclareImage);
        Assert.Empty(Cursors(opening));
        Assert.Contains("stage 3", log.ToString());
    }
}
