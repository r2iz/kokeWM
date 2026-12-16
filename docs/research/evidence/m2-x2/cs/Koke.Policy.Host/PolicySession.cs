using Koke.Policy.Wire;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

/// <summary>The handshake or the conversation broke a rule of the protocol.</summary>
public sealed class SessionException(string message) : Exception(message);

/// <summary>One connection to the compositor: the handshake, then one answer per message.</summary>
public sealed class PolicySession
{
    /// <summary>The protocol version this host speaks.</summary>
    public const uint ProtocolVersion = 1;

    const string HostName = "koke-policy-x2";

    readonly FrameReader _reader;
    readonly FrameWriter _writer;

    /// <summary>A session reading from <paramref name="input"/> and writing to <paramref name="output"/>.</summary>
    public PolicySession(Stream input, Stream output)
    {
        _reader = new FrameReader(input);
        _writer = new FrameWriter(output);
    }

    /// <summary>Runs until the compositor closes the connection.</summary>
    public async Task RunAsync(CancellationToken ct = default)
    {
        var hello = new Hello { ProtocolVersion = ProtocolVersion, HostName = HostName };
        await _writer.WriteFrameAsync(new FromPolicy { Hello = hello }, ct);
        var first = await ReadAsync(ct) ?? throw new SessionException("the compositor closed before Welcome");
        if (first.MsgCase != ToPolicy.MsgOneofCase.Welcome)
            throw new SessionException($"expected Welcome, got {first.MsgCase}");
        if (first.Welcome.ProtocolVersion != ProtocolVersion)
            throw new SessionException($"the compositor speaks version {first.Welcome.ProtocolVersion}");
        while (await ReadAsync(ct) is { } msg)
        {
            FromPolicy? answer = msg.MsgCase switch
            {
                ToPolicy.MsgOneofCase.Ping => new FromPolicy { Pong = new Pong { Nonce = msg.Ping.Nonce } },
                ToPolicy.MsgOneofCase.Request => new FromPolicy { Reply = SpikePolicy.Decide(msg.Request) },
                ToPolicy.MsgOneofCase.FullState => new FromPolicy { Reply = SpikePolicy.OnFullState(msg.FullState) },
                ToPolicy.MsgOneofCase.None => null,
                _ => throw new SessionException($"unexpected {msg.MsgCase} after the handshake"),
            };
            if (answer is not null) await _writer.WriteFrameAsync(answer, ct);
        }
    }

    async ValueTask<ToPolicy?> ReadAsync(CancellationToken ct) =>
        await _reader.ReadFrameAsync(ct) is { } body ? ToPolicy.Parser.ParseFrom(body.Span) : null;
}

/// <summary>The spike's fixed decisions, mirrored by the Rust driver's checks.</summary>
public static class SpikePolicy
{
    /// <summary>The reply to a decision request.</summary>
    public static Reply Decide(Request request) => request.KindCase switch
    {
        Request.KindOneofCase.Manage => new Reply
        {
            Seq = request.Seq,
            Manage = new ManageReply
            {
                Rect = new Rect
                {
                    X = (request.Manage.Id?.Index ?? 0) * 10.0,
                    Y = (request.Manage.Id?.Generation ?? 0) * 10.0,
                    Width = 640,
                    Height = 480,
                },
                Focus = true,
                Decoration = DecorationMode.Client,
            },
        },
        Request.KindOneofCase.Binding => new Reply
        {
            Seq = request.Seq,
            Commands = new Commands
            {
                Commands_ =
                {
                    new Command { Focus = new Focus { Id = new PolicyWindowId { Index = request.Binding.Callback, Generation = 1 } } },
                },
            },
        },
        Request.KindOneofCase.Activate => new Reply { Seq = request.Seq, Allow = true },
        _ => new Reply { Seq = request.Seq },
    };

    /// <summary>The reply to a full-state resend.</summary>
    public static Reply OnFullState(FullState state)
    {
        var commands = new Commands();
        foreach (var w in state.World?.Windows.Take(4) ?? [])
        {
            var g = w.Geometry ?? new Rect();
            var rect = new Rect { X = g.X + 1, Y = g.Y + 1, Width = g.Width, Height = g.Height };
            commands.Commands_.Add(new Command { Place = new Place { Id = w.Id?.Clone(), Rect = rect } });
        }
        return new Reply { Seq = state.Seq, Commands = commands };
    }
}
