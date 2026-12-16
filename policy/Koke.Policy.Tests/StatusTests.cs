// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using System.Text.Json;
using Koke.Policy.Host;

namespace Koke.Policy.Tests;

/// <summary>
/// Where the host says how its policy fares besides its log (m3-plan 3.32, H5): the status file
/// kokeWM names (<c>KOKE_POLICY_STATUS</c>), whole at every change, and a desktop notification
/// of each problem when <c>[policy] notify</c> is on, started apart and never waited for.
/// </summary>
public class StatusTests
{
    const string P = "1111111111111111111111111111111111111111111111111111111111111111";
    const string Q = "2222222222222222222222222222222222222222222222222222222222222222";

    static JsonElement Read(string path) => JsonDocument.Parse(File.ReadAllText(path)).RootElement;

    [Fact]
    public void TheStatusSaysWhatRunsAndTheLatestProblem()
    {
        using var dir = new TempDir();
        var path = Path.Combine(dir.Sub("kokewm-wayland-9"), "policy-status.json");
        var status = new StatusReport(path, "koke-policy", "/src/policy");

        status.Running(0, Generation.Builtin, onTrial: false);
        var builtin = Read(path);
        Assert.Equal("koke-policy", builtin.GetProperty("host").GetString());
        Assert.Equal(Environment.ProcessId, builtin.GetProperty("pid").GetInt32());
        Assert.Equal("/src/policy", builtin.GetProperty("source").GetString());
        Assert.Equal(0, builtin.GetProperty("generation").GetInt32());
        Assert.Equal("builtin", builtin.GetProperty("policy").GetString());
        Assert.False(builtin.GetProperty("on_trial").GetBoolean());
        Assert.Equal(JsonValueKind.Null, builtin.GetProperty("problem").ValueKind);

        status.Failed(P, "does not compile", ["/src/policy/Default.cs(3,1): error CS1002: ; expected"]);
        var failed = Read(path);
        Assert.Equal("builtin", failed.GetProperty("policy").GetString());
        var problem = failed.GetProperty("problem");
        Assert.Equal(P, problem.GetProperty("policy").GetString());
        Assert.Equal("does not compile", problem.GetProperty("what").GetString());
        Assert.Equal(["/src/policy/Default.cs(3,1): error CS1002: ; expected"],
            problem.GetProperty("details").EnumerateArray().Select(d => d.GetString()));

        status.Running(1, Q, onTrial: true);
        var running = Read(path);
        Assert.Equal(1, running.GetProperty("generation").GetInt32());
        Assert.Equal(Q, running.GetProperty("policy").GetString());
        Assert.True(running.GetProperty("on_trial").GetBoolean());
        Assert.Equal(JsonValueKind.Null, running.GetProperty("problem").ValueKind);

        Assert.Equal(["policy-status.json"], Directory.EnumerateFileSystemEntries(Path.GetDirectoryName(path)!).Select(Path.GetFileName));
    }

    /// <summary>A generation the host goes back to (a trusted one) leaves the problem that made it go back said.</summary>
    [Fact]
    public void GoingBackKeepsTheProblemSaid()
    {
        using var dir = new TempDir();
        var path = dir.Sub("policy-status.json");
        var status = new StatusReport(path, "koke-policy", null);
        status.Running(1, P, onTrial: true);
        status.Failed(P, "threw 3 times on trial", []);
        status.Running(2, Generation.Builtin, onTrial: false);
        var back = Read(path);
        Assert.Equal("builtin", back.GetProperty("policy").GetString());
        Assert.Equal(P, back.GetProperty("problem").GetProperty("policy").GetString());
        Assert.Equal(JsonValueKind.Null, back.GetProperty("source").ValueKind);
    }

    /// <summary>A status file that cannot be written is said in the log; the host goes on.</summary>
    [Fact]
    public void AStatusThatCannotBeWrittenIsNoFailure()
    {
        using var dir = new TempDir();
        File.WriteAllText(dir.Sub("file"), "");
        var status = new StatusReport(Path.Combine(dir.Sub("file"), "policy-status.json"), "koke-policy", null);
        status.Running(0, Generation.Builtin, onTrial: false);
        status.Failed(P, "does not compile", []);
    }

