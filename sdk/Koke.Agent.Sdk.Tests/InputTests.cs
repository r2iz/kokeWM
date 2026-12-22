// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Koke.Agent.Tests;

public sealed class InputTests
{
    private static async Task<(FakeKokewm, KokeAgent, InputGrant)> StartAsync()
    {
        var (kokewm, agent) = await FakeKokewm.StartAsync();
        var requesting = agent.RequestInputAsync(AgentTarget.Window("00000001.1"));
        await kokewm.GrantAsync("input");
        return (kokewm, agent, await requesting.WaitAsync(FakeKokewm.Patience));
    }

    private static async Task SentAsync(FakeKokewm kokewm, Task action, string fields)
    {
        var request = await kokewm.ReadAsync();
        var sent = JsonNode.Parse(request!.Value.GetRawText())!.AsObject();
        Assert.Equal(123, (int)sent["epoch"]!);
        sent.Remove("id");
        sent.Remove("epoch");
        Assert.True(JsonNode.DeepEquals(JsonNode.Parse($"{{{fields}}}"), sent), sent.ToJsonString());
        await kokewm.ReplyAsync(request.Value);
        await action.WaitAsync(FakeKokewm.Patience);
    }

    [Fact]
    public async Task EveryActionIsOneRequestOfTheContract()
    {
        var (kokewm, agent, input) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var seen = new ObservedPoint("o-6f", 420, 180);
        var logical = new LogicalPoint(10.5, 20);
        await SentAsync(kokewm, input.MoveAsync(logical), """ "op":"move","x":10.5,"y":20 """);
        await SentAsync(kokewm, input.MoveAsync(seen), """ "op":"move","x":420,"y":180,"observation":"o-6f" """);
        await SentAsync(kokewm, input.ClickAsync(seen), """ "op":"click","x":420,"y":180,"observation":"o-6f","button":272,"count":1 """);
        await SentAsync(
            kokewm,
            input.ClickAsync(seen with { RequireUnchanged = true }, MouseButton.Right, 2),
            """ "op":"click","x":420,"y":180,"observation":"o-6f","require_revision":true,"button":273,"count":2 """);
        await SentAsync(kokewm, input.ScrollAsync(0, 15), """ "op":"scroll","x":0,"y":15 """);
        await SentAsync(kokewm, input.ScrollAtAsync(seen, 0, 15), """ "op":"scroll_at","x":420,"y":180,"observation":"o-6f","dx":0,"dy":15 """);
        await SentAsync(kokewm, input.ScrollNotchesAsync(0, -3), """ "op":"scroll","x":0,"y":-3,"unit":"notch" """);
        await SentAsync(kokewm, input.ScrollNotchesAtAsync(seen, 1, 2), """ "op":"scroll_at","x":420,"y":180,"observation":"o-6f","dx":1,"dy":2,"unit":"notch" """);
        await SentAsync(kokewm, input.ButtonAsync(MouseButton.Left, true), """ "op":"button","button":272,"pressed":true """);
        await SentAsync(kokewm, input.KeyAsync(Key.Enter, false), """ "op":"key","code":28,"pressed":false """);
        await SentAsync(kokewm, input.ChordAsync([Key.LeftCtrl, Key.L]), """ "op":"chord","codes":[29,38] """);
        await SentAsync(kokewm, input.TypeAsync("日本語"), """ "op":"text","text":"日本語" """);
    }

    [Fact]
    public async Task AStaleObservationIsNeverTriedAgain()
    {
        var (kokewm, agent, input) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var clicking = input.ClickAsync(new ObservedPoint("o-6f", 1, 1));
        await kokewm.RefuseAsync(await kokewm.ExpectAsync("click"), "stale_observation");
        await Expect.FailureAsync(AgentErrorCode.StaleObservation, clicking);
        await agent.DisposeAsync();
        Assert.Null(await kokewm.ReadAsync());
    }

