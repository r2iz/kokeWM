// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;

namespace Koke.Agent.Tests;

public sealed class ObserveTests
{
    private static readonly byte[] Image = [.. Enumerable.Range(0, 70_000).Select(n => (byte)n)];

    internal static async Task<(FakeKokewm, KokeAgent, ScreenGrant)> StartAsync()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        var requesting = agent.RequestScreenAsync(AgentTarget.Window("00000001.1"));
        await kokewm.GrantAsync("screen");
        return (kokewm, agent, await requesting.WaitAsync(FakeKokewm.Patience));
    }

    internal static Task SeenAsync(FakeKokewm kokewm, JsonElement observe, string id, int bytes) =>
        kokewm.ReplyAsync(observe, $$"""
            "observation":"{{id}}","revision":41,"target":{"window":"00000001.1"},"image":{"format":"png","width":1500,"height":930,"bytes":{{bytes}}},"mapping":{"scale_120":180,"origin_px":[24,18],"logical_size":[960,580]},"windows":[{"window":"00000001.1","app_id":"foot","title":"~","rect":[0,0,960,580]}],"windows_omitted":2
            """);

    internal static async Task ServeAsync(FakeKokewm kokewm, string id = "o-6f", byte[]? image = null)
    {
        image ??= Image;
        var observe = await kokewm.ExpectAsync("observe");
        Assert.Equal(123ul, observe.GetProperty("epoch").GetUInt64());
        await SeenAsync(kokewm, observe, id, image.Length);
        for (var offset = 0; offset < image.Length;)
        {
            var read = await kokewm.ExpectAsync("image_read");
            Assert.Equal(123ul, read.GetProperty("epoch").GetUInt64());
            Assert.Equal(id, read.GetProperty("observation").GetString());
            Assert.Equal(offset, read.GetProperty("offset").GetInt32());
            var end = Math.Min(offset + 32768, image.Length);
            await kokewm.ReplyAsync(read, $"\"data\":\"{Convert.ToBase64String(image[offset..end])}\",\"next\":{(end < image.Length ? end : "null")}");
            offset = end;
        }
    }

    [Fact]
    public async Task AnObservationHasItsWholeImageAndItsWindows()
    {
        var (kokewm, agent, screen) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var observing = screen.ObserveAsync();
        await ServeAsync(kokewm);
        var seen = await observing.WaitAsync(FakeKokewm.Patience);
        Assert.Equal(Image, seen.Png.ToArray());
        Assert.Equal((1500, 930, 41ul), (seen.Width, seen.Height, seen.Revision));
        Assert.Equal(2, seen.WindowsOmitted);
        Assert.Equal(new WindowInfo("00000001.1", "foot", "~", new LogicalRect(0, 0, 960, 580)), Assert.Single(seen.Windows));
        Assert.Equal(new LogicalPoint(264, 108), seen.ToLogical(420, 180));
    }

    [Fact]
    public async Task APointOfTheImageStaysInIt()
    {
        var (kokewm, agent, screen) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var observing = screen.ObserveAsync();
        await ServeAsync(kokewm);
        var seen = await observing.WaitAsync(FakeKokewm.Patience);
        Assert.Equal(new ObservedPoint("o-6f", 420, 180), seen.At(420, 180));
        Assert.Equal(new ObservedPoint("o-6f", 300, 465), seen.At(150, 232.5, 750, 465));
        foreach (var (x, y) in new[] { (-1.0, 0.0), (1500, 0), (0, 930), (double.NaN, 0) })
        {
            Assert.Throws<ArgumentOutOfRangeException>(() => seen.At(x, y));
        }
    }

    [Fact]
    public async Task ObservationsOfAGrantTakeTurnsEvenPastACancelledOne()
    {
        var (kokewm, agent, screen) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        using var cancel = new CancellationTokenSource();
        var cancelled = screen.ObserveAsync(cancel.Token);
        var first = await kokewm.ExpectAsync("observe");
        cancel.Cancel();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => cancelled);
        var next = screen.ObserveAsync();
        var asking = agent.GetStatusAsync();
        // Only the status arrives: the grant's capture is still under way.
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("status"), FakeKokewm.Status(1));
        await asking;
        await SeenAsync(kokewm, first, "o-1", 10);
        await ServeAsync(kokewm, "o-2");
        Assert.Equal("o-2", (await next.WaitAsync(FakeKokewm.Patience)).Id);
    }

    [Fact]
    public async Task AnObservationAndAWaitAfterTheGrantEndedTellWhy()
    {
        var (kokewm, agent, screen) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        foreach (var (op, asking) in new (string, Func<Task>)[]
        {
            ("observe", () => screen.ObserveAsync()),
            ("wait", () => screen.WaitForChangeAsync(41, TimeSpan.FromSeconds(1))),
            ("wait", () => screen.WaitForQuietAsync(TimeSpan.FromMilliseconds(400))),
        })
        {
            var failing = asking();
            await kokewm.RefuseAsync(await kokewm.ExpectAsync(op), "inactive_grant");
            await kokewm.ReplyAsync(await kokewm.ExpectAsync("status"), FakeKokewm.Ended(10, 12, "expired"));
            var e = await Expect.FailureAsync(AgentErrorCode.InactiveGrant, failing);
            Assert.Equal(GrantEndReason.Expired, e.EndReason);
        }
    }

    [Theory]
    [InlineData("\"data\":\"\",\"next\":null")]
    [InlineData("\"data\":\"AAAAAAAAAAAAAAAAAAAA\",\"next\":null")]
    [InlineData("\"data\":\"!\",\"next\":null")]
    [InlineData("\"data\":\"AAAA\",\"next\":9")]
    public async Task ABrokenPieceOfAnImageIsAProtocolError(string piece)
    {
        var (kokewm, agent, screen) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var observing = screen.ObserveAsync();
        await SeenAsync(kokewm, await kokewm.ExpectAsync("observe"), "o", 10);
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("image_read"), piece);
        await Expect.FailureAsync(AgentErrorCode.ProtocolError, observing);
    }

    [Fact]
    public async Task AnImagePastTheLimitIsNotRead()
    {
        var (kokewm, agent, screen) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var observing = screen.ObserveAsync();
        await SeenAsync(kokewm, await kokewm.ExpectAsync("observe"), "o", (16 << 20) + 1);
        await Expect.FailureAsync(AgentErrorCode.ProtocolError, observing);
    }

    [Fact]
    public async Task AWaitForAChangeIsAskedInTurnsUntilItsTimeout()
    {
        var (kokewm, agent, screen) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var waiting = screen.WaitForChangeAsync(41, TimeSpan.FromSeconds(20));
        var wait = await kokewm.ExpectAsync("wait");
        Assert.Equal("change", wait.GetProperty("for").GetString());
        Assert.Equal(41ul, wait.GetProperty("since").GetUInt64());
        Assert.Equal(123ul, wait.GetProperty("epoch").GetUInt64());
        Assert.InRange(wait.GetProperty("timeout_ms").GetInt32(), 1, 1000);
        await kokewm.ReplyAsync(wait, "\"reason\":\"timeout\",\"revision\":41");
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("wait"), "\"reason\":\"changed\",\"revision\":43");
        Assert.Equal(new WaitResult(WaitReason.Changed, 43), await waiting.WaitAsync(FakeKokewm.Patience));
    }

    [Fact]
    public async Task AWaitForQuietGivesItsLengthAndEndsWithItsTimeout()
    {
        var (kokewm, agent, screen) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var waiting = screen.WaitForQuietAsync(TimeSpan.FromMilliseconds(400), TimeSpan.FromMilliseconds(30));
        var wait = await kokewm.ExpectAsync("wait");
        Assert.Equal("quiet", wait.GetProperty("for").GetString());
        Assert.Equal(400, wait.GetProperty("quiet_ms").GetInt32());
        await Task.Delay(40);
        await kokewm.ReplyAsync(wait, "\"reason\":\"timeout\",\"revision\":41");
        Assert.Equal(WaitReason.Timeout, (await waiting.WaitAsync(FakeKokewm.Patience)).Reason);
        await Assert.ThrowsAsync<ArgumentOutOfRangeException>(() => screen.WaitForQuietAsync(TimeSpan.FromMilliseconds(100)));
    }
}
