// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Wire;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The wire fixtures of version 4 (m7-stage4-freeze 4): proto/kokewm/policy/v1/testdata/tier4,
/// which koke-policy's tests read too (tests/tier4_fixtures.rs describes the format and when
/// KOKE_REGEN=1 may be committed). Each
/// fixture's .frames are its JSON frames as Google.Protobuf writes them (KOKE_REGEN=1 writes
/// them). The host reads the frames to the policy as the fixture expects, a session of version
/// 3 is sent no effect (TierGate), and the batch of effects of 1 MiB fits the contract's frame
/// while one byte more does not. What kokeWM makes of the frames from the policy is
/// koke-policy's to check; the SDK's effects (E1's SDK part) write the same messages. A fixture of
/// "direction": "both" holds each frame as {"to_policy": ...} or {"from_policy": ...}, in a
/// session's order (overview-custom).
/// </summary>
public class Tier4FixtureTests
{
    static string Folder => Path.Combine(AppContext.BaseDirectory, "tier4");

    // Where the fixtures are in the repository, for KOKE_REGEN=1.
    static string SourceFolder([CallerFilePath] string here = "") =>
        Path.GetFullPath(Path.Combine(Path.GetDirectoryName(here)!, "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier4"));

    static JsonElement Fixture(string name) =>
        JsonDocument.Parse(File.ReadAllText(Path.Combine(Folder, name + ".json"))).RootElement.Clone();

    static IEnumerable<string> Names() =>
        Directory.GetFiles(Folder, "*.json").Select(f => Path.GetFileNameWithoutExtension(f)).Order(StringComparer.Ordinal);

    static bool ToPolicy(JsonElement fixture) => fixture.GetProperty("direction").GetString() == "to_policy";

    static bool BothWays(JsonElement fixture) => fixture.GetProperty("direction").GetString() == "both";

    public static TheoryData<string> WithFrames() => [.. Names().Where(n => Fixture(n).TryGetProperty("frames", out _))];

    public static TheoryData<string> ToPolicyWithFrames() => [.. Names().Where(n => Fixture(n).TryGetProperty("frames", out _) && ToPolicy(Fixture(n)))];

    [Fact]
    public void TheFixturesAreTheOnesTheFreezeNames()
    {
        Assert.Equal(
            ["commands-frame-edge", "declarations-refused-tier4", "effect-cases", "effect-limits", "effects-default", "effects-sdk", "overview-custom", "overview-default", "overview-sample", "shader-rejected-tier4", "shader-sample", "simulation-default", "tier3-session-tier4",
             "ui-shader-fill", "unknown-enum-from-policy-tier4", "unknown-enum-to-policy-tier4", "welcome-declaration-limits"],
            Names());
    }

    static IEnumerable<IMessage> Messages(JsonElement fixture)
    {
        bool toPolicy = ToPolicy(fixture), both = BothWays(fixture);
        foreach (var frame in fixture.GetProperty("frames").EnumerateArray())
        {
            if (both)
            {
                yield return frame.TryGetProperty("to_policy", out var to)
                    ? JsonParser.Default.Parse<W.ToPolicy>(to.GetRawText())
                    : JsonParser.Default.Parse<W.FromPolicy>(frame.GetProperty("from_policy").GetRawText());
                continue;
            }
            yield return toPolicy
                ? JsonParser.Default.Parse<W.ToPolicy>(frame.GetRawText())
                : JsonParser.Default.Parse<W.FromPolicy>(frame.GetRawText());
        }
    }

    static byte[] WireOf(JsonElement fixture)
    {
        var stream = new MemoryStream();
        foreach (var message in Messages(fixture)) message.WriteDelimitedTo(stream);
        return stream.ToArray();
    }

    [Theory]
    [MemberData(nameof(WithFrames))]
    public void TheFramesAreTheJsonFramesOnTheWire(string name)
    {
        var made = WireOf(Fixture(name));
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1")
            File.WriteAllBytes(Path.Combine(SourceFolder(), name + ".frames"), made);
        Assert.Equal(made, File.ReadAllBytes(Path.Combine(Folder, name + ".frames")));
    }

    // UnknownEffect as UNKNOWN_EFFECT, as the wire names it after its enum's prefix.
    static string Screaming(string name) => string.Concat(name.Select((c, i) => i > 0 && char.IsUpper(c) ? $"_{c}" : $"{char.ToUpperInvariant(c)}"));

