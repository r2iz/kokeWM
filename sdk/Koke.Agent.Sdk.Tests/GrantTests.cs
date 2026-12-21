// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;

namespace Koke.Agent.Tests;

public sealed class GrantTests
{
    private static readonly AgentTarget Window = AgentTarget.Window("00000001.1");

    [Fact]
    public async Task ARequestReturnsOnceItsGrantIsActive()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var requesting = agent.RequestInputAsync(Window, SeatMode.Existing);
        var request = await kokewm.ExpectAsync("request");
        Assert.Equal("input", request.GetProperty("access").GetString());
        Assert.Equal("00000001.1", request.GetProperty("window").GetString());
        Assert.Equal("existing", request.GetProperty("seat").GetString());
        await kokewm.ReplyAsync(request, $"\"grant\":13,{FakeKokewm.Status(4, FakeKokewm.Grant(13, "input", "pending"))}");
        var since = 4ul;
        foreach (var (state, epoch) in new[] { ("presenting", (ulong?)null), ("active", 77ul) })
        {
            var wait = await kokewm.ExpectAsync("wait");
            Assert.Equal("grant", wait.GetProperty("for").GetString());
            Assert.Equal(since, wait.GetProperty("since").GetUInt64());
            Assert.False(requesting.IsCompleted);
            await kokewm.ReplyAsync(wait, $"\"reason\":\"changed\",\"revision\":{++since}");
            await kokewm.ReplyAsync(
                await kokewm.ExpectAsync("status"),
                FakeKokewm.Status(since, FakeKokewm.Grant(12, "screen", "active", 5), FakeKokewm.Grant(13, "input", state, epoch)));
        }

        var input = await requesting.WaitAsync(FakeKokewm.Patience);
        Assert.Equal(13ul, input.Number);
        Assert.Equal(Window, input.Target);
        Assert.InRange(input.ExpiresAt - DateTimeOffset.UtcNow, TimeSpan.FromMinutes(4), TimeSpan.FromMinutes(5));
    }

    [Fact]
    public async Task TheDesktopAndTheDefaultSeatAreAskedForAsTheyAre()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var requesting = agent.RequestInputAsync(AgentTarget.Desktop);
        var request = await kokewm.ExpectAsync("request");
        Assert.True(request.GetProperty("desktop").GetBoolean());
        Assert.False(request.TryGetProperty("window", out JsonElement _));
        Assert.False(request.TryGetProperty("seat", out JsonElement _));
        await kokewm.RefuseAsync(request, "busy");
        await Expect.FailureAsync(AgentErrorCode.Busy, requesting);
    }

    [Fact]
    public async Task ADeniedRequestEndsAndIsNotAskedAgain()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var requesting = agent.RequestScreenAsync(Window);
        var request = await kokewm.ExpectAsync("request");
        await kokewm.ReplyAsync(request, $"\"grant\":12,{FakeKokewm.Status(4, FakeKokewm.Grant(12, "screen", "pending"))}");
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("wait"), "\"reason\":\"changed\",\"revision\":5");
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("status"), FakeKokewm.Status(5));
        await Expect.FailureAsync(AgentErrorCode.RequestEnded, requesting);
        await agent.DisposeAsync();
        Assert.Null(await kokewm.ReadAsync());
    }

    [Fact]
    public async Task ACancelledRequestWithdrawsItsOwnGrantBeforeTheNextOneIsFiled()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        using var cancel = new CancellationTokenSource();
        var requesting = agent.RequestScreenAsync(Window, cancel.Token);
        var request = await kokewm.ExpectAsync("request");
        cancel.Cancel();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => requesting);
        var next = agent.RequestScreenAsync(Window);
        await kokewm.ReplyAsync(request, $"\"grant\":12,{FakeKokewm.Status(4, FakeKokewm.Grant(12, "screen", "pending"))}");
        var release = await kokewm.ExpectAsync("release");
        Assert.Equal(12ul, release.GetProperty("grant").GetUInt64());
        await kokewm.ReplyAsync(release, FakeKokewm.Status(5));
        await kokewm.GrantAsync("screen", 13);
        Assert.Equal(13ul, (await next.WaitAsync(FakeKokewm.Patience)).Number);
    }

    [Fact]
    public async Task RequestsOfOneConnectionTakeTurns()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var screen = agent.RequestScreenAsync(Window);
        var input = agent.RequestInputAsync(Window);
        await kokewm.GrantAsync("screen", 12);
        await kokewm.GrantAsync("input", 13);
        Assert.Equal(12ul, (await screen.WaitAsync(FakeKokewm.Patience)).Number);
        Assert.Equal(13ul, (await input.WaitAsync(FakeKokewm.Patience)).Number);
    }

    [Fact]
    public async Task DisposingAGrantReturnsItOnceAndLeavesTheOther()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var requesting = agent.RequestInputAsync(Window);
        await kokewm.GrantAsync("input", 13, 77);
        var input = await requesting;
        var disposing = input.DisposeAsync().AsTask();
        var release = await kokewm.ExpectAsync("release");
        Assert.Equal(77ul, release.GetProperty("epoch").GetUInt64());
        await kokewm.RefuseAsync(release, "inactive_grant");
        await disposing.WaitAsync(FakeKokewm.Patience);
        await input.DisposeAsync();
        await Expect.FailureAsync(AgentErrorCode.InactiveGrant, input.TypeAsync("x"));
        await agent.DisposeAsync();
        Assert.Null(await kokewm.ReadAsync());
    }
}
