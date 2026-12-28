// SPDX-License-Identifier: GPL-3.0-or-later
using System.Net.Sockets;
using Koke.Policy.Host;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

[Collection(InheritedDescriptors.Name)]
public class HostTests
{
    const string Name = "koke-policy-test";
    static readonly TimeSpan Patience = TimeSpan.FromSeconds(10);

    static ToPolicy Welcome(uint version) =>
        new() { Welcome = new Welcome { ProtocolVersion = version } };

    // Welcomes the host in `version` (by default the second stage, the lowest it speaks: k = 2)
    // with the whole world that follows the Welcome, and reads its opening (a ResetDeclarations
    // and its declarations in one batch).
    static async Task WelcomeAsync(KokeWmEnd kokewm, uint version = 2)
    {
        await kokewm.SendAsync(Welcome(version));
        await kokewm.SendAsync(new ToPolicy { FullState = new World { Serial = 1, KeyboardOwnerKind = OwnerKind.None } });
        var opening = await kokewm.ReceiveAsync();
        Assert.Equal(Command.KindOneofCase.ResetDeclarations, opening?.Commands?.Commands_.FirstOrDefault()?.KindCase);
    }

    [Theory]
    [InlineData(null, null)]
    [InlineData("", null)]
    [InlineData("three", null)]
    [InlineData("-1", null)]
    [InlineData("3x", null)]
    [InlineData("7", 7)]
    public void TheSocketVariableNamesADescriptor(string? value, int? fd)
    {
        Assert.Equal(fd, InheritedSocket.ParseFd(value));
    }

    [Fact]
    public void TakingTheInheritedSocketMarksItCloseOnExec()
    {
        var (ours, theirs) = TestNative.InheritablePair();
        using var peer = new KokeWmEnd(ours);
        Assert.False(TestNative.IsCloseOnExec(theirs));
        using var socket = InheritedSocket.Take(theirs);
        Assert.True(TestNative.IsCloseOnExec(theirs));
        Assert.Equal(AddressFamily.Unix, socket.AddressFamily);
    }

    [Fact]
    public async Task ADescriptorThatIsNoStreamSocketIsRefused()
    {
        Assert.ThrowsAny<SocketException>(() => InheritedSocket.Take(TestNative.OpenDevNull()));
        Assert.Equal(2, await PolicyHost.ServeAsync(TestNative.OpenDevNull(), Hosts.Setup(new RecordingPolicy(), Name)));
    }

    [Fact]
    public async Task WithoutTheSocketVariableTheHostExitsWithTwo()
    {
        Assert.Null(Environment.GetEnvironmentVariable(PolicyHost.SocketVariable));
        Assert.Equal(2, await PolicyHost.RunAsync(_ => new RecordingPolicy(), Name));
    }

    /// <summary>
    /// The policy is built only once the host has read and cleared its socket's variable and
    /// marked the socket close-on-exec (M2's Codex review B9-03): a policy that starts a process
    /// as it is built does not hand it the connection.
    /// </summary>
    [Fact]
    public async Task ThePolicyIsBuiltAfterTheSocketIsTakenAndItsVariableCleared()
    {
        var (ours, theirs) = TestNative.InheritablePair();
        using var kokewm = new KokeWmEnd(ours);
        string? variable = "not built";
        bool? closeOnExec = null;
        Environment.SetEnvironmentVariable(PolicyHost.SocketVariable, theirs.ToString());
        try
        {
            var host = Task.Run(() => PolicyHost.RunAsync(_ =>
            {
                variable = Environment.GetEnvironmentVariable(PolicyHost.SocketVariable);
                closeOnExec = TestNative.IsCloseOnExec(theirs);
                return new RecordingPolicy();
            }, Name));
            Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
            await WelcomeAsync(kokewm);
            kokewm.Close();
            Assert.Equal(0, await host.WaitAsync(Patience));
        }
        finally
        {
            Environment.SetEnvironmentVariable(PolicyHost.SocketVariable, null);
        }
        Assert.Null(variable);
        Assert.True(closeOnExec);
    }

    [Fact]
    public async Task TheHostSaysHelloAfterItsWarmUpAndServesUntilKokeWmCloses()
    {
        var (ours, theirs) = TestNative.InheritablePair();
        using var kokewm = new KokeWmEnd(ours);
        var policy = new RecordingPolicy();
        var host = Task.Run(() => PolicyHost.ServeAsync(theirs, Hosts.Setup(policy, Name)));

        var hello = await kokewm.ReceiveAsync();
        Assert.Equal(new Hello { ProtocolVersion = PolicySession.ProtocolVersion, MinVersion = PolicySession.MinProtocolVersion, HostName = Name }, hello?.Hello);
        Assert.True(TestNative.IsCloseOnExec(theirs));
        Assert.Empty(policy.Requests);
        Assert.Empty(policy.Events);

        await WelcomeAsync(kokewm);
        await kokewm.SendAsync(new ToPolicy { Ping = new Ping { Nonce = 41 } });
        Assert.Equal(41UL, (await kokewm.ReceiveAsync())?.Pong?.Nonce);
        await kokewm.SendAsync(new ToPolicy { Request = new Request { Seq = 2, Activate = new Activate() } });
        Assert.Equal(new Answer { Seq = 2, Reply = new Reply { Allow = true } }, (await kokewm.ReceiveAsync())?.Answer);
        kokewm.Close();

        Assert.Equal(0, await host.WaitAsync(Patience));
    }

