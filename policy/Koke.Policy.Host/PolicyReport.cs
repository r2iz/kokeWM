// SPDX-License-Identifier: GPL-3.0-or-later
using System.ComponentModel;
using System.Diagnostics;
using System.Text.Json;

namespace Koke.Policy.Host;

/// <summary>
/// Where the host says how its policy fares, besides its log (m3-plan 3.32, H5): which generation
/// runs, and each source that did not become the policy that runs, or stopped being it.
/// </summary>
interface IPolicyReport
{
    /// <summary>Generation <paramref name="number"/>, of <paramref name="hash"/> (or <see cref="Generation.Builtin"/>), runs; on trial or trusted.</summary>
    void Running(int number, string hash, bool onTrial);

    /// <summary>
    /// The source of <paramref name="hash"/> did not become the policy that runs, or stopped being
    /// it: <paramref name="problem"/> says how (<c>does not compile</c>, say), and
    /// <paramref name="details"/> the diagnostics or the exception.
    /// </summary>
    void Failed(string hash, string problem, IReadOnlyList<string> details);
}

/// <summary>Several reports, each told everything in turn.</summary>
sealed class Reports(IReadOnlyList<IPolicyReport> all) : IPolicyReport
{
    /// <summary>The reports given, or none when none is.</summary>
    public static IPolicyReport? Of(params IPolicyReport?[] reports)
    {
        IPolicyReport[] given = [.. reports.OfType<IPolicyReport>()];
        return given.Length switch
        {
            0 => null,
            1 => given[0],
            _ => new Reports(given),
        };
    }

    public void Running(int number, string hash, bool onTrial)
    {
        foreach (var report in all) report.Running(number, hash, onTrial);
    }

    public void Failed(string hash, string problem, IReadOnlyList<string> details)
    {
        foreach (var report in all) report.Failed(hash, problem, details);
    }
}

/// <summary>
/// The status file kokeWM names (<c>KOKE_POLICY_STATUS</c>, <c>policy-status.json</c> in the
/// display's runtime directory, so that a nested session or a second one does not write over
/// another's: m3-plan 3.32, A12): the host, the generation that runs and its source's hash, whether
/// it is on trial, and the latest problem with its diagnostics. A new source that runs (on trial)
/// clears the problem; going back to a trusted generation keeps the problem that made it go back.
/// The file is written whole at every change (a temporary file renamed over it), in a private
/// directory made when missing. One that cannot be written is said once in the log.
/// </summary>
sealed class StatusReport(string path, string hostName, string? sourceDirectory, TextWriter? log = null) : IPolicyReport
{
    readonly Lock _lock = new();
    int _generation;
    string _policy = Generation.Builtin;
    bool _onTrial;
    (string Hash, string What, IReadOnlyList<string> Details)? _problem;
    bool _broken;

    public void Running(int number, string hash, bool onTrial)
    {
        lock (_lock)
        {
            (_generation, _policy, _onTrial) = (number, hash, onTrial);
            if (onTrial) _problem = null;
            Write();
        }
    }

    public void Failed(string hash, string problem, IReadOnlyList<string> details)
    {
        lock (_lock)
        {
            _problem = (hash, problem, details);
            Write();
        }
    }

