// SPDX-License-Identifier: GPL-3.0-or-later
using System.ComponentModel;
using System.Diagnostics;
using System.Text.Json;

namespace Koke.Agent;

/// <summary>kokectl, which starts and ends dedicated sessions, as a child process per command. It
/// takes an argument list, never a shell's line.</summary>
internal sealed class Kokectl(string path)
{
    public static Kokectl Installed { get; } = new("/usr/bin/kokectl");

    /// <summary>Runs a command to its end and gives its reply.</summary>
    public async Task<JsonElement> RunAsync(IEnumerable<string> arguments, CancellationToken ct)
    {
        using var process = Start(arguments);
        process.StandardInput.Close();
        try
        {
            return await ReplyAsync(process, ct).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            process.Kill();
            throw;
        }
    }

    /// <summary>Runs a command whose standard input, left open, holds what it made alive: the
    /// process returned, which must be disposed to let go.</summary>
    public async Task<(JsonElement Reply, Process Owner)> RunOwnedAsync(IEnumerable<string> arguments, CancellationToken ct)
    {
        var process = Start(arguments);
        try
        {
            return (await ReplyAsync(process, ct).ConfigureAwait(false), process);
        }
        catch
        {
            process.StandardInput.Close();
            process.Dispose();
            throw;
        }
    }

    private Process Start(IEnumerable<string> arguments)
    {
        try
        {
            return Process.Start(new ProcessStartInfo(path, arguments)
            {
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
            })!;
        }
        catch (Win32Exception e)
        {
            throw new AgentException(AgentErrorCode.StartFailed, $"cannot run {path}: {e.Message}", e);
        }
    }

    private static async Task<JsonElement> ReplyAsync(Process process, CancellationToken ct)
    {
        var complaint = process.StandardError.ReadToEndAsync(CancellationToken.None);
        var line = await process.StandardOutput.ReadLineAsync(ct).ConfigureAwait(false);
        await process.WaitForExitAsync(ct).ConfigureAwait(false);
        JsonElement reply;
        try
        {
            reply = JsonElement.Parse(line ?? "");
            if (reply.GetProperty("ok").GetBoolean())
            {
                return reply;
            }
        }
        catch (Exception e) when (e is JsonException or InvalidOperationException or KeyNotFoundException)
        {
            // What the command left running may hold the pipe, so its end is not waited for long.
            await Task.WhenAny(complaint, Task.Delay(TimeSpan.FromSeconds(1), ct)).ConfigureAwait(false);
            var said = complaint.IsCompletedSuccessfully ? complaint.Result.Trim() : "";
            throw AgentException.Protocol($"kokectl exited with {process.ExitCode} and no reply: {said}", e);
        }

        var refusal = Wire.Read<Wire.Refusal>(reply);
        throw AgentException.Refused(refusal.Code, refusal.Error);
    }
}