    // What the host reads of a frame to the policy, as the fixtures write it; null when it drops
    // the message (an event of a value its SDK has not).
    static JsonNode? Read(W.ToPolicy message, string at)
    {
        switch (message.MsgCase)
        {
            case W.ToPolicy.MsgOneofCase.Welcome:
                var welcome = new JsonObject { ["welcome"] = message.Welcome.ProtocolVersion };
                if (message.Welcome.UiLimits is not null) welcome["max_nodes"] = WireMapping.NodeLimitOf(message.Welcome);
                if (message.Welcome.DeclarationLimits is { } limits)
                {
                    welcome["declaration_limits"] = new JsonObject
                    {
                        ["effect_cost"] = limits.EffectCost,
                        ["concurrent_user_effects"] = limits.ConcurrentUserEffects,
                        ["effects"] = limits.Effects,
                        ["program_bytes"] = limits.ProgramBytes,
                        ["program_inputs"] = limits.ProgramInputs,
                        ["simulation_step_cost"] = limits.SimulationStepCost,
                        ["simulation_event_cost"] = limits.SimulationEventCost,
                        ["simulations"] = limits.Simulations,
                        ["simulation_slots"] = limits.SimulationSlots,
                        ["simulation_rules"] = limits.SimulationRules,
                        ["overview_cost"] = limits.OverviewCost,
                        ["overview_total_cost"] = limits.OverviewTotalCost,
                        ["overview_modes"] = limits.OverviewModes,
                        ["overview_inputs"] = limits.OverviewInputs,
                        ["shader_bytes"] = limits.ShaderBytes,
                        ["shader_instructions"] = limits.ShaderInstructions,
                        ["shader_samples"] = limits.ShaderSamples,
                        ["shaders"] = limits.Shaders,
                        ["shader_store_bytes"] = limits.ShaderStoreBytes,
                    };
                }
                return welcome;
            case W.ToPolicy.MsgOneofCase.Event when message.Event.KindCase == W.Event.KindOneofCase.DeclarationsRefused:
                return new JsonObject
                {
                    ["event"] = new JsonObject
                    {
                        ["declarations_refused"] = new JsonArray([.. message.Event.DeclarationsRefused.Declarations.Select(Refused)]),
                    },
                };
            case W.ToPolicy.MsgOneofCase.Event when message.Event.KindCase == W.Event.KindOneofCase.ShaderRejected:
                // What the host reads: the SDK's event (its reason and key) and the checker's words.
                if (WireMapping.ToSdk(message.Event) is not { } sdkEvent) return null;
                var told = Assert.IsType<Sdk.Event.ShaderRejected>(sdkEvent);
                return new JsonObject
                {
                    ["event"] = new JsonObject
                    {
                        ["shader_rejected"] = new JsonObject
                        {
                            ["reason"] = Screaming(told.Reason.ToString()),
                            ["key"] = told.Key.Bytes.Count == 32,
                            ["log"] = told.Log,
                        },
                    },
                };
            case W.ToPolicy.MsgOneofCase.Event when message.Event.KindCase == W.Event.KindOneofCase.OverviewCustom:
                var custom = Assert.IsType<Sdk.Event.OverviewCustom>(WireMapping.ToSdk(message.Event));
                return new JsonObject
                {
                    ["event"] = new JsonObject
                    {
                        ["overview_custom"] = new JsonObject
                        {
                            ["mode"] = custom.Mode.Value,
                            ["action"] = custom.Action,
                            ["window"] = custom.Window is { } w ? $"{w.Index}.{w.Generation}" : null,
                            ["group"] = custom.Group?.Value,
                            ["output"] = custom.Output.Value,
                            ["revision"] = custom.Revision,
                            ["instance"] = custom.Instance,
                            ["request"] = custom.Request,
                        },
                    },
                };
            default:
                throw new InvalidOperationException($"{at}: no message the fixtures have: {message.MsgCase}");
        }
    }

