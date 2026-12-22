// SPDX-License-Identifier: GPL-3.0-or-later
using System.Net.Sockets;
using Microsoft.Win32.SafeHandles;

namespace Koke.Agent;

/// <summary>What a connection reaches.</summary>
public enum AgentEnvironment
{
    /// <summary>The user's own desktop.</summary>
    Host,

    /// <summary>A session made for agents (<see cref="AgentSession"/>).</summary>
    Dedicated,
}

/// <summary>Where an agent connects. It is always named, and never replaced by another one when
/// it cannot be reached.</summary>
public sealed class AgentEndpoint
{
    private static int _stdioTaken;
    private readonly Func<CancellationToken, Task<AgentConnection>> _open;

    private AgentEndpoint(AgentEnvironment environment, Func<CancellationToken, Task<AgentConnection>> open)
    {
        Environment = environment;
        _open = open;
    }

    /// <summary>The environment the connection must turn out to be in.</summary>
    public AgentEnvironment Environment { get; }

    /// <summary>The user's desktop, found as kokectl finds it: <c>$KOKEWM_SOCKET</c>, else
    /// <c>$XDG_RUNTIME_DIR/kokewm-$WAYLAND_DISPLAY.sock</c>, with <c>.agent</c> added.</summary>
    public static AgentEndpoint Host() => Socket(
        HostPath(Variable("KOKEWM_SOCKET"), Variable("XDG_RUNTIME_DIR"), Variable("WAYLAND_DISPLAY")),
        AgentEnvironment.Host);

    /// <summary>The dedicated session of this id.</summary>
    public static AgentEndpoint Session(string id)
    {
        CheckSessionId(id);
        return Socket(SessionPath(Variable("XDG_RUNTIME_DIR"), id), AgentEnvironment.Dedicated);
    }

    /// <summary>An agent socket at a path, which must be in the environment told.</summary>
    public static AgentEndpoint Socket(string path, AgentEnvironment environment)
    {
        ArgumentException.ThrowIfNullOrEmpty(path);
        return new(environment, ct => OpenSocketAsync(path, environment, ct));
    }

    /// <summary>The standard streams, for an agent that <c>kokectl agent run</c> started. They
    /// carry the protocol from then on: <see cref="Console.Out"/> writes to the standard error
    /// instead, and the program must not read the standard input. One connection per process.</summary>
    public static AgentEndpoint Stdio(AgentEnvironment environment = AgentEnvironment.Host) => new(environment, _ =>
    {
        if (Interlocked.Exchange(ref _stdioTaken, 1) != 0)
        {
            throw new AgentException(AgentErrorCode.ConnectionFailed, "the standard streams already carried a connection");
        }

        Console.SetOut(Console.Error);
        return Task.FromResult(new AgentConnection(Pipe(0, FileAccess.Read), Pipe(1, FileAccess.Write), hangsUp: false));
    });

    internal Task<AgentConnection> OpenAsync(CancellationToken ct) => _open(ct);

    internal static string HostPath(string? socket, string? runtimeDir, string? display)
    {
        if (string.IsNullOrEmpty(socket))
        {
            if (string.IsNullOrEmpty(display))
            {
                throw Unreachable("neither KOKEWM_SOCKET nor WAYLAND_DISPLAY is set");
            }

            var name = Path.GetFileName(display);
            if (name is "" or "." or "..")
            {
                throw Unreachable($"the Wayland display '{display}' has no socket name");
            }

            socket = Path.Combine(RuntimeDir(runtimeDir), $"kokewm-{name}.sock");
        }

        return socket + ".agent";
    }

    internal static string SessionPath(string? runtimeDir, string id) =>
        Path.Combine(RuntimeDir(runtimeDir), "kokewm-agent-sessions", id, "agent.sock");

    internal static void CheckSessionId(string id)
    {
        if (id is not { Length: 32 } || !id.All(char.IsAsciiHexDigitLower))
        {
            throw new ArgumentException("a session's id is 32 lower-case hexadecimal digits", nameof(id));
        }
    }

    private static string? Variable(string name) => System.Environment.GetEnvironmentVariable(name);

    private static string RuntimeDir(string? value) => value is ['/', ..]
        ? value
        : throw Unreachable("XDG_RUNTIME_DIR is not set to an absolute path");

    private static AgentException Unreachable(string why, Exception? inner = null) =>
        new(AgentErrorCode.ConnectionFailed, $"cannot connect to kokeWM: {why}", inner);

    // The runtime keeps copies of the standard streams, so that closing them would tell kokeWM
    // nothing (AgentConnection.HangsUp).
    private static FileStream Pipe(int descriptor, FileAccess access) =>
        new(new SafeFileHandle(descriptor, ownsHandle: false), access, bufferSize: 0);

    private static async Task<AgentConnection> OpenSocketAsync(string path, AgentEnvironment environment, CancellationToken ct)
    {
        var socket = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
        try
        {
            await socket.ConnectAsync(new UnixDomainSocketEndPoint(path), ct).ConfigureAwait(false);
        }
        catch (Exception e)
        {
            socket.Dispose();
            if (e is SocketException or ArgumentOutOfRangeException)
            {
                var hint = environment == AgentEnvironment.Host
                    ? "; agent control is off unless its config.toml has `[agent] control = true`"
                    : "";
                throw Unreachable($"{path}: {e.Message}{hint}", e);
            }

            throw;
        }

        var stream = new NetworkStream(socket, ownsSocket: true);
        return new AgentConnection(stream, stream);
    }
}
