// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Shaders;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Shaders;

/// <summary>
/// The wire fixture <c>shader-sample</c> (proto/kokewm/policy/v1/testdata/tier4; m7-stage4-freeze 4's
/// samples 7 and 9): three small shaders, one of each kind, as the SDK's GLSL helper compiles the
/// samples of Shaders/Samples (wave.frag, tint.frag, gradient.frag), an effect that draws with the
/// plane one and a decoration filled by the UI one, and two DeclareShaders the wire refuses (a key
/// of other words, a kind kokeWM does not know). koke-policy's tier4 fixtures read it; KOKE_REGEN=1
/// writes it, and the test fails when it is stale (compiling the samples again gives the same words).
/// </summary>
public class ShaderFixtureTests
{
    static bool Regenerating => Environment.GetEnvironmentVariable("KOKE_REGEN") == "1";

    static string Here([CallerFilePath] string here = "") => Path.GetDirectoryName(here)!;

    static string Fixture => Path.GetFullPath(Path.Combine(Here(), "..", "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier4", "shader-sample.json"));

    const string About =
        "G's shader sample (round 1's KS; m7-stage4-freeze 4's samples 7 and 9): three shaders of ABI v1, one of each kind, as the SDK's GLSL helper " +
        "(glslc -O0 under prlimit) compiles Koke.Policy.Tests' Shaders/Samples/wave.frag (WINDOW_PLANE), tint.frag (WINDOW_MESH) and gradient.frag " +
        "(UI_FILL) with the headers the SDK ships; then a Commands of an effect drawing with the plane shader (one static user value, one moving: " +
        "SHADER_PARAM) and a decoration whose node is filled by the UI one; then two DeclareShaders the wire refuses: the mesh shader's words under " +
        "the plane shader's key, and a kind kokeWM does not know (9). koke-policy's check takes the first three (the hash is the app's), refuses the last " +
        "two as SHADER, INVALID naming the key, and the bundle takes the effect and the decoration. Shaders/ShaderFixtureTests.cs writes it (KOKE_REGEN=1).";

    /// <summary>The sample's open and close effect: the window sways (static p[0].x, pixels) and fades (moving p[0].y).</summary>
    sealed class Sway(Shader shader) : WindowEffect(EffectKinds.Open | EffectKinds.Close)
    {
        public Shader Wave { get; } = shader;

        protected override EffectSpec Build(EffectContext e)
        {
            var alpha = new EffectValue(EffectProp.Opacity, Sym.Select(e.Showing, 0.0, 1.0), Sym.Select(e.Showing, 1.0, 0.0))
            {
                Motion = EffectMotion.FromTrigger(new UiAnimation.Timed(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle)),
            };
            return new EffectSpec { Values = { alpha }, Opacity = alpha.Current, ShaderParams = { alpha.Current } };
        }
    }

    static W.Command Decorated(Shader fill) => new()
    {
        UiDeclare = new W.UiDeclare
        {
            Slot = new W.UiSlotId { Value = 1 },
            Revision = 1,
            Decoration = new W.UiDecoration
            {
                Root = new W.UiNode
                {
                    Id = new W.UiNodeId { Value = 1 },
                    Style = new W.UiStyle
                    {
                        Fill = new W.UiFill
                        {
                            ShaderFill = new W.UiShaderFill
                            {
                                Key = ByteString.CopyFrom([.. fill.Key.Bytes]),
                                Params = { 0.1f, 0.1f, 0.1f, 1f, 0.2f, 0.2f, 0.3f, 1f, 0.3f, 0.3f, 0.5f, 1f },
                            },
                        },
                    },
                    Children = { new W.UiNode { Id = new W.UiNodeId { Value = 2 }, Content = new W.UiContent { ClientArea = new W.Empty() } } },
                },
            },
        },
    };

    [Fact]
    public void TheShaderSampleIsWhatTheHelperAndTheSdkMake()
    {
        var wave = Shader.FromGlsl(GlslCompilerTests.Sample("wave.frag"), ShaderKind.WindowPlane);
        var tint = Shader.FromGlsl(GlslCompilerTests.Sample("tint.frag"), ShaderKind.WindowMesh);
        var gradient = Shader.FromGlsl(GlslCompilerTests.Sample("gradient.frag"), ShaderKind.UiFill);
        var sway = new Sway(wave) { Shader = new EffectShader(wave, 6f) };
        var mismatched = WireMapping.ToWire(tint);
        mismatched.Key = WireMapping.ToWire(wave).Key;
        var unknown = WireMapping.ToWire(wave);
        unknown.Kind = (W.ShaderKind)9;
        List<W.FromPolicy> frames =
        [
            .. new[] { wave, tint, gradient }.Select(s => new W.FromPolicy { DeclareShader = WireMapping.ToWire(s) }),
            new W.FromPolicy
            {
                Commands = new W.Commands
                {
                    Commands_ =
                    {
                        WireMapping.ToWire(new Command.DeclareEffect(new EffectId(1), EffectDeclaration.Of(sway))),
                        Decorated(gradient),
                    },
                },
            },
            new W.FromPolicy { DeclareShader = mismatched },
            new W.FromPolicy { DeclareShader = unknown },
        ];
        JsonNode Taken(string kind, Shader shader) => new JsonObject
        {
            ["read"] = "declare_shader",
            ["kind"] = kind,
            ["words"] = shader.Spirv.Length / 4,
            ["refused"] = new JsonArray(),
        };
        JsonNode Refused() => new JsonObject
        {
            ["read"] = "declare_shader",
            ["refused"] = new JsonArray(new JsonObject { ["kind"] = "SHADER", ["reason"] = "INVALID", ["shader"] = true }),
        };
        var expect = new JsonArray(
            Taken("WINDOW_PLANE", wave),
            Taken("WINDOW_MESH", tint),
            Taken("UI_FILL", gradient),
            new JsonObject
            {
                ["read"] = "commands",
                ["effects"] = new JsonArray(new JsonObject
                {
                    ["declare"] = 1,
                    ["kinds"] = 2,
                    ["atoms"] = 0,
                    ["cases"] = 1,
                    ["reach"] = JsonNode.Parse("0.0"),
                    ["default_package"] = false,
                    ["stands_for"] = null,
                    ["shader_params"] = 1,
                }),
                ["ui_slots"] = 1,
            },
            Refused(),
            Refused());
        var written = new JsonObject
        {
            ["about"] = About,
            ["direction"] = "from_policy",
            ["version"] = 4,
            ["frames"] = new JsonArray([.. frames.Select(f => JsonNode.Parse(JsonFormatter.Default.Format(f)))]),
            ["expect"] = expect,
        };
        var options = new JsonSerializerOptions { WriteIndented = true, IndentSize = 1, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
        var text = written.ToJsonString(options) + "\n";
        if (Regenerating) File.WriteAllText(Fixture, text);
        Assert.True(File.Exists(Fixture), $"{Fixture} is missing: KOKE_REGEN=1 writes it");
        Assert.Equal(text, File.ReadAllText(Fixture));
    }
}
