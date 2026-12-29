// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Wire;
using Koke.Policy.Wire.V1;
using Sdk = Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

public class SessionTests
{
    const string Name = "koke-policy-test";

    // A welcome of the first stage unless the test says (the second's waits for the whole world).
    // The session's code is of every version: these tests speak [1, 3] (FirstToThird), the shapes
    // of the first stage among them, though the host speaks [2, 8] (k = 2: PolicySession.Speaks).
    static readonly ProtocolVersions FirstToThird = new(1, 3);

    static ToPolicy Welcome(uint version = 1) =>
        new() { Welcome = new Welcome { ProtocolVersion = version } };

    static ToPolicy Ping(ulong nonce) => new() { Ping = new Ping { Nonce = nonce } };

    static ToPolicy WorldAt(ulong serial) => new() { FullState = new World { Serial = serial } };

    static PolicyWindowId Id(uint index) => new() { Index = index, Generation = 1 };

    static ToPolicy Manage(ulong seq, uint window) => new()
    {
        Request = new Request { Seq = seq, BudgetMs = 100, Manage = new Manage { Id = Id(window), Hints = new ManageHints() } },
    };

    // The hello of a host that speaks stages 1 to 3.
    static FromPolicy HelloV1 => new() { Hello = new Hello { ProtocolVersion = 3, MinVersion = 1, HostName = Name } };

    static FromPolicy Pong(ulong nonce) => new() { Pong = new Pong { Nonce = nonce } };

    static async Task<(List<FromPolicy> Out, Exception? Error)> Run(RecordingPolicy policy, byte[] input)
    {
        var output = new MemoryStream();
        Exception? error = null;
        try
        {
            await new PolicySession(new TrickleStream(input), output, Hosts.Serving(policy, Name), Name, FirstToThird).RunAsync();
        }
        catch (Exception e)
        {
            error = e;
        }
        return (await FrameBytes.ReadAll(output.ToArray(), FromPolicy.Parser), error);
    }

    static Task<(List<FromPolicy> Out, Exception? Error)> Run(RecordingPolicy policy, params ToPolicy[] input) =>
        Run(policy, FrameBytes.Of(input));

    static Task<(List<FromPolicy> Out, Exception? Error)> Run(params ToPolicy[] input) =>
        Run(new RecordingPolicy(), input);

    [Fact]
    public async Task HelloComesFirstAndTheSessionEndsCleanlyWhenKokeWmCloses()
    {
        var (output, error) = await Run(Welcome());
        Assert.Null(error);
        Assert.Equal([HelloV1], output);
    }

    [Fact]
    public async Task EveryPingIsAnsweredWithItsNonce()
    {
        var (output, error) = await Run(Welcome(), Ping(7), Ping(8));
        Assert.Null(error);
        Assert.Equal([HelloV1, Pong(7), Pong(8)], output);
    }

    [Fact]
    public async Task ARequestIsAnsweredUnderItsSeqWithTheLatestWorld()
    {
        var policy = new RecordingPolicy();
        var (output, error) = await Run(policy, Welcome(), WorldAt(3), Manage(5, 1), WorldAt(4), Manage(6, 2));
        Assert.Null(error);
        Assert.Equal([
            HelloV1,
            new FromPolicy { Answer = new Answer { Seq = 5, Reply = RecordingPolicy.WirePlacedAt(1, 3) } },
            new FromPolicy { Answer = new Answer { Seq = 6, Reply = RecordingPolicy.WirePlacedAt(2, 4) } },
        ], output);
        Assert.Equal([3UL, 4UL], policy.Requests.Select(r => r.Serial));
    }

    [Fact]
    public async Task AnEventSendsCommandsOnlyWhenThePolicyHasSome()
    {
        var policy = new RecordingPolicy();
        var raise = new Command { Raise = Id(4) };
        policy.EventAnswers.Enqueue([]);
        policy.EventAnswers.Enqueue([new Sdk.Command.Raise(new Sdk.WindowId(4, 1))]);
        var mapped = new ToPolicy { Event = new Event { WindowMapped = new WindowInfo { Id = Id(4) } } };
        var unmapped = new ToPolicy { Event = new Event { WindowUnmapped = Id(4) } };
        var (output, error) = await Run(policy, Welcome(), WorldAt(9), unmapped, mapped);
        Assert.Null(error);
        Assert.Equal([HelloV1, new FromPolicy { Commands = new Commands { Commands_ = { raise } } }], output);
        Assert.Equal([(9UL, Told(unmapped)), (9UL, Told(mapped))], policy.Events);
    }