    [Theory]
    [InlineData(null, true, null)]
    [InlineData("", true, null)]
    [InlineData("1", false, null)]
    [InlineData("2", true, 2u)]
    [InlineData("3", true, 3u)]
    [InlineData("4", true, 4u)]
    [InlineData("5", true, 5u)]
    [InlineData("0", false, null)]
    [InlineData("6", true, 6u)]
    [InlineData("7", true, 7u)]
    [InlineData("8", true, 8u)]
    [InlineData("9", false, null)]
    [InlineData(" 1", false, null)]
    [InlineData("+1", false, null)]
    [InlineData("one", false, null)]
    public void TheHighestVersionVariableNamesAVersionTheHostSpeaks(string? value, bool ok, uint? highest)
    {
        Assert.Equal(ok, PolicyHost.TryParseHighestVersion(value, out uint? parsed));
        Assert.Equal(highest, parsed);
    }

    /// <summary>
    /// A host limited to the second stage (<see cref="PolicyHost.HighestVersionVariable"/>) says
    /// so in its Hello and serves a session of version 2: a host as M5b's to a kokeWM of stages
    /// 2 and 3 (ADR-022's addendum of M6's stage 3, the compatibility matrix's (i)).
    /// </summary>
    [Fact]
    public async Task AHostLimitedToTheSecondStageSaysSoAndServesIt()
    {
        var (ours, theirs) = TestNative.InheritablePair();
        using var kokewm = new KokeWmEnd(ours);
        var policy = new RecordingPolicy();
        var setup = Hosts.Setup(policy, Name) with { HighestVersion = 2 };
        var host = Task.Run(() => PolicyHost.ServeAsync(theirs, setup));

        var hello = await kokewm.ReceiveAsync();
        Assert.Equal(new Hello { ProtocolVersion = 2, MinVersion = 2, HostName = Name }, hello?.Hello);
        await WelcomeAsync(kokewm);
        await kokewm.SendAsync(new ToPolicy { Request = new Request { Seq = 2, Activate = new Activate() } });
        Assert.Equal(new Answer { Seq = 2, Reply = new Reply { Allow = true } }, (await kokewm.ReceiveAsync())?.Answer);
        kokewm.Close();

        Assert.Equal(0, await host.WaitAsync(Patience));
    }

    /// <summary>A builder of no generation: the host tests build no source.</summary>
    sealed class NoGenerations : IGenerationSource
    {
        public PolicyImage? Cached(SourceSet source) => null;

        public Task<GenerationBuild> BuildAsync(SourceSet source, CancellationToken ct = default) =>
            Task.FromResult(new GenerationBuild(source, null, []));

        public Task<GenerationBuild> RebuildAsync(SourceSet source, CancellationToken ct = default) => BuildAsync(source, ct);

        public Task WarmUpAsync(SourceSet source, CancellationToken ct = default) => Task.CompletedTask;
    }

    /// <summary>
    /// Hello waits for nothing of the compiler: what builds the source (Roslyn and its references)
    /// is made after it, off the session (m3-plan 3.29: Hello is never kept waiting).
    /// </summary>
    [Fact]
    public async Task HelloDoesNotWaitForWhatBuildsTheSource()
    {
        using var dir = new TempDir();
        var (ours, theirs) = TestNative.InheritablePair();
        using var kokewm = new KokeWmEnd(ours);
        using var helloCame = new ManualResetEventSlim();
        using var made = new ManualResetEventSlim();
        var setup = Hosts.Setup(new RecordingPolicy(), Name) with
        {
            SourceDirectory = dir.Sub("source"),
            StateDirectory = dir.Sub("state"),
            Generations = () =>
            {
                helloCame.Wait(Patience);
                made.Set();
                return new NoGenerations();
            },
        };
        var host = Task.Run(() => PolicyHost.ServeAsync(theirs, setup));

        Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
        Assert.False(made.IsSet);
        helloCame.Set();
        Assert.True(made.Wait(Patience));
        await WelcomeAsync(kokewm);
        kokewm.Close();
        Assert.Equal(0, await host.WaitAsync(Patience));
    }

    /// <summary>Markers the host cannot read leave the built-in policy serving, as an unsafe directory does.</summary>
    [Fact]
    public async Task MarkersTheHostCannotReadLeaveTheBuiltInPolicyServing()
    {
        using var dir = new TempDir();
        var state = PrivateDirectory.Ensure(dir.Sub("state"));
        var markers = Path.Combine(state, "state");
        File.WriteAllText(markers, "running builtin\n");
        File.SetUnixFileMode(markers, UnixFileMode.None);
        var (ours, theirs) = TestNative.InheritablePair();
        using var kokewm = new KokeWmEnd(ours);
        var setup = Hosts.Setup(new RecordingPolicy(), Name) with
        {
            SourceDirectory = dir.Sub("source"),
            StateDirectory = state,
            Generations = () => new NoGenerations(),
        };
        var host = Task.Run(() => PolicyHost.ServeAsync(theirs, setup));

        Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
        await WelcomeAsync(kokewm);
        await kokewm.SendAsync(new ToPolicy { Ping = new Ping { Nonce = 3 } });
        Assert.Equal(3UL, (await kokewm.ReceiveAsync())?.Pong?.Nonce);
        kokewm.Close();
        Assert.Equal(0, await host.WaitAsync(Patience));
    }

    [Fact]
    public async Task ABrokenHandshakeEndsTheHostWithOne()
    {
        var (ours, theirs) = TestNative.InheritablePair();
        using var kokewm = new KokeWmEnd(ours);
        var host = Task.Run(() => PolicyHost.ServeAsync(theirs, Hosts.Setup(new RecordingPolicy(), Name)));

        Assert.NotNull((await kokewm.ReceiveAsync())?.Hello);
        await kokewm.SendAsync(Welcome(PolicySession.ProtocolVersion + 1));

        Assert.Equal(1, await host.WaitAsync(Patience));
        Assert.Null(await kokewm.ReceiveAsync());
    }
}
