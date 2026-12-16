// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using System.Text.Json;
using Google.Protobuf;
using Koke.Policy.Host;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The wire fixtures of version 5 (m8-stage5-freeze 4; the drafts of step K1 and F's
/// unknown-enum-from-policy-tier5, whose frames kokeWM drops whole but the last):
/// proto/kokewm/policy/v1/testdata/tier5, which koke-policy's tests read too
/// (tests/tier5_fixtures.rs describes the format; "version" absent: 5). Each fixture's .frames
/// are its JSON frames as Google.Protobuf writes them (KOKE_REGEN=1 writes them). Each command
/// from the policy is of the version its expectation names, as the host judges it (TierGate),
/// and the host strips the samples for the sessions the fixtures name: mixed-tier4-tier5's
/// commands as sessions of versions 5, 4 and 3 get them, and stripped-for-tier4 as a session of
/// version 4 gets the commands of text-shadows, cursor-live and overview-send, and cursor-turning's
/// without its bindings' chases and spin backs (judgment-log 132.4). A fixture of
/// "direction": "both" holds each frame as {"to_policy": ...} or {"from_policy": ...}.
/// </summary>
public class Tier5FixtureTests
{
    static string Folder => Path.Combine(AppContext.BaseDirectory, "tier5");

    // Where the fixtures are in the repository, for KOKE_REGEN=1.
    static string SourceFolder([CallerFilePath] string here = "") =>
        Path.GetFullPath(Path.Combine(Path.GetDirectoryName(here)!, "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier5"));

    static JsonElement Fixture(string name) =>
        JsonDocument.Parse(File.ReadAllText(Path.Combine(Folder, name + ".json"))).RootElement.Clone();

    static IEnumerable<string> Names() =>
        Directory.GetFiles(Folder, "*.json").Select(f => Path.GetFileNameWithoutExtension(f)).Order(StringComparer.Ordinal);

    public static TheoryData<string> All() => [.. Names()];

    [Fact]
    public void TheFixturesAreTheOnesTheFreezeNames()
    {
        Assert.Equal(["cursor-live", "cursor-turning", "mixed-tier4-tier5", "overview-send", "stripped-for-tier4", "text-shadows", "unknown-enum-from-policy-tier5"], Names());
    }

    static IEnumerable<IMessage> Messages(JsonElement fixture)
    {
        string direction = fixture.GetProperty("direction").GetString()!;
        foreach (var frame in fixture.GetProperty("frames").EnumerateArray())
        {
            if (direction == "both")
            {
                yield return frame.TryGetProperty("to_policy", out var to)
                    ? JsonParser.Default.Parse<W.ToPolicy>(to.GetRawText())
                    : JsonParser.Default.Parse<W.FromPolicy>(frame.GetProperty("from_policy").GetRawText());
                continue;
            }
            yield return direction == "to_policy"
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

    /// <summary>The C# wire writes each fixture's JSON frames as the bytes Rust reads (K1 wrote them with protoc's descriptor).</summary>
    [Theory]
    [MemberData(nameof(All))]
    public void TheFramesAreTheJsonFramesOnTheWire(string name)
    {
        var made = WireOf(Fixture(name));
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1")
            File.WriteAllBytes(Path.Combine(SourceFolder(), name + ".frames"), made);
        Assert.Equal(made, File.ReadAllBytes(Path.Combine(Folder, name + ".frames")));
        var read = new List<IMessage>();
        var stream = new MemoryStream(made);
        foreach (var message in Messages(Fixture(name)))
            read.Add(message is W.ToPolicy ? W.ToPolicy.Parser.ParseDelimitedFrom(stream) : W.FromPolicy.Parser.ParseDelimitedFrom(stream));
        Assert.Equal(Messages(Fixture(name)), read);
        Assert.Equal(stream.Length, stream.Position);
    }

    // Each frame from the policy's commands that kokeWM reads, with its expectation (not a frame
    // it drops whole: an "error", as unknown-enum-from-policy-tier5's values no version has).
    static IEnumerable<(string At, List<W.Command> Commands, JsonElement Expect)> PolicyFrames(string name)
    {
        var fixture = Fixture(name);
        var expects = fixture.GetProperty("expect").EnumerateArray().ToList();
        int n = 0;
        foreach (var message in Messages(fixture))
        {
            if (message is W.FromPolicy { Commands: { } commands } && !expects[n].TryGetProperty("error", out _))
                yield return ($"{name} frame {n}", [.. commands.Commands_], expects[n]);
            n++;
        }
    }

    /// <summary>Each command from the policy is of the version the fixture expects of it (the host's TierGate.VersionOf, as koke-policy's Command::version).</summary>
    [Theory]
    [MemberData(nameof(All))]
    public void EachCommandIsOfTheVersionTheFixtureExpects(string name)
    {
        foreach (var (at, commands, expect) in PolicyFrames(name))
        {
            var versions = expect.GetProperty("versions").EnumerateArray().Select(v => v.GetUInt32()).ToList();
            Assert.True(versions.SequenceEqual(commands.Select(TierGate.VersionOf)), $"{at}: {string.Join(", ", commands.Select(TierGate.VersionOf))}");
        }
    }

    static uint SessionOf(JsonElement fixture, JsonElement expect) =>
        expect.TryGetProperty("session", out var session) ? session.GetUInt32()
        : fixture.TryGetProperty("version", out var version) ? version.GetUInt32() : 5;

    /// <summary>
    /// mixed-tier4-tier5 (J-8438): the commands the policy decided go to a session of version 5
    /// as they are; to one of version 4 as the stripped frame of version 4 (the shader fills
    /// stay, the parts of version 5 go), never as they are (the frame kokeWM refuses whole); to
    /// one of version 3 as the stripped frame of version 3 (the fills go too). Each kind is
    /// warned of once for each version's parts it goes without.
    /// </summary>
    [Fact]
    public void TheMixedCommandsGoToEachSessionAsTheFixtureHoldsThem()
    {
        var fixture = Fixture("mixed-tier4-tier5");
        var frames = PolicyFrames("mixed-tier4-tier5").ToList();
        Assert.Equal([5u, 4u, 4u, 3u], frames.Select(f => SessionOf(fixture, f.Expect)));
        var decided = frames[0].Commands;
        Assert.Equal(decided, frames[1].Commands);
        var gated = new Dictionary<uint, (List<W.Command> Sent, string[] Warned)>();
        foreach (uint session in new uint[] { 5, 4, 3 })
        {
            var log = new StringWriter();
            gated[session] = (new TierGate(session, log, "host").Commands(decided), log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries));
        }
        Assert.Equal(decided, gated[5].Sent);
        Assert.Empty(gated[5].Warned);
        Assert.Equal(frames[2].Commands, gated[4].Sent);
        Assert.NotEqual(decided, gated[4].Sent);
        Assert.Equal(2, gated[4].Warned.Length);
        Assert.Equal(frames[3].Commands, gated[3].Sent);
        Assert.Equal(4, gated[3].Warned.Length);
    }

    /// <summary>
    /// stripped-for-tier4 (J-8419): a session of version 4 gets the commands of text-shadows,
    /// cursor-live and overview-send without their parts of version 5, each command still there;
    /// one of version 5 gets them as they are.
    /// </summary>
    [Fact]
    public void AVersion4SessionGetsTheSamplesAsStrippedForTier4HoldsThem()
    {
        List<W.Command> samples =
        [
            .. PolicyFrames("text-shadows").SelectMany(f => f.Commands),
            .. PolicyFrames("cursor-live").SelectMany(f => f.Commands),
            .. PolicyFrames("overview-send").SelectMany(f => f.Commands),
        ];
        var stripped = Assert.Single(PolicyFrames("stripped-for-tier4")).Commands;
        var log = new StringWriter();
        Assert.Equal(stripped, new TierGate(4, log, "host").Commands(samples));
        Assert.Equal(4, log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries).Length);
        Assert.Equal(samples, new TierGate(5, TextWriter.Null, "host").Commands(samples));
    }

    /// <summary>
    /// cursor-turning (m8-stage5-freeze 1.5, 2; judgment-log 132.2's J-9047): a session of
    /// version 4 gets both cursors at rest, each command still there and of version 3, without a
    /// binding that has a chase, a spin back or milliseconds per degree (the live cursor's ANGLE
    /// binding and the cursor at rest's PRESS X go whole: the second only by its chase), warned of
    /// once; one of version 5 gets them as they are.
    /// </summary>
    [Fact]
    public void AVersion4SessionGetsCursorTurningWithoutItsTurningBindings()
    {
        var frames = PolicyFrames("cursor-turning").ToList();
        List<W.Command> decided = [.. frames[0].Commands, .. frames[1].Commands];
        Assert.All(decided, c => Assert.Single(c.DeclareCursor.Look.Tree.Bindings));
        var log = new StringWriter();
        var sent = new TierGate(4, log, "host").Commands(decided);
        Assert.Equal(decided.Count, sent.Count);
        Assert.All(sent, c =>
        {
            Assert.Null(c.DeclareCursor.Live);
            Assert.Empty(c.DeclareCursor.Look.Tree.Bindings);
            Assert.Equal(3u, TierGate.VersionOf(c));
        });
        Assert.Equal([1u, 2u], sent.Select(c => c.DeclareCursor.Id.Value));
        Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries));
        Assert.Equal(decided, new TierGate(5, TextWriter.Null, "host").Commands(decided));
    }

    /// <summary>
    /// overview-send's frame to the policy: a WindowChanged{INTERACTIVE} that names the mode whose
    /// send moved the window (version 5's field, which kokeWM leaves out of a session of a lower
    /// version); the host hears it in every version and reads it as the SDK's window change, its
    /// mode the SDK's <c>WindowChanged.Overview</c> (W-O's O3).
    /// </summary>
    [Fact]
    public void TheHostReadsASendsWindowChange()
    {
        var told = Assert.Single(Messages(Fixture("overview-send")).OfType<W.ToPolicy>()).Event;
        Assert.Equal((W.ChangeReason.Interactive, 1u), (told.WindowChanged.Reason, told.WindowChanged.Overview.Value));
        foreach (uint session in new uint[] { 2, 3, 4, 5 })
            Assert.True(new TierGate(session, TextWriter.Null, "host").Hears(told));
        var changed = Assert.IsType<Sdk.Event.WindowChanged>(WireMapping.ToSdk(told));
        Assert.Equal(Sdk.ChangeReason.Interactive, changed.Reason);
        Assert.Equal(5u, changed.Window.Id.Index);
        Assert.Equal(new Sdk.Overview.OverviewModeId(1), changed.Overview);
    }
}
