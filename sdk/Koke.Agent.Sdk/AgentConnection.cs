// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Koke.Agent;

/// <summary>One connection: requests go out in order, replies come back by their id. When it is
/// lost it stays lost, since its grants went with it.</summary>
internal sealed class AgentConnection : IDisposable
{
    private const int DefaultMaxLine = 16 * 1024;
    private const int MaxReplyBound = 1 << 20;
    private readonly Stream _input;
    private readonly Stream _output;
    private readonly SemaphoreSlim _writing = new(1);
    private readonly Lock _lock = new();
    private readonly Dictionary<uint, Call> _calls = [];
    private AgentException? _lost;
    private uint _lastId;
    private int _maxRequest = DefaultMaxLine;
    private volatile int _maxReply = 64 * 1024;
    private bool _greeted;

    /// <param name="input">The replies.</param>
    /// <param name="output">The requests.</param>
    /// <param name="hangsUp">Whether closing the streams tells kokeWM that the agent is gone.</param>
    public AgentConnection(Stream input, Stream output, bool hangsUp = true)
    {
        HangsUp = hangsUp;
        _input = input;
        _output = output;
        _ = ReceiveAsync();
    }

    public bool HangsUp { get; }

    private sealed record Call(bool Acts, TaskCompletionSource<JsonElement> Reply);

    /// <summary>Agrees on the protocol, for an agent that calls itself <paramref name="name"/>.</summary>
    /// <returns>kokeWM's greeting, and the name if it took it.</returns>
    public async Task<(Wire.Hello Hello, string? Name)> GreetAsync(string? name, CancellationToken ct)
    {
        JsonElement reply;
        try
        {
            reply = await CallAsync(Greeting(name), ct).ConfigureAwait(false);
        }
        catch (AgentException e) when (name is not null && e.Code == AgentErrorCode.InvalidRequest)
        {
            // The name is no good, or this kokeWM is one that knows no names.
            name = null;
            reply = await CallAsync(Greeting(null), ct).ConfigureAwait(false);
        }

        var hello = Wire.Read<Wire.Hello>(reply);
        if (hello.Version != 2)
        {
            throw new AgentException(AgentErrorCode.Unsupported, $"kokeWM answers with agent protocol {hello.Version}");
        }

        _greeted = true;
        _maxRequest = hello.MaxRequest;
        _maxReply = Math.Clamp(hello.MaxReply, DefaultMaxLine, MaxReplyBound);
        return (hello, name);
    }

    /// <summary>The grants of the connection now.</summary>
    public async Task<Wire.Status> StatusAsync(CancellationToken ct) =>
        Wire.Read<Wire.Status>(await CallAsync(new JsonObject { ["op"] = "status" }, ct).ConfigureAwait(false));

    /// <summary>Sends a request and waits for its reply. Cancelled once sent, the request still
    /// runs its course, and its reply is dropped.</summary>
    public async Task<JsonElement> CallAsync(JsonObject request, CancellationToken ct, bool acts = false)
    {
        var reply = await SendAsync(request, ct, acts).ConfigureAwait(false);
        return await reply.WaitAsync(ct).ConfigureAwait(false);
    }

    /// <summary>Sends a request; the inner task is its reply. <paramref name="acts"/> tells a
    /// request that changes something a lost reply leaves in doubt.</summary>
    public async Task<Task<JsonElement>> SendAsync(JsonObject request, CancellationToken ct, bool acts = false)
    {
        await _writing.WaitAsync(ct).ConfigureAwait(false);
        try
        {
            var id = checked(_lastId + 1);
            request["id"] = id;
            byte[] line = [.. JsonSerializer.SerializeToUtf8Bytes(request), (byte)'\n'];
            if (line.Length > _maxRequest)
            {
                throw new AgentException(AgentErrorCode.InvalidRequest, $"a request of {line.Length} bytes is past the limit of {_maxRequest}");
            }

            var call = new Call(acts, new(TaskCreationOptions.RunContinuationsAsynchronously));
            lock (_lock)
            {
                if (_lost is { } lost)
                {
                    throw new AgentException(lost.Code, lost.Message, lost);
                }

                _calls.Add(id, call);
                _lastId = id;
            }

            // Observed here, since a cancelled caller no longer waits for it.
            _ = call.Reply.Task.ContinueWith(t => _ = t.Exception, TaskScheduler.Default);
            try
            {
                // Never cancelled: half a line would break every later request.
                await _output.WriteAsync(line, CancellationToken.None).ConfigureAwait(false);
                await _output.FlushAsync(CancellationToken.None).ConfigureAwait(false);
            }
            catch (Exception e) when (e is IOException or ObjectDisposedException)
            {
                Lose(new AgentException(AgentErrorCode.ConnectionClosed, "the connection to kokeWM is lost", e));
            }

            return call.Reply.Task;
        }
        finally
        {
            _writing.Release();
        }
    }