    [Fact]
    public async Task EachEventIsNotifiedWithTheWorldSentBeforeIt()
    {
        var policy = new RecordingPolicy();
        var mapped = new ToPolicy { Event = new Event { WindowMapped = new WindowInfo { Id = Id(4) } } };
        var focused = new ToPolicy { Event = new Event { FocusChanged = new FocusChanged { Id = Id(4) } } };
        var (_, error) = await Run(policy, Welcome(), WorldAt(1), mapped, WorldAt(2), focused, focused);
        Assert.Null(error);
        Assert.Equal([(1UL, Told(mapped)), (2UL, Told(focused)), (2UL, Told(focused))], policy.Events);
    }

    // An event as the policy is told it.
    static Sdk.Event Told(ToPolicy message) => WireMapping.ToSdk(message.Event)!;

    static Sdk.Command SdkBindModQ() =>
        new Sdk.Command.SetBindings([new Sdk.BindingDecl("Mod+Q", new Sdk.BindingAction.OnFocused(new Sdk.WindowAction.Close()), null)]);

    static Command BindModQ() => new()
    {
        SetBindings = new SetBindings
        {
            Bindings = { new BindingDecl { Spec = "Mod+Q", Action = new BindingAction { Focused = new WindowAction { Close = new Empty() } } } },
        },
    };

    [Fact]
    public async Task ThePolicysFirstCommandsGoRightAfterWelcome()
    {
        var policy = new RecordingPolicy { FirstCommands = [SdkBindModQ()] };
        var (output, error) = await Run(policy, Welcome(), WorldAt(1), Ping(4));
        Assert.Null(error);
        Assert.Equal([HelloV1, new FromPolicy { Commands = new Commands { Commands_ = { BindModQ() } } }, Pong(4)], output);
    }

    [Fact]
    public async Task ThePolicysFirstCommandsWaitForAWelcomeOfItsVersion()
    {
        var policy = new RecordingPolicy { FirstCommands = [SdkBindModQ()] };
        var (output, error) = await Run(policy, Welcome(4));
        Assert.IsType<SessionException>(error);
        Assert.Equal([HelloV1], output);
    }

    [Fact]
    public async Task TheCommandsAPolicyDecidesAlongWithAnAnswerGoAheadOfIt()
    {
        var policy = new RecordingPolicy();
        policy.AlongAnswers.Enqueue([SdkBindModQ()]);
        policy.AlongAnswers.Enqueue([]);
        var (output, error) = await Run(policy, Welcome(), WorldAt(3), Manage(5, 1), Manage(6, 2));
        Assert.Null(error);
        Assert.Equal([
            HelloV1,
            new FromPolicy { Commands = new Commands { Commands_ = { BindModQ() } } },
            new FromPolicy { Answer = new Answer { Seq = 5, Reply = RecordingPolicy.WirePlacedAt(1, 3) } },
            new FromPolicy { Answer = new Answer { Seq = 6, Reply = RecordingPolicy.WirePlacedAt(2, 3) } },
        ], output);
    }

    // A session whose host speaks `versions`, and the version its built-in policy was started at.
    static async Task<(List<FromPolicy> Out, Exception? Error, uint? Stage)> RunSpeaking(ProtocolVersions versions, params ToPolicy[] input)
    {
        var output = new MemoryStream();
        uint? stage = null;
        var policy = new RecordingPolicy();
        var serving = new GenerationalPolicy(context =>
        {
            stage = context.ProtocolVersion;
            return policy;
        }, new GenerationLoader(), null, TimeProvider.System, TextWriter.Null, Name, long.MaxValue);
        Exception? error = null;
        try
        {
            await new PolicySession(new TrickleStream(FrameBytes.Of(input)), output, serving, Name, versions).RunAsync();
        }
        catch (Exception e)
        {
            error = e;
        }
        return (await FrameBytes.ReadAll(output.ToArray(), FromPolicy.Parser), error, stage);
    }