    // A fake notify-send in `dir`, a shell script that writes its arguments to `said`, then runs `then`.
    static string FakeNotifier(TempDir dir, string said, string then = "")
    {
        var script = dir.Sub("notify-send");
        File.WriteAllText(script, $"#!/bin/sh\nprintf '%s\\n' \"$@\" > '{said}.tmp'; mv '{said}.tmp' '{said}'; {then}\n");
        File.SetUnixFileMode(script, UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute);
        return script;
    }

    static bool WaitFor(Func<bool> done, TimeSpan patience)
    {
        var clock = Stopwatch.StartNew();
        while (!done())
        {
            if (clock.Elapsed > patience) return false;
            Thread.Sleep(10);
        }
        return true;
    }

    /// <summary>Each problem is a notification of its own, with what failed and its first details; running is none.</summary>
    [Fact]
    public void AProblemIsANotification()
    {
        using var dir = new TempDir();
        var said = dir.Sub("said");
        var notifier = new DesktopNotifier([FakeNotifier(dir, said)], TextWriter.Null, "koke-policy");
        notifier.Running(1, P, onTrial: true);
        Assert.False(WaitFor(() => File.Exists(said), TimeSpan.FromMilliseconds(500)));
        notifier.Failed(P, "does not compile", ["a.cs(1,1): error CS1: one", "a.cs(2,1): error CS2: two"]);
        Assert.True(WaitFor(() => File.Exists(said), TimeSpan.FromSeconds(10)));
        var lines = File.ReadAllLines(said);
        Assert.Contains("kokeWM: the policy does not compile", lines);
        Assert.Contains(lines, l => l.Contains("error CS1: one"));
    }

    /// <summary>A notifier that does not end (a bus that does not answer) is stopped at its limit, and nothing waits for it.</summary>
    [Fact]
    public void ANotifierThatHangsIsStoppedAndNotWaitedFor()
    {
        using var dir = new TempDir();
        var said = dir.Sub("said");
        var pidFile = dir.Sub("pid");
        var notifier = new DesktopNotifier([FakeNotifier(dir, said, $"echo $$ > '{pidFile}'; exec sleep 30")], TextWriter.Null, "koke-policy",
            TimeSpan.FromMilliseconds(300));
        var clock = Stopwatch.StartNew();
        notifier.Failed(P, "hung", []);
        Assert.True(clock.Elapsed < TimeSpan.FromMilliseconds(250), "the caller waited");
        Assert.True(WaitFor(() => File.Exists(pidFile) && File.ReadAllText(pidFile).EndsWith('\n'), TimeSpan.FromSeconds(10)));
        int pid = int.Parse(File.ReadAllText(pidFile).Trim());
        Assert.True(WaitFor(() => Stopped(pid), TimeSpan.FromSeconds(10)), "the notifier was not stopped");
    }

    /// <summary>Whether process <paramref name="pid"/> was stopped: it is gone (also when it goes as its stat is read), or a zombie its parent did not reap yet.</summary>
    static bool Stopped(int pid)
    {
        string stat;
        try
        {
            stat = File.ReadAllText($"/proc/{pid}/stat");
        }
        catch (IOException)
        {
            return true;
        }
        // The state follows the command's name, which is in parentheses and may hold spaces.
        return stat[(stat.LastIndexOf(')') + 2)..].StartsWith('Z');
    }

    /// <summary>The look at whether a process was stopped holds as the process goes: also when it is reaped between the look at its stat and the read (J-2878).</summary>
    [Fact]
    public void TheLookAtAStoppedProcessHoldsAsItGoes()
    {
        for (int i = 0; i < 200; i++)
        {
            using var process = Process.Start(new ProcessStartInfo("sleep", "0.002") { UseShellExecute = false })!;
            var clock = Stopwatch.StartNew();
            while (!Stopped(process.Id))
            {
                Assert.True(clock.Elapsed < TimeSpan.FromSeconds(10), $"process {process.Id} was not seen stopped");
            }
            process.WaitForExit();
        }
    }

    /// <summary>A notifier that cannot be started is said once in the log, and the host goes on.</summary>
    [Fact]
    public void AMissingNotifierIsSaidOnce()
    {
        using var dir = new TempDir();
        var log = new StringWriter();
        var notifier = new DesktopNotifier([dir.Sub("no-such-notify-send")], log, "koke-policy");
        notifier.Failed(P, "does not compile", []);
        notifier.Failed(Q, "does not compile", []);
        Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries), l => l.Contains("cannot notify"));
    }
}
