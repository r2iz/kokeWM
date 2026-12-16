// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Wire;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The wire fixtures of version 3 (m6-stage3-freeze 4): proto/kokewm/policy/v1/testdata/tier3,
/// which koke-policy's tests read too (tests/tier3_fixtures.rs describes the format). Each
/// fixture's .frames are its JSON frames as Google.Protobuf writes them (KOKE_REGEN=1 writes
/// them). The host reads the frames to the policy as the SDK's types the fixture expects; every
/// UI command and decoration cursor of the frames from the policy is the SDK's to write: read into the SDK's types and
/// written again, it is the same message. What kokeWM makes of the frames from the policy is
/// koke-policy's to check; of those, only the version 2 session's is the host's too (it sends no
/// UI command and no image there).
/// </summary>
public class Tier3FixtureTests
{
    static string Folder => Path.Combine(AppContext.BaseDirectory, "tier3");

    // Where the fixtures are in the repository, for KOKE_REGEN=1.
    static string SourceFolder([CallerFilePath] string here = "") =>
        Path.GetFullPath(Path.Combine(Path.GetDirectoryName(here)!, "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier3"));

    static JsonElement Fixture(string name) =>
        JsonDocument.Parse(File.ReadAllText(Path.Combine(Folder, name + ".json"))).RootElement.Clone();

    static IEnumerable<string> Names() =>
        Directory.GetFiles(Folder, "*.json").Select(f => Path.GetFileNameWithoutExtension(f)).Order(StringComparer.Ordinal);

    static bool ToPolicy(JsonElement fixture) => fixture.GetProperty("direction").GetString() == "to_policy";

    public static TheoryData<string> WithFrames() => [.. Names().Where(n => Fixture(n).TryGetProperty("frames", out _))];

    public static TheoryData<string> ToPolicyWithFrames() => [.. Names().Where(n => Fixture(n).TryGetProperty("frames", out _) && ToPolicy(Fixture(n)))];

    public static TheoryData<string> FromPolicyWithFrames() => [.. Names().Where(n => Fixture(n).TryGetProperty("frames", out _) && !ToPolicy(Fixture(n)))];

    [Fact]
    public void TheFixturesAreTheOnesTheFreezeNames()
    {
        Assert.Equal(
            ["declare-cursor", "declare-image", "tier2-session-tier3", "toplevel-answers", "toplevel-requests", "ui-animation",
             "ui-declare-default", "ui-depth", "ui-events", "ui-frame-1mib", "ui-limits", "ui-non-finite", "ui-patch-atomic",
             "ui-patch-ops", "ui-rebuild-answer", "ui-rebuild-from-policy", "ui-rebuild-to-policy", "ui-redeclare", "ui-rich-paint",
             "ui-state-revision", "ui-state-space", "ui-update-node", "unknown-enum-from-policy-tier3", "unknown-enum-to-policy-tier3",
             "welcome-ui-limits"],
            Names());
    }

    static IEnumerable<IMessage> Messages(JsonElement fixture)
    {
        bool toPolicy = ToPolicy(fixture);
        foreach (var frame in fixture.GetProperty("frames").EnumerateArray())
        {
            yield return toPolicy
                ? JsonParser.Default.Parse<W.ToPolicy>(frame.GetRawText())
                : JsonParser.Default.Parse<W.FromPolicy>(frame.GetRawText());
        }
    }

