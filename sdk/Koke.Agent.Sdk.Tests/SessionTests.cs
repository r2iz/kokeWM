// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Agent.Tests;

/// <summary>Against a script in kokectl's place, which logs its arguments.</summary>
public sealed class SessionTests : IDisposable
{
    private const string Id = "0123456789abcdef0123456789abcdef";
    private static readonly string One =
        $$"""{"ok":true,"session":"{{Id}}","backend":"headless","state":"ready","connections":0,"agent_socket":"/run/x/agent.sock"}""";
    private readonly string _directory = Directory.CreateTempSubdirectory("ks").FullName;

    private string Log => Path.Combine(_directory, "log");

    public void Dispose() => Directory.Delete(_directory, recursive: true);

    private Kokectl Script(string body)
    {
        var path = Path.Combine(_directory, "kokectl");
        File.WriteAllText(path, $"#!/bin/sh\nprintf '%s\\n' \"$*\" >>'{Log}'\n{body}\n");
        File.SetUnixFileMode(path, UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute);
        return new Kokectl(path);
    }

    [Fact]
    public async Task ACreatedSessionLivesUntilItIsDisposed()
    {
        // As the supervisor does, a child left behind outlives `create` and sees its input close.
        // An asynchronous list may start with /dev/null as fd 0, so the input is kept as fd 3.
        var kokectl = Script($$"""
            case "$3" in
              create) exec 3<&0; (cat <&3 >/dev/null; echo owner-gone >>'{{Log}}') >/dev/null 2>&1 & echo '{{One}}';;
              close) echo '{"ok":true}';;
            esac
            """);
        var session = await AgentSession.CreateAsync(new() { Backend = SessionBackend.Headless, Width = 1280, Height = 800, Scale = 1.5 }, kokectl, default);
        Assert.Equal((Id, SessionBackend.Headless), (session.Id, session.Info.Backend));
        await Task.Delay(100);
        Assert.Equal(["agent session create --headless --size 1280x800 --scale 1.5 --owned --json"], File.ReadAllLines(Log));
        await session.DisposeAsync();
        await session.DisposeAsync();
        for (var tries = 0; tries < 100 && File.ReadAllLines(Log).Length < 3; tries++)
        {
            await Task.Delay(20);
        }

        Assert.Equal([$"agent session close {Id} --json", "owner-gone"], File.ReadAllLines(Log)[1..]);
    }

    [Fact]
    public async Task AnAttachedSessionOutlivesItsObject()
    {
        var session = await AgentSession.AttachAsync(Id, Script($"echo '{One}'"), default);
        await session.DisposeAsync();
        Assert.Equal([$"agent session attach {Id} --json"], File.ReadAllLines(Log));
    }

    [Fact]
    public async Task AppsAreLaunchedByTheirArgumentsAlone()
    {
        var kokectl = Script($$"""
            case "$3" in
              attach) echo '{{One}}';;
              launch) printf '%s\n' "$8" >>'{{Log}}'; echo '{"ok":true,"launch":1,"pid":123,"confinement":"bwrap"}';;
            esac
            """);
        var session = await AgentSession.AttachAsync(Id, kokectl, default);
        Assert.Equal(new LaunchedApp(1, 123), await session.LaunchAsync("foot", ["a b; $(c)"]));
        Assert.Equal([$"agent session launch {Id} --json -- foot a b; $(c)", "a b; $(c)"], File.ReadAllLines(Log)[1..]);
    }

    [Fact]
    public async Task SessionsAreListed()
    {
        var sessions = await AgentSession.ListAsync(Script($$"""echo '{"ok":true,"sessions":[{{One.Replace("\"ok\":true,", "")}}]}'"""), default);
        Assert.Equal(new AgentSessionInfo(Id, SessionBackend.Headless, "ready", 0, "/run/x/agent.sock"), Assert.Single(sessions));
    }

    [Theory]
    [InlineData("""echo '{"ok":false,"code":"not_found","error":"gone"}'; exit 1""", AgentErrorCode.NotFound)]
    [InlineData("""echo '{"ok":false,"code":"start_failed","error":"gone"}'; exit 1""", AgentErrorCode.StartFailed)]
    [InlineData("echo gone >&2; exit 1", AgentErrorCode.ProtocolError)]
    public async Task KokectlsFailureIsTold(string body, AgentErrorCode code)
    {
        var e = await Expect.FailureAsync(code, AgentSession.AttachAsync(Id, Script(body), default));
        Assert.Contains("gone", e.Message);
    }

    [Fact]
    public async Task ALostLaunchHasAnUnknownOutcome()
    {
        var session = await AgentSession.AttachAsync(Id, Script($"[ $3 = attach ] && echo '{One}'"), default);
        await Expect.FailureAsync(AgentErrorCode.OutcomeUnknown, session.LaunchAsync("foot", []));
        Assert.Equal(2, File.ReadAllLines(Log).Length);
    }

    [Fact]
    public async Task ACancelledCreateLetsGoOfTheSession()
    {
        using var cancel = new CancellationTokenSource();
        var creating = AgentSession.CreateAsync(new() { Backend = SessionBackend.Headless }, Script($"cat >/dev/null; echo owner-gone >>'{Log}'"), cancel.Token);
        for (var tries = 0; tries < 100 && !File.Exists(Log); tries++)
        {
            await Task.Delay(20);
        }

        cancel.Cancel();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => creating);
        for (var tries = 0; tries < 100 && File.ReadAllLines(Log).Length < 2; tries++)
        {
            await Task.Delay(20);
        }

        Assert.Equal("owner-gone", File.ReadAllLines(Log)[1]);
    }
}