    // Under the lock.
    void Write()
    {
        if (_broken) return;
        var dir = Path.GetDirectoryName(path)!;
        var temporary = Path.Combine(dir, $".{Path.GetFileName(path)}.{Environment.ProcessId}");
        try
        {
            PrivateDirectory.Ensure(dir);
            using (var file = new FileStream(temporary, FileMode.Create, FileAccess.Write))
            using (var json = new Utf8JsonWriter(file, new JsonWriterOptions { Indented = true }))
            {
                json.WriteStartObject();
                json.WriteString("host", hostName);
                json.WriteNumber("pid", Environment.ProcessId);
                json.WriteString("source", sourceDirectory);
                json.WriteNumber("generation", _generation);
                json.WriteString("policy", _policy);
                json.WriteBoolean("on_trial", _onTrial);
                if (_problem is var (hash, what, details))
                {
                    json.WriteStartObject("problem");
                    json.WriteString("policy", hash);
                    json.WriteString("what", what);
                    json.WriteStartArray("details");
                    foreach (var detail in details) json.WriteStringValue(detail);
                    json.WriteEndArray();
                    json.WriteEndObject();
                }
                else
                {
                    json.WriteNull("problem");
                }
                json.WriteEndObject();
            }
            File.Move(temporary, path, overwrite: true);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            _broken = true;
            log?.WriteLine($"{hostName}: the policy's status cannot be written to {path}, and is not any more: {e.Message}");
            try
            {
                File.Delete(temporary);
            }
            catch (Exception gone) when (gone is IOException or UnauthorizedAccessException)
            {
            }
        }
    }
}

/// <summary>
/// A desktop notification of each problem (<c>[policy] notify = true</c>, off by default: a real
/// session's notifications may be turned into the user's to-dos; m3-plan 3.32, decision 9).
/// <c>notify-send</c> runs in a session of its own (<c>setsid</c>), so that it is no member of the
/// host's process group, which kokeWM ends with a host that failed (ADR-026), and the notification
/// of the failure still goes out. Nothing waits for it: it is stopped after <see cref="Limit"/>
/// (a bus or a notification service being started may keep it waiting). One that cannot be started
/// is said once in the log, and no more are tried.
/// </summary>
sealed class DesktopNotifier(IReadOnlyList<string> command, TextWriter log, string name, TimeSpan? limit = null) : IPolicyReport
{
    /// <summary>How long a notification may take.</summary>
    public static readonly TimeSpan Limit = TimeSpan.FromSeconds(2);

    /// <summary>The command that notifies, apart from the host's process group.</summary>
    public static readonly IReadOnlyList<string> Command = ["setsid", "notify-send"];

    /// <summary>The details a notification shows at most.</summary>
    const int DetailsShown = 3;

    readonly TimeSpan _limit = limit ?? Limit;
    int _broken;

    public void Running(int number, string hash, bool onTrial)
    {
    }

    public void Failed(string hash, string problem, IReadOnlyList<string> details)
    {
        if (Volatile.Read(ref _broken) != 0) return;
        var start = new ProcessStartInfo(command[0]) { UseShellExecute = false };
        foreach (var arg in command.Skip(1)) start.ArgumentList.Add(arg);
        start.ArgumentList.Add("--app-name=kokeWM");
        start.ArgumentList.Add($"kokeWM: the policy {problem}");
        var shown = hash == Generation.Builtin ? "the built-in policy" : $"source {hash[..Math.Min(12, hash.Length)]}";
        start.ArgumentList.Add(string.Join('\n', details.Take(DetailsShown).Prepend(shown)));
        Process process;
        try
        {
            process = Process.Start(start) ?? throw new Win32Exception("no process");
        }
        catch (Exception e) when (e is Win32Exception or IOException or InvalidOperationException)
        {
            if (Interlocked.Exchange(ref _broken, 1) == 0)
                log.WriteLine($"{name}: cannot notify ({string.Join(' ', command)}), and does not try again: {e.Message}");
            return;
        }
        _ = StopLateAsync(process);
    }

    // Waits for the notifier off the caller's thread, and stops it at the limit.
    async Task StopLateAsync(Process process)
    {
        using (process)
        {
            using var late = new CancellationTokenSource(_limit);
            try
            {
                await process.WaitForExitAsync(late.Token);
            }
            catch (OperationCanceledException)
            {
                try
                {
                    process.Kill();
                    await process.WaitForExitAsync();
                }
                catch (Exception e) when (e is InvalidOperationException or Win32Exception)
                {
                }
            }
        }
    }
}