    public void Dispose() =>
        Lose(new AgentException(AgentErrorCode.ConnectionClosed, "the connection was closed by its owner"));

    private static JsonObject Greeting(string? name)
    {
        var hello = new JsonObject { ["op"] = "hello", ["version"] = 2 };
        if (name is not null)
        {
            hello["name"] = name;
        }

        return hello;
    }

    private async Task ReceiveAsync()
    {
        try
        {
            var buffer = new byte[DefaultMaxLine];
            var filled = 0;
            while (true)
            {
                var read = await _input.ReadAsync(buffer.AsMemory(filled)).ConfigureAwait(false);
                if (read == 0)
                {
                    throw new AgentException(AgentErrorCode.ConnectionClosed, "kokeWM closed the connection");
                }

                var unseen = filled;
                filled += read;
                var start = 0;
                for (int end; (end = buffer.AsSpan(unseen, filled - unseen).IndexOf((byte)'\n')) >= 0; start = unseen)
                {
                    end += unseen;
                    Receive(buffer.AsMemory(start, end - start));
                    unseen = end + 1;
                }

                buffer.AsSpan(start, filled - start).CopyTo(buffer);
                filled -= start;
                if (filled >= _maxReply)
                {
                    throw AgentException.Protocol($"a reply is past the limit of {_maxReply} bytes");
                }

                if (filled == buffer.Length)
                {
                    Array.Resize(ref buffer, Math.Min(buffer.Length * 2, _maxReply));
                }
            }
        }
        catch (AgentException e)
        {
            Lose(e);
        }
        catch (Exception e)
        {
            Lose(new AgentException(AgentErrorCode.ConnectionClosed, "the connection to kokeWM is lost", e));
        }
    }

    private void Receive(ReadOnlyMemory<byte> line)
    {
        JsonElement reply;
        try
        {
            reply = JsonElement.Parse(line.Span);
        }
        catch (JsonException e)
        {
            throw AgentException.Protocol("a reply is not JSON", e);
        }

        if (reply.ValueKind != JsonValueKind.Object
            || !reply.TryGetProperty("ok", out var ok) || ok.ValueKind is not (JsonValueKind.True or JsonValueKind.False))
        {
            throw AgentException.Protocol("a reply does not tell its success");
        }

        Call? call = null;
        if (reply.TryGetProperty("id", out var id) && id.ValueKind == JsonValueKind.Number && id.TryGetUInt32(out var number))
        {
            lock (_lock)
            {
                _calls.Remove(number, out call);
            }
        }

        if (call is null)
        {
            throw _greeted
                ? AgentException.Protocol("a reply answers no request")
                : new AgentException(AgentErrorCode.Unsupported, $"kokeWM does not speak agent protocol 2: {Text(reply, "error")}");
        }

        if (ok.ValueKind == JsonValueKind.True)
        {
            call.Reply.TrySetResult(reply);
        }
        else
        {
            call.Reply.TrySetException(AgentException.Refused(Text(reply, "code"), Text(reply, "error")));
        }
    }

    private static string? Text(JsonElement reply, string name) =>
        reply.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String ? value.GetString() : null;

    private void Lose(AgentException why)
    {
        Call[] calls;
        lock (_lock)
        {
            if (_lost is not null)
            {
                return;
            }

            _lost = why;
            calls = [.. _calls.Values];
            _calls.Clear();
        }

        _output.Dispose();
        _input.Dispose();
        foreach (var call in calls)
        {
            call.Reply.TrySetException(call.Acts
                ? new AgentException(AgentErrorCode.OutcomeUnknown, $"the action may have been done: {why.Message}", why)
                : new AgentException(why.Code, why.Message, why));
        }
    }
}
