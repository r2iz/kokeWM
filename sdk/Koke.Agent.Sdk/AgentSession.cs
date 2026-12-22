// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using System.Globalization;
using System.Runtime.CompilerServices;

namespace Koke.Agent;

/// <summary>How a dedicated session is shown.</summary>
public enum SessionBackend
{
    /// <summary>On no screen. Its owner's requests are allowed without a click.</summary>
    Headless,

    /// <summary>In a window of the desktop, where the user allows each request.</summary>
    Nested,
}

/// <summary>What to create.</summary>
public sealed record AgentSessionOptions
{
    /// <summary>How it is shown. It is never replaced by the other one.</summary>
    public required SessionBackend Backend { get; init; }

    /// <summary>Its width in pixels.</summary>
    public int Width { get; init; } = 1280;

    /// <summary>Its height in pixels.</summary>
    public int Height { get; init; } = 800;

    /// <summary>Its scale.</summary>
    public double Scale { get; init; } = 1;
}

/// <summary>A dedicated session as kokectl tells it.</summary>
/// <param name="Id">Its id.</param>
/// <param name="Backend">How it is shown.</param>
/// <param name="State">Where it stands: <c>ready</c> to be used, or another word.</param>
/// <param name="Connections">The agents connected.</param>
/// <param name="AgentSocket">Where they connect.</param>
public sealed record AgentSessionInfo(string Id, SessionBackend Backend, string State, int Connections, string AgentSocket)
{
    internal static AgentSessionInfo Of(Wire.Session session) => new(
        session.Id,
        session.Backend switch
        {
            "headless" => SessionBackend.Headless,
            "nested" => SessionBackend.Nested,
            _ => throw AgentException.Protocol($"a session has the unknown backend '{session.Backend}'"),
        },
        session.State,
        session.Connections,
        session.AgentSocket);
}

/// <summary>An app started in a session.</summary>
/// <param name="Launch">Its number in the session.</param>
/// <param name="ProcessId">The sandbox's process, which tells nothing about the app's windows.</param>
public sealed record LaunchedApp(uint Launch, int ProcessId);

/// <summary>A desktop of its own for agents, apart from the user's. Its apps have no network, GPU or
/// files of the user; the session itself is an ordinary process of the user, not a sandbox. Not
/// available under <c>kokectl agent run</c>.</summary>
/// <example><code>
/// await using var session = await AgentSession.CreateAsync(new() { Backend = SessionBackend.Headless });
/// await session.LaunchAsync("foot", []);
/// await using var agent = await session.ConnectAsync();
/// </code></example>
public sealed class AgentSession : IAsyncDisposable
{
    private readonly Kokectl _kokectl;
    private Process? _owner;

    private AgentSession(Kokectl kokectl, AgentSessionInfo info, Process? owner)
    {
        _kokectl = kokectl;
        Info = info;
        _owner = owner;
    }

    /// <summary>Its id, for <see cref="AttachAsync(string, CancellationToken)"/> and kokectl.</summary>
    public string Id => Info.Id;

    /// <summary>The session when this object was made.</summary>
    public AgentSessionInfo Info { get; }

    /// <summary>Starts a session that ends when this object is disposed, or this process ends.</summary>
    public static Task<AgentSession> CreateAsync(AgentSessionOptions options, CancellationToken ct = default) =>
        CreateAsync(options, Kokectl.Installed, ct);

    /// <summary>Finds a running session. Disposing the object leaves the session running.</summary>
    public static Task<AgentSession> AttachAsync(string id, CancellationToken ct = default) =>
        AttachAsync(id, Kokectl.Installed, ct);

    /// <summary>The running sessions.</summary>
    public static Task<IReadOnlyList<AgentSessionInfo>> ListAsync(CancellationToken ct = default) =>
        ListAsync(Kokectl.Installed, ct);

    /// <summary>Connects an agent, which then asks for access as on the user's desktop.</summary>
    // Before the overload with a name, as KokeAgent's.
    [OverloadResolutionPriority(1)]
    public Task<KokeAgent> ConnectAsync(CancellationToken ct = default) => ConnectAsync(null, ct);

