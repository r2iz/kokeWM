// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// The built-in effects written as Build methods (P0-4: zoom, fade, zap and squeezimize) record the
/// expected KIR1: their listings are the golden files (<c>Effects/Golden</c>), and their
/// declarations are the bytes of the wire fixture <c>effects-sdk</c> (testdata/tier4), which
/// koke-policy reads too (its shape is taken, nothing refused). KOKE_REGEN=1 writes both.
/// </summary>
public class EffectSampleTests
{
    static WindowEffect Sample(string name) => name switch
    {
        "zoom" => new Zoom(),
        "fade" => new Fade(),
        "zap" => new Zap(),
        "squeezimize" => new Squeezimize(),
        _ => throw new ArgumentOutOfRangeException(nameof(name)),
    };

    static readonly string[] Names = ["zoom", "fade", "zap", "squeezimize"];

    static bool Regenerating => Environment.GetEnvironmentVariable("KOKE_REGEN") == "1";

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    [Theory]
    [InlineData("zoom")]
    [InlineData("fade")]
    [InlineData("zap")]
    [InlineData("squeezimize")]
    public void ASampleEffectRecordsItsGoldenProgram(string name)
    {
        string listing = Kir1Listing.Of(EffectDeclaration.Of(Sample(name)));
        if (Regenerating) File.WriteAllText(Path.Combine(Here(), "Golden", name + ".txt"), listing);
        Assert.Equal(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "Effects", "Golden", name + ".txt")).ReplaceLineEndings("\n"), listing);
    }

    const string About =
        "Added by the SDK part of E1 (round 1): the four built-in effects of P0-4 (zoom, fade, zap and squeezimize, ids 1 to 4) as the Build methods of the SDK record them " +
        "(policy/Koke.Policy.Tests/Effects: SampleEffects.cs, and their KIR1 listings in Golden/). koke-policy takes their shape (nothing refused); koke-ir checks the programs (E0), and the default package (sample 1, E4) is to be written from them.";

    const string Expect = """
        [
          {
           "read": "commands",
           "refused": [],
           "rejected": [],
           "effects": [
            {"declare": 1, "kinds": 1, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": false, "stands_for": null},
            {"declare": 2, "kinds": 2, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": false, "stands_for": null},
            {"declare": 3, "kinds": 1, "atoms": 0, "cases": 1, "reach": 0.0, "default_package": false, "stands_for": null},
            {"declare": 4, "kinds": 1, "atoms": 1, "cases": 2, "reach": 0.0, "default_package": false, "stands_for": null}
           ]
          }
         ]
        """;

    static W.FromPolicy Declared() => new()
    {
        Commands = new W.Commands
        {
            Commands_ = { Names.Select((name, at) => WireMapping.ToWire(new Command.DeclareEffect(new EffectId((uint)at + 1), EffectDeclaration.Of(Sample(name))))) },
        },
    };

    [Fact]
    public void TheSampleEffectsAreTheWireFixturesBytes()
    {
        var made = Declared();
        var source = Path.GetFullPath(Path.Combine(Here(), "..", "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier4", "effects-sdk.json"));
        if (Regenerating)
        {
            var written = new JsonObject
            {
                ["about"] = About,
                ["direction"] = "from_policy",
                ["version"] = 4,
                ["frames"] = new JsonArray(JsonNode.Parse(JsonFormatter.Default.Format(made))),
                ["expect"] = JsonNode.Parse(Expect),
            };
            var options = new JsonSerializerOptions { WriteIndented = true, IndentSize = 1, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
            File.WriteAllText(source, written.ToJsonString(options) + "\n");
        }
        var fixture = JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", "effects-sdk.json")))!;
        var frame = Assert.Single(fixture["frames"]!.AsArray());
        Assert.Equal(made, JsonParser.Default.Parse<W.FromPolicy>(frame!.ToJsonString()));
        Assert.True(JsonNode.DeepEquals(JsonNode.Parse(Expect), fixture["expect"]), "the expectation is the test's");
    }
}