    // A refusal as the fixtures write it: "shader" only when it names a shader (version 4).
    static JsonNode Refused(W.RefusedDeclaration d)
    {
        var refused = new JsonObject
        {
            ["kind"] = Screaming(d.Kind.ToString()),
            ["reason"] = d.HasReason ? Screaming(d.Reason.ToString()) : null,
            ["index"] = d.Index,
            ["slot"] = d.Slot?.Value,
            ["image"] = !d.Image.IsEmpty,
            ["declared_id"] = d.HasDeclaredId ? d.DeclaredId : null,
        };
        if (!d.Shader.IsEmpty) refused["shader"] = true;
        return refused;
    }

    [Theory]
    [MemberData(nameof(ToPolicyWithFrames))]
    public void TheHostReadsTheFramesToThePolicyAsTheFixtureExpects(string name)
    {
        var fixture = Fixture(name);
        var expects = fixture.GetProperty("expect").EnumerateArray().ToList();
        var messages = Messages(fixture).Cast<W.ToPolicy>().ToList();
        Assert.Equal(expects.Count, messages.Count);
        for (int n = 0; n < messages.Count; n++)
        {
            string at = $"{name} frame {n}";
            var expected = JsonNode.Parse(expects[n].GetRawText());
            // An error is kokeWM's reading of the frame: the host drops the message (an event).
            var wanted = expected is JsonObject { } o && o.ContainsKey("error") ? null : expected;
            var read = Read(messages[n], at);
            Assert.True(JsonNode.DeepEquals(wanted, read), $"{at}: expected {wanted?.ToJsonString()}, got {read?.ToJsonString()}");
        }
    }

    /// <summary>
    /// Sample 6: the host reads each Custom action of overview-custom as the SDK's event the
    /// fixture expects, and the SDK's answer to it (Close() or Choose(), as the next frame's kind)
    /// is the next frame's OverviewCommand: the instance and the request go back unchanged.
    /// </summary>
    [Fact]
    public void AnOverviewCustomIsReadAndAnsweredAsTheFixtureHolds()
    {
        var fixture = Fixture("overview-custom");
        Assert.True(BothWays(fixture));
        var messages = Messages(fixture).ToList();
        var expects = fixture.GetProperty("expect").EnumerateArray().ToList();
        Assert.Equal(4, messages.Count);
        for (int n = 0; n < messages.Count; n += 2)
        {
            string at = $"overview-custom frame {n}";
            var asked = Assert.IsType<W.ToPolicy>(messages[n]);
            var expected = JsonNode.Parse(expects[n].GetRawText());
            var read = Read(asked, at);
            Assert.True(JsonNode.DeepEquals(expected, read), $"{at}: expected {expected?.ToJsonString()}, got {read?.ToJsonString()}");
            var custom = Assert.IsType<Sdk.Event.OverviewCustom>(WireMapping.ToSdk(asked.Event));
            var answer = Assert.Single(Assert.IsType<W.FromPolicy>(messages[n + 1]).Commands.Commands_);
            var sdk = answer.Overview.KindCase == W.OverviewCommand.KindOneofCase.Close ? custom.Close() : custom.Choose();
            Assert.Equal(answer, WireMapping.ToWire(sdk));
        }
    }

    /// <summary>Sample 9: ui-shader-fill's nodes name the UI_FILL shader of shader-sample (its key reused), and fill it both ways.</summary>
    [Fact]
    public void TheUiShaderFillSampleReusesTheUiFillShadersKey()
    {
        var uiFill = Messages(Fixture("shader-sample")).Cast<W.FromPolicy>()
            .Select(m => m.DeclareShader)
            .First(d => d is not null && d.Kind == W.ShaderKind.UiFill);
        var decoration = Assert.Single(Assert.Single(Messages(Fixture("ui-shader-fill")).Cast<W.FromPolicy>()).Commands.Commands_).UiDeclare.Decoration;
        var fills = new[] { decoration.Root.Style.Fill.ShaderFill, decoration.Root.Children[1].Style.Fill.ShaderFill };
        Assert.All(fills, f => Assert.Equal(uiFill.Key, f.Key));
        Assert.Equal([false, true], fills.Select(f => f.Animated));
        var shader = Sdk.Shaders.Shader.FromSpirv(uiFill.Spirv.Span, Sdk.Shaders.ShaderKind.UiFill);
        Assert.Equal(uiFill.Key, ByteString.CopyFrom([.. shader.Key.Bytes]));
    }

