// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Wire;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The wire fixtures of version 2 (m4-stage2-freeze 8): proto/kokewm/policy/v1/testdata/tier2,
/// which koke-policy's tests read too (tests/tier2_fixtures.rs describes the format). Each
/// fixture's .frames are its JSON frames as Google.Protobuf writes them (KOKE_REGEN=1 writes
/// them); the host plays the frames to the policy as the fixture expects.
/// </summary>
public class Tier2FixtureTests
{
    static string Folder => Path.Combine(AppContext.BaseDirectory, "tier2");

    // Where the fixtures are in the repository, for KOKE_REGEN=1.
    static string SourceFolder([CallerFilePath] string here = "") =>
        Path.GetFullPath(Path.Combine(Path.GetDirectoryName(here)!, "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier2"));

    static JsonElement Fixture(string name) =>
        JsonDocument.Parse(File.ReadAllText(Path.Combine(Folder, name + ".json"))).RootElement.Clone();

    static IEnumerable<string> Names() =>
        Directory.GetFiles(Folder, "*.json").Select(f => Path.GetFileNameWithoutExtension(f)).Order(StringComparer.Ordinal);

    public static TheoryData<string> WithFrames() => [.. Names().Where(n => Fixture(n).TryGetProperty("frames", out _))];

    public static TheoryData<string> ToPolicyWithFrames() =>
        [.. Names().Where(n => Fixture(n).TryGetProperty("frames", out _) && Fixture(n).GetProperty("direction").GetString() == "to_policy")];

    [Fact]
    public void TheFixturesAreTheOnesTheFreezeNames()
    {
        Assert.Equal(
            ["empty-parts", "focus-cleared", "frame-1mib", "reconnect-serial", "remove-and-update", "resync-twice-from-policy",
             "resync-twice-to-policy", "stalled-reader", "unknown-enum-from-policy", "unknown-enum-to-policy", "unspecified-effect"],
            Names());
    }