    [Theory]
    [InlineData("taken_back", GrantEndReason.TakenBack)]
    [InlineData("brand_new", GrantEndReason.Unknown)]
    public async Task AnActionAfterTheGrantEndedTellsWhy(string told, GrantEndReason expected)
    {
        var (kokewm, agent, input) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var clicking = input.ClickAsync(new LogicalPoint(1, 1));
        await kokewm.RefuseAsync(await kokewm.ExpectAsync("click"), "inactive_grant");
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("status"), FakeKokewm.Ended(10, 12, told));
        var e = await Expect.FailureAsync(AgentErrorCode.InactiveGrant, clicking);
        Assert.Equal((expected, "inactive_grant"), (e.EndReason, e.ServerCode));
        Assert.Contains(told, e.Message);
    }

    [Fact]
    public async Task ARefusalStandsWhenNothingTellsWhyTheGrantEnded()
    {
        var (kokewm, agent, input) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var clicking = input.ClickAsync(new LogicalPoint(1, 1));
        await kokewm.RefuseAsync(await kokewm.ExpectAsync("click"), "inactive_grant");
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("status"), FakeKokewm.Status(10));
        Assert.Null((await Expect.FailureAsync(AgentErrorCode.InactiveGrant, clicking)).EndReason);
        clicking = input.ClickAsync(new LogicalPoint(1, 1));
        await kokewm.RefuseAsync(await kokewm.ExpectAsync("click"), "inactive_grant");
        await kokewm.ExpectAsync("status");
        kokewm.Hangup();
        Assert.Null((await Expect.FailureAsync(AgentErrorCode.InactiveGrant, clicking)).EndReason);
    }

    [Fact]
    public async Task AnActionWhoseReplyIsLostHasAnUnknownOutcome()
    {
        var (kokewm, agent, input) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var clicking = input.ClickAsync(new LogicalPoint(1, 1));
        await kokewm.ExpectAsync("click");
        kokewm.Hangup();
        await Expect.FailureAsync(AgentErrorCode.OutcomeUnknown, clicking);
        await Expect.FailureAsync(AgentErrorCode.ConnectionClosed, input.ClickAsync(new LogicalPoint(1, 1)));
    }

    [Fact]
    public async Task LongTextIsTypedInOrderWithoutSplittingACharacter()
    {
        var (kokewm, agent, input) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var text = string.Concat(Enumerable.Repeat("😀", 300));
        var typing = input.TypeAsync(text);
        var typed = "";
        foreach (var runes in new[] { 247, 53 })
        {
            var request = await kokewm.ExpectAsync("text");
            var piece = request.GetProperty("text").GetString()!;
            Assert.Equal(runes, piece.EnumerateRunes().Count());
            typed += piece;
            await kokewm.ReplyAsync(request);
        }

        await typing.WaitAsync(FakeKokewm.Patience);
        Assert.Equal(text, typed);
        await input.TypeAsync("");
    }

    [Fact]
    public async Task ADragPressesMovesAndReleases()
    {
        var (kokewm, agent, input) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var dragging = input.DragAsync(new LogicalPoint(1, 2), new LogicalPoint(30, 40));
        foreach (var (op, field, value) in new[] { ("move", "x", "1"), ("button", "pressed", "true"), ("move", "x", "30"), ("button", "pressed", "false") })
        {
            var request = await kokewm.ExpectAsync(op);
            Assert.Equal(value, request.GetProperty(field).GetRawText());
            await kokewm.ReplyAsync(request);
        }

        await dragging.WaitAsync(FakeKokewm.Patience);
    }

    [Fact]
    public async Task AFailedDragReturnsTheGrantInsteadOfDropping()
    {
        var (kokewm, agent, input) = await StartAsync();
        await using var _ = kokewm;
        await using var __ = agent;
        var dragging = input.DragAsync(new ObservedPoint("o", 1, 2), new ObservedPoint("o", 30, 40));
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("move"));
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("button"));
        await kokewm.RefuseAsync(await kokewm.ExpectAsync("move"), "stale_observation");
        await kokewm.ReplyAsync(await kokewm.ExpectAsync("release"), FakeKokewm.Status(10));
        await Expect.FailureAsync(AgentErrorCode.StaleObservation, dragging);
        await Expect.FailureAsync(AgentErrorCode.InactiveGrant, input.TypeAsync("x"));
    }
}
