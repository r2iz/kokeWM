// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Koke.Agent;

/// <summary>An agent's connection to kokeWM. Its grants live as long as it does: keep it in a
/// variable of the REPL, and dispose it to return everything.</summary>
/// <example><code>
/// await using var agent = await KokeAgent.ConnectAsync(AgentEndpoint.Host());
/// await using var screen = await agent.RequestScreenAsync(AgentTarget.Window(id));
/// await using var input = await agent.RequestInputAsync(AgentTarget.Window(id));
/// var seen = await screen.ObserveAsync();
/// await input.ClickAsync(seen.At(420, 180));
/// </code></example>
public sealed class KokeAgent : IAsyncDisposable
{
    private readonly AgentConnection _connection;
    private readonly AgentWaits _waits;
    private readonly ReplySlot _requesting = new();

    private KokeAgent(AgentConnection connection, AgentEnvironment environment, Wire.Hello hello)
    {
        _connection = connection;
        _waits = new AgentWaits(connection);
        Environment = environment;
        PeerId = hello.Peer;
        Capabilities = hello.Capabilities.ToHashSet();
    }

    /// <summary>The number the panel and <c>kokectl agent list</c> show for this connection.</summary>
    public ulong PeerId { get; }

    /// <summary>What the connection reaches.</summary>
    public AgentEnvironment Environment { get; }

    /// <summary>The optional parts of the protocol this kokeWM has.</summary>
    public IReadOnlySet<string> Capabilities { get; }

    /// <summary>Connects to <paramref name="endpoint"/> and to nothing else. It asks for no
    /// access yet.</summary>
    public static async Task<KokeAgent> ConnectAsync(AgentEndpoint endpoint, CancellationToken ct = default)
    {
        ArgumentNullException.ThrowIfNull(endpoint);
        var connection = await endpoint.OpenAsync(ct).ConfigureAwait(false);
        try
        {
            var hello = await connection.GreetAsync(ct).ConfigureAwait(false);
            var expected = endpoint.Environment == AgentEnvironment.Host ? "host" : "dedicated";
            return hello.Environment == expected
                ? new KokeAgent(connection, endpoint.Environment, hello)
                : throw new AgentException(
                    AgentErrorCode.EnvironmentMismatch, $"the connection is to a '{hello.Environment}' kokeWM, not to a '{expected}' one");
        }
        catch
        {
            connection.Dispose();
            throw;
        }
    }

    /// <summary>Asks to see the target, and returns once the user has allowed it and is shown
    /// so. It gives no control. Cancelling withdraws the request.</summary>
    /// <exception cref="AgentException"><see cref="AgentErrorCode.RequestEnded"/> when the user
    /// denies it or does not answer.</exception>
    public async Task<ScreenGrant> RequestScreenAsync(AgentTarget target, CancellationToken ct = default) =>
        new(_connection, _waits, await RequestAsync("screen", target, null, ct).ConfigureAwait(false));

    /// <summary>Asks to control the target, and returns once the user has allowed it and is
    /// shown so. It gives no sight of it. Cancelling withdraws the request.</summary>
    /// <exception cref="AgentException"><see cref="AgentErrorCode.RequestEnded"/> when the user
    /// denies it or does not answer.</exception>
    public async Task<InputGrant> RequestInputAsync(AgentTarget target, SeatMode? seat = null, CancellationToken ct = default) =>
        new(_connection, await RequestAsync("input", target, seat, ct).ConfigureAwait(false));

    /// <summary>The grants of this connection now.</summary>
    public async Task<AgentStatus> GetStatusAsync(CancellationToken ct = default)
    {
        var status = await StatusAsync(ct).ConfigureAwait(false);
        return new AgentStatus(status.Revision, [.. status.Grants.Select(GrantInfo.Of)]);
    }