    /// <summary>
    /// ADR-022 decision 5 (m4-plan V8): World.pointer is deprecated in the schema, and the
    /// generated code marks it obsolete (only the first stage's mapping may name it).
    /// </summary>
    [Fact]
    public void TheWorldsPointerIsObsolete()
    {
        var pointer = typeof(World).GetProperty("Pointer");
        Assert.NotNull(pointer);
        Assert.Single(pointer.GetCustomAttributes(typeof(ObsoleteAttribute), false));
    }

    /// <summary>
    /// ADR-022 decision 4's table (k = 2): M6's host spoke [2, 3], M7's [2, 4] (J-6272), M8's
    /// [2, 5] (m8-stage5-freeze 2, 6.1), and the host speaks [2, 6] as of stage 6,
    /// [2, 7] as of stage 7 and [2, 8] as of stage 8.
    /// </summary>
    [Fact]
    public void TheHostSpeaksVersions2To8()
    {
        Assert.Equal(new ProtocolVersions(2, 8), PolicySession.Speaks);
    }

    /// <summary>
    /// m8-stage5-freeze 6.1: the shipped host's Hello (8, 2) meets each kokeWM at the highest
    /// stage they share (M6's 3, M7's 4, M8's 5, and 2 for one of M4 and M5b), and its policy
    /// starts at it; a Welcome of a stage it does not speak (1, 9) ends the session after Hello.
    /// </summary>
    [Theory]
    [InlineData(2u, true)]
    [InlineData(3u, true)]
    [InlineData(4u, true)]
    [InlineData(5u, true)]
    [InlineData(1u, false)]
    [InlineData(6u, true)]
    [InlineData(7u, true)]
    [InlineData(8u, true)]
    [InlineData(9u, false)]
    public async Task TheShippedHostMeetsEachKokeWmAtTheStageItWelcomes(uint chosen, bool speaks)
    {
        var (output, error, stage) = await RunSpeaking(PolicySession.Speaks, Welcome(chosen), WorldAt(1), Ping(4));
        Assert.Equal(new FromPolicy { Hello = new Hello { ProtocolVersion = 8, MinVersion = 2, HostName = Name } }, output[0]);
        if (!speaks)
        {
            Assert.IsType<SessionException>(error);
            Assert.Null(stage);
            Assert.Single(output);
            return;
        }
        Assert.Null(error);
        Assert.Equal(chosen, stage);
        Assert.Equal(Pong(4), output[^1]);
    }

    [Fact]
    public async Task HelloSaysTheHighestAndTheLowestVersionTheHostSpeaks()
    {
        var (output, error, _) = await RunSpeaking(new ProtocolVersions(1, 3), Welcome(2));
        Assert.Null(error);
        Assert.Equal(new FromPolicy { Hello = new Hello { ProtocolVersion = 3, MinVersion = 1, HostName = Name } }, output[0]);
    }

    [Theory]
    [InlineData(1u)]
    [InlineData(2u)]
    [InlineData(3u)]
    public async Task AWelcomeWithAnyVersionTheHostSpeaksStartsThePolicyAtIt(uint chosen)
    {
        ToPolicy[] input = chosen >= 2 ? [Welcome(chosen), WorldAt(1), Ping(4)] : [Welcome(chosen), Ping(4)];
        var (output, error, stage) = await RunSpeaking(new ProtocolVersions(1, 3), input);
        Assert.Null(error);
        Assert.Equal(chosen, stage);
        Assert.Equal(Pong(4), output[^1]);
    }

    [Theory]
    [InlineData(0u)]
    [InlineData(1u)]
    [InlineData(4u)]
    public async Task AWelcomeWithAVersionTheHostDoesNotSpeakEndsTheSession(uint chosen)
    {
        var (output, error, stage) = await RunSpeaking(new ProtocolVersions(2, 3), Welcome(chosen), Ping(4));
        Assert.IsType<SessionException>(error);
        Assert.Null(stage);
        Assert.Single(output);
    }