    /// <summary>Connects an agent that tells the user what it is, as
    /// <see cref="KokeAgent.ConnectAsync(AgentEndpoint, string?, CancellationToken)"/>.</summary>
    public Task<KokeAgent> ConnectAsync(string? name, CancellationToken ct = default) =>
        KokeAgent.ConnectAsync(AgentEndpoint.Session(Id), name, ct);

    /// <summary>Starts an app, without a shell. Its window may come later, or never: look for it.</summary>
    /// <exception cref="AgentException"><see cref="AgentErrorCode.OutcomeUnknown"/> when it is not
    /// known whether it was started.</exception>
    public async Task<LaunchedApp> LaunchAsync(string program, IEnumerable<string> arguments, CancellationToken ct = default)
    {
        ArgumentException.ThrowIfNullOrEmpty(program);
        try
        {
            var launched = Wire.Read<Wire.Launched>(await _kokectl.RunAsync(
                ["agent", "session", "launch", Id, "--json", "--", program, .. arguments], ct).ConfigureAwait(false));
            return new LaunchedApp(launched.Launch, launched.Pid);
        }
        catch (AgentException e) when (e.Code == AgentErrorCode.ProtocolError)
        {
            throw new AgentException(AgentErrorCode.OutcomeUnknown, $"the app may have been started: {e.Message}", e);
        }
    }

    /// <summary>Ends the session and its apps, whoever made it.</summary>
    public async Task CloseAsync(CancellationToken ct = default) =>
        await _kokectl.RunAsync(["agent", "session", "close", Id, "--json"], ct).ConfigureAwait(false);

    /// <summary>Ends the session if this object created it.</summary>
    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _owner, null) is not { } owner)
        {
            return;
        }

        using (owner)
        {
            try
            {
                await CloseAsync().ConfigureAwait(false);
            }
            catch (AgentException e) when (e.Code == AgentErrorCode.NotFound)
            {
                // Already over.
            }
            finally
            {
                // Ends it even if kokectl could not.
                owner.StandardInput.Close();
            }
        }
    }

    internal static async Task<AgentSession> CreateAsync(AgentSessionOptions options, Kokectl kokectl, CancellationToken ct)
    {
        ArgumentNullException.ThrowIfNull(options);
        var (reply, owner) = await kokectl.RunOwnedAsync(
            [
                "agent", "session", "create", options.Backend == SessionBackend.Headless ? "--headless" : "--nested",
                "--size", string.Create(CultureInfo.InvariantCulture, $"{options.Width}x{options.Height}"),
                "--scale", options.Scale.ToString(CultureInfo.InvariantCulture), "--owned", "--json",
            ],
            ct).ConfigureAwait(false);
        try
        {
            return new AgentSession(kokectl, AgentSessionInfo.Of(Wire.Read<Wire.Session>(reply)), owner);
        }
        catch
        {
            owner.StandardInput.Close();
            owner.Dispose();
            throw;
        }
    }

    internal static async Task<AgentSession> AttachAsync(string id, Kokectl kokectl, CancellationToken ct)
    {
        AgentEndpoint.CheckSessionId(id);
        var session = Wire.Read<Wire.Session>(
            await kokectl.RunAsync(["agent", "session", "attach", id, "--json"], ct).ConfigureAwait(false));
        return session.Id == id
            ? new AgentSession(kokectl, AgentSessionInfo.Of(session), null)
            : throw AgentException.Protocol("kokectl attached another session");
    }

    internal static async Task<IReadOnlyList<AgentSessionInfo>> ListAsync(Kokectl kokectl, CancellationToken ct)
    {
        var sessions = Wire.Read<Wire.Sessions>(
            await kokectl.RunAsync(["agent", "session", "list", "--json"], ct).ConfigureAwait(false));
        return [.. sessions.All.Select(AgentSessionInfo.Of)];
    }
}