    // The JSON frames of `fixture` as they go on the wire, cut short as it says.
    static byte[] WireOf(JsonElement fixture)
    {
        var stream = new MemoryStream();
        bool toPolicy = fixture.GetProperty("direction").GetString() == "to_policy";
        foreach (var frame in fixture.GetProperty("frames").EnumerateArray())
        {
            IMessage message = toPolicy
                ? JsonParser.Default.Parse<ToPolicy>(frame.GetRawText())
                : JsonParser.Default.Parse<FromPolicy>(frame.GetRawText());
            message.WriteDelimitedTo(stream);
        }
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

    // The world as the fixtures write it (tests/tier2_fixtures.rs: a Summary).
    static JsonNode? Summary(World? world) => world is null ? null : new JsonObject
    {
        ["serial"] = world.Serial,
        ["outputs"] = new JsonArray([.. world.Outputs.Select(o => (JsonNode)o.Id.Value)]),
        ["windows"] = new JsonArray([.. world.Windows.Select(w => (JsonNode)new JsonObject { ["id"] = IdText(w.Id), ["title"] = w.Title })]),
        ["stack"] = new JsonArray([.. world.Stack.Select(id => (JsonNode)IdText(id))]),
        ["focus"] = world.WindowFocus is { } focus ? IdText(focus) : null,
        ["keyboard"] = world.KeyboardOwnerKind.ToString().ToUpperInvariant(),
        ["groups"] = new JsonArray([.. world.Groups.Select(g => (JsonNode)g.Id.Value)]),
    };

    static string IdText(PolicyWindowId id) => $"{id.Index}.{id.Generation}";

    static void Same(JsonNode? expected, JsonNode? actual, string at) =>
        Assert.True(JsonNode.DeepEquals(expected, actual), $"{at}: expected {expected?.ToJsonString()}, got {actual?.ToJsonString()}");

    [Theory]
    [MemberData(nameof(ToPolicyWithFrames))]
    public async Task TheHostHoldsTheWorldTheFixtureExpects(string name)
    {
        var fixture = Fixture(name);
        var reader = new FrameReader(new MemoryStream(File.ReadAllBytes(Path.Combine(Folder, name + ".frames"))));
        var replica = new WorldReplica();
        int n = 0;
        foreach (var expect in fixture.GetProperty("expect").EnumerateArray())
        {
            string at = $"{name} frame {n++}";
            if (expect.TryGetProperty("incomplete", out _))
            {
                var ended = await Assert.ThrowsAsync<WireException>(async () => await reader.ReadFrameAsync());
                Assert.Equal(WireError.UnexpectedEof, ended.Error);
                continue;
            }
            var body = await reader.ReadFrameAsync() ?? throw new InvalidOperationException($"{at}: the stream ends before it");
            var message = ToPolicy.Parser.ParseFrom(body.Span);
            var (follow, refused) = message.MsgCase switch
            {
                ToPolicy.MsgOneofCase.Welcome => (replica.Welcome(), null),
                ToPolicy.MsgOneofCase.FullState => (replica.Full(message.FullState), null),
                ToPolicy.MsgOneofCase.WorldDelta => replica.Delta(message.WorldDelta),
                _ => throw new InvalidOperationException($"{at}: no message of the world: {message.MsgCase}"),
            };
            Assert.Equal(expect.GetProperty("follow").GetString(), follow.ToString().ToLowerInvariant());
            Assert.Equal(expect.TryGetProperty("refused", out var why) ? why.GetString() : null, refused);
            Same(JsonNode.Parse(expect.GetProperty("world").GetRawText()), Summary(replica.World), at);
        }
        if (!fixture.GetProperty("expect").EnumerateArray().Any(e => e.TryGetProperty("incomplete", out _)))
            Assert.Null(await reader.ReadFrameAsync());
    }

    // The whole World of frame-1mib.json's recipe, whose last title is `last` bytes long.
    static ToPolicy RecipeWorld(int windows, int title, int last)
    {
        var world = new World { Serial = 1, KeyboardOwnerKind = OwnerKind.None };
        for (uint index = 1; index <= windows; index++)
        {
            world.Windows.Add(new WindowInfo
            {
                Id = new PolicyWindowId { Index = index },
                Title = new string('x', index == windows ? last : title),
                Rect = new Rect { Width = 640, Height = 480 },
                State = WindowState.Normal,
            });
        }
        return new ToPolicy { FullState = world };
    }

    /// <summary>A body of exactly 1 MiB is read; one byte more is refused by the writer and by the reader.</summary>
    [Fact]
    public async Task AFrameOf1MiBIsReadAndOneByteMoreIsNot()
    {
        var fixture = Fixture("frame-1mib");
        var recipe = fixture.GetProperty("recipe");
        var expects = fixture.GetProperty("expect").EnumerateArray().ToList();
        var lasts = recipe.GetProperty("last_title_bytes").EnumerateArray().Select(l => l.GetInt32()).ToList();
        Assert.Equal(expects.Count, lasts.Count);
        foreach (var (last, expect) in lasts.Zip(expects))
        {
            var message = RecipeWorld(recipe.GetProperty("windows").GetInt32(), recipe.GetProperty("title_bytes").GetInt32(), last);
            var body = message.ToByteArray();
            Assert.Equal(expect.GetProperty("body_bytes").GetInt32(), body.Length);
            Assert.Equal(expect.GetProperty("sha256").GetString(), Convert.ToHexStringLower(SHA256.HashData(body)));
            var framed = FrameBytes.Of(message);
            var written = new MemoryStream();
            var reader = new FrameReader(new MemoryStream(framed));
            if (expect.GetProperty("read").GetBoolean())
            {
                await new FrameWriter(written).WriteFrameAsync(message);
                Assert.Equal(framed, written.ToArray());
                Assert.Equal(body, (await reader.ReadFrameAsync())!.Value.ToArray());
            }
            else
            {
                var refused = await Assert.ThrowsAsync<WireException>(async () => await new FrameWriter(written).WriteFrameAsync(message));
                Assert.Equal(WireError.FrameTooLarge, refused.Error);
                var unread = await Assert.ThrowsAsync<WireException>(async () => await reader.ReadFrameAsync());
                Assert.Equal(WireError.FrameTooLarge, unread.Error);
            }
        }
    }
}