    /// <summary>Waits until the grants of this connection change from <paramref name="since"/>.</summary>
    public Task<WaitResult> WaitForGrantChangeAsync(AgentStatus since, TimeSpan timeout, CancellationToken ct = default) =>
        WaitForGrantsAsync(since.Revision, timeout, ct);

    /// <summary>Closes the connection, which returns every grant and withdraws every request.</summary>
    public async ValueTask DisposeAsync()
    {
        try
        {
            if (!_connection.HangsUp)
            {
                await ReturnAllAsync().WaitAsync(TimeSpan.FromSeconds(2)).ConfigureAwait(false);
            }
        }
        catch (Exception e) when (e is AgentException or TimeoutException)
        {
            // The connection is over, or kokeWM ends the grants in its own time.
        }
        finally
        {
            _connection.Dispose();
        }
    }

    private Task<WaitResult> WaitForGrantsAsync(ulong since, TimeSpan timeout, CancellationToken ct) =>
        _waits.WaitAsync(() => new JsonObject { ["for"] = "grant", ["since"] = since }, timeout, AgentWaits.Turn, ct);

    private async Task<Wire.Status> StatusAsync(CancellationToken ct) => Wire.Read<Wire.Status>(
        await _connection.CallAsync(new JsonObject { ["op"] = "status" }, ct).ConfigureAwait(false));

    private async Task ReturnAllAsync()
    {
        foreach (var grant in (await StatusAsync(CancellationToken.None).ConfigureAwait(false)).Grants)
        {
            await WithdrawAsync(grant.Number).ConfigureAwait(false);
        }
    }

    private async Task<Wire.Grant> RequestAsync(string access, AgentTarget target, SeatMode? seat, CancellationToken ct)
    {
        ArgumentNullException.ThrowIfNull(target);
        var request = new JsonObject { ["op"] = "request", ["access"] = access };
        target.WriteTo(request);
        if (seat is { } mode)
        {
            request["seat"] = mode == SeatMode.Existing ? "existing" : "separate";
        }

        await _requesting.EnterAsync(ct).ConfigureAwait(false);
        var last = Task.CompletedTask;
        try
        {
            var filed = await _connection.SendAsync(request, ct).ConfigureAwait(false);
            last = filed;
            try
            {
                var requested = Wire.Read<Wire.Requested>(await filed.WaitAsync(ct).ConfigureAwait(false));
                return await ActiveAsync(requested, ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                last = WithdrawAsync(filed);
                throw;
            }
        }
        finally
        {
            _requesting.LeaveAfter(last);
        }
    }

    private async Task<Wire.Grant> ActiveAsync(Wire.Requested requested, CancellationToken ct)
    {
        var status = new Wire.Status(requested.Revision, requested.Grants);
        while (true)
        {
            var grant = status.Grants.FirstOrDefault(g => g.Number == requested.Grant)
                ?? throw new AgentException(AgentErrorCode.RequestEnded, "the request was denied, expired or was withdrawn");
            if (grant.State == "active")
            {
                return grant;
            }

            // kokeWM ends the request when nobody answers it.
            await WaitForGrantsAsync(status.Revision, TimeSpan.MaxValue, ct).ConfigureAwait(false);
            status = await StatusAsync(ct).ConfigureAwait(false);
        }
    }

    /// <summary>Withdraws the caller's own request by its number, once kokeWM has given it one.</summary>
    private async Task WithdrawAsync(Task<JsonElement> filed)
    {
        try
        {
            await WithdrawAsync(Wire.Read<Wire.Requested>(await filed.ConfigureAwait(false)).Grant).ConfigureAwait(false);
        }
        catch (AgentException)
        {
            // Refused, so that there is nothing to withdraw.
        }
    }

    private async Task WithdrawAsync(ulong grant)
    {
        try
        {
            await _connection.CallAsync(
                new JsonObject { ["op"] = "release", ["grant"] = grant }, CancellationToken.None).ConfigureAwait(false);
        }
        catch (AgentException)
        {
            // Already over, or the connection and all its grants are.
        }
    }
}
