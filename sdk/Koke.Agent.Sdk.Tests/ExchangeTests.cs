// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Agent.Tests;

public sealed class ExchangeTests
{
    [Fact]
    public async Task RepliesAreMatchedByIdInAnyOrder()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var first = agent.GetStatusAsync();
        var one = await kokewm.ExpectAsync("status");
        var second = agent.GetStatusAsync();
        var two = await kokewm.ExpectAsync("status");
        await kokewm.ReplyAsync(two, FakeKokewm.Status(2));
        await kokewm.ReplyAsync(one, FakeKokewm.Status(1));
        Assert.Equal(1ul, (await first).Revision);
        Assert.Equal(2ul, (await second).Revision);
    }

    [Fact]
    public async Task ACancelledCallLeavesTheConnectionUsable()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        using var cancel = new CancellationTokenSource();
        var cancelled = agent.GetStatusAsync(cancel.Token);
        var late = await kokewm.ExpectAsync("status");
        cancel.Cancel();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => cancelled);
        await kokewm.ReplyAsync(late, FakeKokewm.Status(1));
        var next = agent.GetStatusAsync();
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("status"), FakeKokewm.Status(2));
        Assert.Equal(2ul, (await next).Revision);
    }

    [Fact]
    public async Task ALostConnectionEndsEveryCallAndNeverConnectsAgain()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var asking = agent.GetStatusAsync();
        await kokewm.ExpectAsync("status");
        kokewm.Hangup();
        await Expect.FailureAsync(AgentErrorCode.ConnectionClosed, asking);
        await Expect.FailureAsync(AgentErrorCode.ConnectionClosed, agent.GetStatusAsync());
    }

    [Theory]
    [InlineData("not json")]
    [InlineData("[]")]
    [InlineData("""{"ok":true,"id":999}""")]
    [InlineData("""{"ok":true,"id":2,"revision":"x"}""")]
    [InlineData("""{"id":2}""")]
    public async Task AMalformedReplyIsAProtocolError(string line)
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var asking = agent.GetStatusAsync();
        await kokewm.ExpectAsync("status");
        await kokewm.SendAsync(line);
        await Expect.FailureAsync(AgentErrorCode.ProtocolError, asking);
    }

    [Fact]
    public async Task AReplyPastTheAgreedSizeIsAProtocolError()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var asking = agent.GetStatusAsync();
        await kokewm.ExpectAsync("status");
        try
        {
            await kokewm.SendAsync(new string(' ', 70_000));
        }
        catch (IOException)
        {
            // The client may hang up before it has read the whole line.
        }

        await Expect.FailureAsync(AgentErrorCode.ProtocolError, asking);
    }

    [Fact]
    public async Task ARequestPastTheAgreedSizeIsNeverSent()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        await Expect.FailureAsync(
            AgentErrorCode.InvalidRequest,
            agent.RequestScreenAsync(AgentTarget.Window(new string('1', 20_000))));
        var asking = agent.GetStatusAsync();
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("status"), FakeKokewm.Status(1));
        await asking;
    }

    [Fact]
    public async Task AServersNewCodeKeepsItsName()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var asking = agent.GetStatusAsync();
        await kokewm.RefuseAsync(await kokewm.ExpectAsync("status"), "brand_new");
        var e = await Expect.FailureAsync(AgentErrorCode.Unknown, asking);
        Assert.Equal("brand_new", e.ServerCode);
    }

    [Theory]
    [InlineData("invalid_request", AgentErrorCode.InvalidRequest)]
    [InlineData("unsupported", AgentErrorCode.Unsupported)]
    [InlineData("busy", AgentErrorCode.Busy)]
    [InlineData("locked", AgentErrorCode.Locked)]
    [InlineData("inactive_grant", AgentErrorCode.InactiveGrant)]
    [InlineData("access_not_granted", AgentErrorCode.AccessNotGranted)]
    [InlineData("target_unavailable", AgentErrorCode.TargetUnavailable)]
    [InlineData("target_hidden", AgentErrorCode.TargetHidden)]
    [InlineData("protected_content", AgentErrorCode.ProtectedContent)]
    [InlineData("stale_observation", AgentErrorCode.StaleObservation)]
    [InlineData("outside_target", AgentErrorCode.OutsideTarget)]
    [InlineData("input_held", AgentErrorCode.InputHeld)]
    [InlineData("limit", AgentErrorCode.Limit)]
    [InlineData("capture_failed", AgentErrorCode.CaptureFailed)]
    [InlineData("presentation_unavailable", AgentErrorCode.PresentationUnavailable)]
    [InlineData("seat_unsupported", AgentErrorCode.SeatUnsupported)]
    public void EveryCodeOfTheContractIsKnown(string code, AgentErrorCode expected) =>
        Assert.Equal(expected, AgentException.CodeOf(code));
}
