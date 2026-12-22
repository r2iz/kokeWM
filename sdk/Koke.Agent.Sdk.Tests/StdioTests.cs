// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using System.Text.Json;

namespace Koke.Agent.Tests;

public sealed class StdioTests
{
    [Fact]
    public async Task DisposalReturnsTheGrantsAndTheOutputCarriesNothingButRequests()
    {
        var start = new ProcessStartInfo("dotnet")
        {
            ArgumentList = { typeof(StdioTests).Assembly.Location, "stdio" },
            RedirectStandardInput = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
        };
        using var child = Process.Start(start)!;
        try
        {
            var hello = JsonDocument.Parse((await child.StandardOutput.ReadLineAsync().WaitAsync(FakeKokewm.Patience))!).RootElement;
            Assert.Equal("hello", hello.GetProperty("op").GetString());
            await child.StandardInput.WriteLineAsync("""{"ok":true,"id":1,"version":2,"peer":5,"environment":"host","max_request":16384,"max_reply":65536,"capabilities":[]}""");
            await child.StandardInput.FlushAsync();
            // Program.cs disposes the agent and then stays, with the runtime's copies of the pipes.
            await ExpectAsync("""{"op":"status","id":2}""");
            await ReplyAsync($$"""{"ok":true,"id":2,{{FakeKokewm.Status(3, FakeKokewm.Grant(12, "screen", "active", 5), FakeKokewm.Grant(13, "input", "pending"))}}}""");
            await ExpectAsync("""{"op":"release","grant":12,"id":3}""");
            await ReplyAsync("""{"ok":false,"id":3,"code":"inactive_grant","error":"over"}""");
            await ExpectAsync("""{"op":"release","grant":13,"id":4}""");
            await ReplyAsync("""{"ok":true,"id":4}""");
            Assert.Equal("noise", await child.StandardError.ReadLineAsync().WaitAsync(FakeKokewm.Patience));
            Assert.False(child.HasExited);
        }
        finally
        {
            child.Kill();
        }

        async Task ExpectAsync(string line) =>
            Assert.Equal(line, await child.StandardOutput.ReadLineAsync().WaitAsync(FakeKokewm.Patience));

        async Task ReplyAsync(string line)
        {
            await child.StandardInput.WriteLineAsync(line);
            await child.StandardInput.FlushAsync();
        }
    }
}