    // The JSON frames of `fixture` as they go on the wire, cut short as it says.
    static byte[] WireOf(JsonElement fixture)
    {
        var stream = new MemoryStream();
        foreach (var message in Messages(fixture)) message.WriteDelimitedTo(stream);
        var bytes = stream.ToArray();
        int cut = fixture.TryGetProperty("cut", out var c) ? c.GetInt32() : 0;
        return bytes[..^cut];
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

    static string IdText(Sdk.WindowId id) => $"{id.Index}.{id.Generation}";

    // What the host reads of a frame to the policy, as the fixtures write it
    // (tests/tier3_fixtures.rs).
    static JsonNode? Read(W.ToPolicy message, string at)
    {
        switch (message.MsgCase)
        {
            case W.ToPolicy.MsgOneofCase.Welcome:
                var welcome = new JsonObject { ["welcome"] = message.Welcome.ProtocolVersion };
                // The nodes a slot takes, as the host reads them (sample 23); none said, none read.
                if (message.Welcome.UiLimits is not null) welcome["max_nodes"] = WireMapping.NodeLimitOf(message.Welcome);
                return welcome;
            case W.ToPolicy.MsgOneofCase.FullState:
                return new JsonObject
                {
                    ["world"] = new JsonObject { ["windows"] = message.FullState.Windows.Count, ["outputs"] = message.FullState.Outputs.Count },
                };
            case W.ToPolicy.MsgOneofCase.Request:
                var toplevel = Assert.IsType<Sdk.Request.Toplevel>(WireMapping.ToSdk(message.Request));
                var (action, value, output) = toplevel.Action switch
                {
                    Sdk.ToplevelAction.Activate => ("activate", (bool?)null, (Sdk.OutputId?)null),
                    Sdk.ToplevelAction.Close => ("close", null, null),
                    Sdk.ToplevelAction.SetMinimized m => ("set_minimized", m.Minimized, null),
                    Sdk.ToplevelAction.SetMaximized m => ("set_maximized", m.Maximized, null),
                    Sdk.ToplevelAction.SetFullscreen f => ("set_fullscreen", f.Fullscreen, f.Output),
                    _ => throw new InvalidOperationException($"{at}: {toplevel.Action}"),
                };
                return new JsonObject
                {
                    ["request"] = new JsonObject
                    {
                        ["seq"] = message.Request.Seq,
                        ["kind"] = "toplevel",
                        ["window"] = IdText(toplevel.Id),
                        ["action"] = action,
                        ["value"] = value,
                        ["output"] = output?.Value,
                    },
                };
            case W.ToPolicy.MsgOneofCase.Event:
                return WireMapping.ToSdk(message.Event) switch
                {
                    // The fixtures say why kokeWM's reading drops it; the host drops it all the same.
                    null => null,
                    Sdk.Event.UiClicked c => Told("ui", new JsonObject
                    {
                        ["slot"] = c.Slot.Value,
                        ["window"] = IdText(c.Window),
                        ["node"] = c.Node.Value,
                        ["button"] = c.Button,
                        ["revision"] = c.Revision,
                    }),
                    Sdk.Event.UiStateNotice n => Told("ui_state", new JsonObject
                    {
                        ["slot"] = n.Slot.Value,
                        ["window"] = IdText(n.Window),
                        ["atoms"] = new JsonArray([.. n.Atoms.Select(a => (JsonNode)a)]),
                        ["revision"] = n.Revision,
                        ["rebuild_id"] = n.RebuildId,
                    }),
                    Sdk.Event.ImagesEvicted e => Told("images_evicted", e.Keys.Count),
                    Sdk.Event.DeclarationsRefused r => Told("declarations_refused", new JsonArray([.. r.Declarations.Select(d => (JsonNode)new JsonObject
                    {
                        ["kind"] = d.Kind.ToString().ToUpperInvariant(),
                        ["reason"] = d.Reason is { } reason ? Screaming(reason.ToString()) : null,
                        ["index"] = d.Index,
                        ["slot"] = d.Slot?.Value,
                        ["image"] = d.Image is not null,
                    })])),
                    var other => throw new InvalidOperationException($"{at}: {other}"),
                };
            default:
                throw new InvalidOperationException($"{at}: no message the fixtures have: {message.MsgCase}");
        }
    }

    static JsonNode Told(string kind, JsonNode what) => new JsonObject { ["event"] = new JsonObject { [kind] = what } };

    // UnknownImage as UNKNOWN_IMAGE.
    static string Screaming(string name) => string.Concat(name.Select((c, i) => i > 0 && char.IsUpper(c) ? $"_{c}" : $"{char.ToUpperInvariant(c)}"));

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

    [Theory]
    [MemberData(nameof(FromPolicyWithFrames))]
    public void TheUiCommandsFromThePolicyAreTheSdksToWrite(string name)
    {
        int ui = 0;
        foreach (var message in Messages(Fixture(name)).Cast<W.FromPolicy>())
        {
            var commands = message.MsgCase switch
            {
                W.FromPolicy.MsgOneofCase.Commands => message.Commands.Commands_.ToList(),
                W.FromPolicy.MsgOneofCase.Answer => message.Answer.Along?.Commands_.ToList() ?? [],
                _ => [],
            };
            foreach (var command in commands.Where(c => TierGate.VersionOf(c) == 3))
            {
                Sdk.Command sdk;
                try
                {
                    sdk = UiWireReading.ToSdk(command);
                }
                catch (UiWireReading.Unrepresentable)
                {
                    // A mask of another length than the contract's: the SDK makes none.
                    continue;
                }
                Assert.Equal(command, WireMapping.ToWire(sdk));
                ui++;
            }
        }
        if (name is not ("declare-image" or "toplevel-answers")) Assert.NotEqual(0, ui);
    }

    /// <summary>
    /// Sample 12: in a session of version 2, the host sends the policy's SetGroup, and neither its
    /// UI declaration nor its image, warning of each kind once.
    /// </summary>
    [Fact]
    public void AVersion2SessionSendsNoUiCommandAndNoImage()
    {
        var fixture = Fixture("tier2-session-tier3");
        Assert.Equal(2, fixture.GetProperty("version").GetInt32());
        var log = new StringWriter();
        var gate = new TierGate(2, log, "host");
        var frames = Messages(fixture).Cast<W.FromPolicy>().ToList();
        var sent = gate.Commands(frames[0].Commands.Commands_);
        Assert.Equal([frames[0].Commands.Commands_[0]], sent);
        Assert.Null(gate.Image(frames[1].DeclareImage));
        Assert.Null(gate.Image(frames[1].DeclareImage));
        Assert.Equal(2, log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries).Length);
        var three = new TierGate(3, TextWriter.Null, "host");
        Assert.Equal(frames[0].Commands.Commands_, three.Commands(frames[0].Commands.Commands_));
        Assert.Same(frames[1].DeclareImage, three.Image(frames[1].DeclareImage));
    }
}