    /// <summary>
    /// Sample 10: in a session of version 3, the host sends the policy's UiDeclare, and neither its
    /// DeclareEffect nor its rules of version 4 (the OPEN rule left out, the CLOSE rule without its
    /// user_effect), warning of each kind once.
    /// </summary>
    [Fact]
    public void AVersion3SessionSendsNoEffectAndItsRulesWithoutVersion4sParts()
    {
        var fixture = Fixture("tier3-session-tier4");
        Assert.Equal(3, fixture.GetProperty("version").GetInt32());
        var log = new StringWriter();
        var gate = new TierGate(3, log, "host");
        var frames = Messages(fixture).Cast<W.FromPolicy>().ToList();
        var first = frames[0].Commands.Commands_;
        Assert.Equal([first[1], new W.Command { SetAnimationRules = new W.SetAnimationRules() }], gate.Commands(first));
        var second = gate.Commands(frames[1].Commands.Commands_);
        var rule = Assert.Single(Assert.Single(second).SetAnimationRules.Rules);
        Assert.Null(rule.Spec.UserEffect);
        Assert.Equal(W.Effect.Fade, rule.Spec.Effect);
        Assert.Null(gate.Shader(frames[2].DeclareShader));
        Assert.Equal(3, log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries).Length);
        var four = new TierGate(4, TextWriter.Null, "host");
        Assert.Equal(first, four.Commands(first));
        Assert.Same(frames[2].DeclareShader, four.Shader(frames[2].DeclareShader));
    }

    // commands-frame-edge.json's batch, whose last effect's code is `last` bytes long.
    static W.FromPolicy Edge(JsonElement recipe, int last)
    {
        int effects = recipe.GetProperty("effects").GetInt32(), code = recipe.GetProperty("code_bytes").GetInt32();
        var batch = new W.Commands();
        for (int n = 1; n <= effects; n++)
        {
            var frame = new W.IrProgram { Code = ByteString.CopyFrom(new byte[n == effects ? last : code]) };
            batch.Commands_.Add(new W.Command
            {
                DeclareEffect = new W.DeclareEffect
                {
                    Id = new W.EffectId { Value = (uint)n },
                    Body = new W.EffectBody
                    {
                        Kinds = { W.EffectKind.Open },
                        Cases = { new W.EffectCase { Start = new W.IrProgram(), Frame = frame } },
                        Input = W.EffectInput.Window,
                    },
                },
            });
        }
        return new W.FromPolicy { Commands = batch };
    }

    /// <summary>
    /// Sample 13 (CX3-10): a batch of effects of exactly 1 MiB is the same bytes as koke-policy's
    /// and goes through the frame; one byte more is past the contract's frame: the writer refuses it
    /// (and the host's frame check throws before it, keeping the generation before).
    /// </summary>
    [Fact]
    public async Task ABatchOfEffectsOf1MiBFitsTheFrameAndOneByteMoreDoesNot()
    {
        var fixture = Fixture("commands-frame-edge");
        var recipe = fixture.GetProperty("recipe");
        var lengths = recipe.GetProperty("last_code_bytes").EnumerateArray().Select(l => l.GetInt32()).ToList();
        var expects = fixture.GetProperty("expect").EnumerateArray().ToList();
        Assert.Equal(lengths.Count, expects.Count);
        for (int n = 0; n < lengths.Count; n++)
        {
            var message = Edge(recipe, lengths[n]);
            var body = message.ToByteArray();
            Assert.Equal(expects[n].GetProperty("body_bytes").GetInt32(), body.Length);
            Assert.Equal(expects[n].GetProperty("sha256").GetString(), Convert.ToHexStringLower(SHA256.HashData(body)));
            var written = new MemoryStream();
            var write = new FrameWriter(written).WriteFrameAsync(message).AsTask();
            if (expects[n].GetProperty("read").GetBoolean())
            {
                await write;
                var read = await new FrameReader(new MemoryStream(written.ToArray())).ReadFrameAsync();
                Assert.Equal(message, W.FromPolicy.Parser.ParseFrom(read!.Value.Span));
            }
            else
            {
                var refused = await Assert.ThrowsAsync<WireException>(() => write);
                Assert.Equal(WireError.FrameTooLarge, refused.Error);
                Assert.True(body.Length > Frames.DefaultMaxFrame);
            }
        }
    }
}
