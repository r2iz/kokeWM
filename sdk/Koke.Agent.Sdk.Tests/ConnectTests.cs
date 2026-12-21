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
        var e = await Expect.FailureAsync(
            AgentErrorCode.ConnectionFailed,
            KokeAgent.ConnectAsync(AgentEndpoint.Socket("/nonexistent/agent.sock", AgentEnvironment.Host)));
        Assert.Contains("/nonexistent/agent.sock", e.Message);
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