    [Fact]
    public async Task AnotherProtocolVersionEndsTheSessionAfterHello()
    {
        var (output, error) = await Run(Welcome(4), Ping(1));
        Assert.IsType<SessionException>(error);
        Assert.Equal([HelloV1], output);
    }

    [Fact]
    public async Task AnythingButWelcomeFirstEndsTheSession()
    {
        var (output, error) = await Run(Ping(1));
        Assert.IsType<SessionException>(error);
        Assert.Equal([HelloV1], output);
    }

    [Fact]
    public async Task ClosingBeforeWelcomeEndsTheSession()
    {
        var (output, error) = await Run();
        Assert.IsType<SessionException>(error);
        Assert.Equal([HelloV1], output);
    }

    [Fact]
    public async Task ASecondWelcomeEndsTheSession()
    {
        var (_, error) = await Run(Welcome(), Welcome());
        Assert.IsType<SessionException>(error);
    }

    [Fact]
    public async Task AMessageOfAKindThisHostDoesNotKnowIsSkipped()
    {
        var (output, error) = await Run(Welcome(), new ToPolicy(), Ping(3));
        Assert.Null(error);
        Assert.Equal([HelloV1, Pong(3)], output);
    }

    [Fact]
    public async Task AGarbageBodyEndsTheSession()
    {
        byte[] garbage = [0x03, 0xFF, 0xFF, 0xFF];
        var (output, error) = await Run(new RecordingPolicy(), [.. FrameBytes.Of(Welcome()), .. garbage]);
        Assert.IsType<InvalidProtocolBufferException>(error);
        Assert.Equal([HelloV1], output);
    }

    [Fact]
    public async Task AnOversizedFrameEndsTheSessionBeforeItsBody()
    {
        byte[] oversized = [0xFF, 0xFF, 0xFF];
        var (_, error) = await Run(new RecordingPolicy(), [.. FrameBytes.Of(Welcome()), .. oversized]);
        Assert.Equal(WireError.FrameTooLarge, Assert.IsType<WireException>(error).Error);
    }

    // --- Version 2 (ADR-022 decisions 6, 7, 15, 20). ---

    static readonly ProtocolVersions OneAndTwo = new(1, 2);

    static FromPolicy HelloV2 => new() { Hello = new Hello { ProtocolVersion = 2, MinVersion = 1, HostName = Name } };

    static FromPolicy Resync => new() { Resync = new Empty() };

    static WindowInfo Window(uint index, string title) => new()
    {
        Id = Id(index),
        Title = title,
        Rect = new Rect { Width = 100, Height = 100 },
        State = WindowState.Normal,
    };

    static ToPolicy WholeWorld(ulong serial, string title)
    {
        var world = new World { Serial = serial, KeyboardOwnerKind = OwnerKind.Window };
        world.Windows.Add(Window(1, title));
        world.Stack.Add(Id(1));
        return new ToPolicy { FullState = world };
    }

    static ToPolicy Changed(ulong serial, ulong @base, string? title = null)
    {
        var delta = new WorldDelta { Serial = serial, Base = @base };
        if (title is not null) delta.Windows.Add(Window(1, title));
        return new ToPolicy { WorldDelta = delta };
    }

    static async Task<(List<FromPolicy> Out, Exception? Error)> RunVersion2(RecordingPolicy policy, params ToPolicy[] input)
    {
        var output = new MemoryStream();
        var serving = new GenerationalPolicy(_ => policy, new GenerationLoader(), null, TimeProvider.System, TextWriter.Null, Name, long.MaxValue);
        Exception? error = null;
        try
        {
            await new PolicySession(new TrickleStream(FrameBytes.Of(input)), output, serving, Name, OneAndTwo).RunAsync();
        }
        catch (Exception e)
        {
            error = e;
        }
        return (await FrameBytes.ReadAll(output.ToArray(), FromPolicy.Parser), error);
    }

