// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Agent.Tests;

public sealed class ConnectTests
{
    private const string Id = "0123456789abcdef0123456789abcdef";

    [Fact]
    public async Task HelloTellsThePeerAndItsCapabilities()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        Assert.Equal(5ul, agent.PeerId);
        Assert.Equal(AgentEnvironment.Host, agent.Environment);
        Assert.Contains("observe", agent.Capabilities);
    }

    [Fact]
    public async Task AnotherEnvironmentIsLeftBeforeAnythingIsAsked()
    {
        await using var kokewm = new FakeKokewm();
        var connecting = KokeAgent.ConnectAsync(kokewm.Endpoint);
        await kokewm.AcceptAsync();
        await kokewm.HelloAsync("dedicated");
        await Expect.FailureAsync(AgentErrorCode.EnvironmentMismatch, connecting);
        Assert.Null(await kokewm.ReadAsync());
    }

    [Fact]
    public async Task ACompositorOfVersion1IsUnsupported()
    {
        await using var kokewm = new FakeKokewm();
        var connecting = KokeAgent.ConnectAsync(kokewm.Endpoint);
        await kokewm.AcceptAsync();
        await kokewm.ExpectAsync("hello");
        await kokewm.SendAsync("""{"ok":false,"error":"invalid command"}""");
        await Expect.FailureAsync(AgentErrorCode.Unsupported, connecting);
        Assert.Null(await kokewm.ReadAsync());
    }

    [Fact]
    public async Task ANameIsToldInTheGreeting()
    {
        await using var kokewm = new FakeKokewm();
        var connecting = KokeAgent.ConnectAsync(kokewm.Endpoint, name: "Claude");
        await kokewm.AcceptAsync();
        await kokewm.HelloAsync(name: "Claude");
        await using var agent = await connecting.WaitAsync(FakeKokewm.Patience);
        Assert.Equal("Claude", agent.Name);
    }

    [Fact]
    public async Task AKokewmThatRefusesTheNameIsGreetedAgainWithoutIt()
    {
        await using var kokewm = new FakeKokewm();
        var connecting = KokeAgent.ConnectAsync(kokewm.Endpoint, "Claude");
        await kokewm.AcceptAsync();
        await kokewm.RefuseAsync(await kokewm.ExpectAsync("hello"), "invalid_request");
        await kokewm.HelloAsync(name: null);
        await using var agent = await connecting.WaitAsync(FakeKokewm.Patience);
        Assert.Null(agent.Name);
        Assert.Equal(5ul, agent.PeerId);
    }

    [Theory]
    [InlineData(null, "invalid_request", AgentErrorCode.InvalidRequest)]
    [InlineData("Claude", "locked", AgentErrorCode.Locked)]
    public async Task ARefusalThatIsNotOfTheNameIsFinal(string? name, string code, AgentErrorCode expected)
    {
        await using var kokewm = new FakeKokewm();
        var connecting = KokeAgent.ConnectAsync(kokewm.Endpoint, name);
        await kokewm.AcceptAsync();
        await kokewm.RefuseAsync(await kokewm.ExpectAsync("hello"), code);
        await Expect.FailureAsync(expected, connecting);
        Assert.Null(await kokewm.ReadAsync());
    }

    /// <summary>What compiled before there were names still means the same.</summary>
    [Fact]
    public async Task ADefaultTokenIsNotAName()
    {
        await using var kokewm = new FakeKokewm();
        var connecting = KokeAgent.ConnectAsync(kokewm.Endpoint, default);
        await kokewm.AcceptAsync();
        await kokewm.HelloAsync();
        await using var agent = await connecting.WaitAsync(FakeKokewm.Patience);
        Assert.Null(agent.Name);
    }

    [Fact]
    public async Task ACancelledConnectClosesTheConnection()
    {
        await using var kokewm = new FakeKokewm();
        using var cancel = new CancellationTokenSource();
        var connecting = KokeAgent.ConnectAsync(kokewm.Endpoint, cancel.Token);
        await kokewm.AcceptAsync();
        await kokewm.ExpectAsync("hello");
        cancel.Cancel();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => connecting);
        Assert.Null(await kokewm.ReadAsync());
    }

    [Fact]
    public async Task AMissingSocketFailsWithItsPath()
    {
        foreach (var environment in Enum.GetValues<AgentEnvironment>())
        {
            var e = await Expect.FailureAsync(
                AgentErrorCode.ConnectionFailed,
                KokeAgent.ConnectAsync(AgentEndpoint.Socket("/nonexistent/agent.sock", environment)));
            Assert.Contains("/nonexistent/agent.sock", e.Message);
            Assert.Equal(environment == AgentEnvironment.Host, e.Message.Contains("[agent] control = true"));
        }
    }

    [Theory]
    [InlineData("/tmp/x/k.sock", null, null, "/tmp/x/k.sock.agent")]
    [InlineData("", "/run/user/1000", "wayland-1", "/run/user/1000/kokewm-wayland-1.sock.agent")]
    [InlineData(null, "/run/user/1000/", "/elsewhere/wayland-9", "/run/user/1000/kokewm-wayland-9.sock.agent")]
    [InlineData(null, "/run/user/1000", null, null)]
    [InlineData(null, "/run/user/1000", "..", null)]
    [InlineData(null, null, "wayland-1", null)]
    [InlineData(null, "run/user", "wayland-1", null)]
    public void TheHostsSocketIsFoundAsKokectlFindsIt(string? socket, string? runtimeDir, string? display, string? expected)
    {
        if (expected is null)
        {
            Assert.Equal(
                AgentErrorCode.ConnectionFailed,
                Assert.Throws<AgentException>(() => AgentEndpoint.HostPath(socket, runtimeDir, display)).Code);
        }
        else
        {
            Assert.Equal(expected, AgentEndpoint.HostPath(socket, runtimeDir, display));
        }
    }

    [Fact]
    public void ASessionIsFoundInTheRuntimeDirectoryAlone()
    {
        Assert.Equal(
            $"/run/user/1000/kokewm-agent-sessions/{Id}/agent.sock",
            AgentEndpoint.SessionPath("/run/user/1000", Id));
        Assert.Throws<AgentException>(() => AgentEndpoint.SessionPath(null, Id));
    }

    [Theory]
    [InlineData("")]
    [InlineData("../../../../run/user/1000/0123")]
    [InlineData("0123456789ABCDEF0123456789ABCDEF")]
    [InlineData("0123456789abcdef0123456789abcdef0")]
    public void ASessionsIdIs32HexDigits(string id) =>
        Assert.Throws<ArgumentException>(() => AgentEndpoint.Session(id));
}