    // A version 2 host's opening: a Reset, an empty declaration of groups, then the policy's own.
    static FromPolicy Opening(params Command[] declarations) => new()
    {
        Commands = new Commands
        {
            Commands_ = { new Command { ResetDeclarations = new Empty() }, new Command { DeclareGroups = new DeclareGroups() }, declarations },
        },
    };

    [Fact]
    public async Task AVersion2HostAppliesEachChangeToTheWorldItHolds()
    {
        var policy = new RecordingPolicy();
        var (output, error) = await RunVersion2(policy, Welcome(2), WholeWorld(3, "a"), Changed(4, 3, "b"), Manage(5, 1), Changed(5, 4), Manage(6, 2));
        Assert.Null(error);
        Assert.Equal([4UL, 5UL], policy.Requests.Select(r => r.Serial));
        Assert.Equal(HelloV2, output[0]);
        Assert.DoesNotContain(Resync, output);
    }

    [Fact]
    public async Task AChangeOfAnotherWorldAsksForTheWholeWorldOnce()
    {
        var policy = new RecordingPolicy();
        var (output, error) = await RunVersion2(policy,
            Welcome(2), WholeWorld(3, "a"), Changed(5, 4, "x"), Manage(5, 1), Changed(6, 5, "y"), Manage(6, 2),
            WholeWorld(7, "c"), Changed(8, 7, "d"), Manage(7, 3));
        Assert.Null(error);
        Assert.Single(output, Resync);
        Assert.Equal([3UL, 3UL, 8UL], policy.Requests.Select(r => r.Serial));
    }

    [Fact]
    public async Task AVersion2HostOpensWithAResetAndItsDeclarationsInOneBatch()
    {
        var policy = new RecordingPolicy { FirstCommands = [SdkBindModQ()] };
        var (output, error) = await RunVersion2(policy, Welcome(2), WholeWorld(1, "a"), Ping(4));
        Assert.Null(error);
        Assert.Equal([HelloV2, Opening(BindModQ()), Pong(4)], output);
    }

    [Fact]
    public async Task AVersion2HostOpensWithAResetEvenWithoutDeclarations()
    {
        var (output, error) = await RunVersion2(new RecordingPolicy(), Welcome(2), WholeWorld(1, "a"), Ping(4));
        Assert.Null(error);
        Assert.Equal([HelloV2, Opening(), Pong(4)], output);
    }

    [Fact]
    public async Task AVersion2HostSendsTheCommandsDecidedAlongInItsAnswer()
    {
        var policy = new RecordingPolicy();
        policy.AlongAnswers.Enqueue([SdkBindModQ()]);
        policy.AlongAnswers.Enqueue([]);
        var (output, error) = await RunVersion2(policy, Welcome(2), WholeWorld(3, "a"), Manage(5, 1), Manage(6, 2));
        Assert.Null(error);
        Assert.Equal([
            HelloV2,
            Opening(),
            new FromPolicy { Answer = new Answer { Seq = 5, Reply = RecordingPolicy.WirePlacedAt(1, 3), Along = new Commands { Commands_ = { BindModQ() } } } },
            new FromPolicy { Answer = new Answer { Seq = 6, Reply = RecordingPolicy.WirePlacedAt(2, 3) } },
        ], output);
    }

    /// <summary>Version 2's world has no pointer: the requests that need it carry it, and the policy's world keeps the last one.</summary>
    [Fact]
    public async Task ThePolicysWorldHasThePointerOfTheLastRequestThatCarriedOne()
    {
        var policy = new RecordingPolicy();
        var at = new ToPolicy
        {
            Request = new Request { Seq = 5, BudgetMs = 100, Manage = new Manage { Id = Id(1), Hints = new ManageHints(), Pointer = new Point { X = 30, Y = 40 } } },
        };
        var (_, error) = await RunVersion2(policy, Welcome(2), WholeWorld(3, "a"), at, Changed(4, 3, "b"), Manage(6, 2));
        Assert.Null(error);
        Assert.Equal([new Sdk.Point(30, 40), new Sdk.Point(30, 40)], policy.Pointers);
    }

}
