// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.ExceptionServices;
using System.Threading.Channels;
using Koke.Policy.Wire;
using Koke.Policy.Wire.V1;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

/// <summary>The handshake or the conversation broke a rule of the protocol.</summary>
sealed class SessionException(string message) : Exception(message);

/// <summary>
/// The versions of the contract a host speaks, from <paramref name="Lowest"/> to
/// <paramref name="Highest"/> (ADR-022 decisions 3, 4): its Hello says them, and kokeWM's Welcome
/// chooses one of them.
/// </summary>
readonly record struct ProtocolVersions(uint Lowest, uint Highest)
{
    public bool Contains(uint version) => version != 0 && version >= Lowest && version <= Highest;

    public override string ToString() => Lowest == Highest ? $"{Lowest}" : $"{Lowest} to {Highest}";
}

/// <summary>How a session ended without breaking the protocol.</summary>
enum SessionEnd
{
    /// <summary>kokeWM closed the connection.</summary>
    Closed,
    /// <summary>The policy asked for the host to be restarted (<see cref="GenerationalPolicy.RestartWanted"/>).</summary>
    RestartWanted,
}

/// <summary>
/// One connection to kokeWM: the handshake (Hello says the versions this host speaks, and
/// Welcome must choose one of them) and the policy's opening commands (its key bindings; from
/// version 2 a Reset and its declarations), then the answers (each after the commands the policy
/// decided along with it; from version 2 with them), until kokeWM closes it. kokeWM sends the
/// whole world after Welcome, and before any request or event whose world changed the whole
/// world again (version 1) or what changed (version 2, applied to the world held:
/// <see cref="WorldReplica"/>, which asks for the whole world with Resync when a change does not
/// apply), so the latest world is the one every decision is made on.
/// A task of its own reads the connection into an inbox, where the generations offered to the
/// session wait their turn too: a generation is swapped in between two messages, never in the
/// middle of reading one (m3-plan 3.29).
/// </summary>
sealed class PolicySession(Stream input, Stream output, GenerationalPolicy policy, string hostName, ProtocolVersions? versions = null)
{
    /// <summary>
    /// The highest and the lowest protocol version this host speaks (ADR-022 decision 4's table:
    /// M6's [2, 3], k = 2; J-273; M7's [2, 4] from E4, J-6272; M8's [2, 5] from step K,
    /// m8-stage5-freeze 2: a session below 5 gets its commands without version 5's parts,
    /// <see cref="TierGate"/>). Stage 6 adds WarpCursor, SetTiled and ManageReply.tiled.
    /// Stage 7 adds only what kokeWM tells: a window's modal, toplevel_tag and
    /// toplevel_description, and the bell. Stage 8 adds ShowOverlay and the user's messages
    /// (ADR-047).
    /// </summary>
    public const uint ProtocolVersion = 8, MinProtocolVersion = 2;

    /// <summary>The protocol versions this host speaks.</summary>
    public static readonly ProtocolVersions Speaks = new(MinProtocolVersion, ProtocolVersion);

    readonly ProtocolVersions _versions = versions ?? Speaks;

    /// <summary>What the session handles next: a message, a generation to swap in, or the connection's end.</summary>
    abstract record Input
    {
        public sealed record Message(ToPolicy Body) : Input;
        public sealed record Swap(PolicyImage Image) : Input;
        public sealed record End(Exception? Error) : Input;
    }

    readonly FrameWriter _writer = new(output);
    readonly WorldReplica _replica = new();
    readonly Channel<Input> _inbox = Channel.CreateUnbounded<Input>(new UnboundedChannelOptions { SingleReader = true });

    /// <summary>
    /// Offers a generation to swap in (from any thread). The first offered before Welcome is the
    /// first generation, and those after it are swapped in, in order, right after it starts.
    /// </summary>
    public void Offer(PolicyImage image) => _inbox.Writer.TryWrite(new Input.Swap(image));

    /// <summary>
    /// Sends Hello, checks Welcome, starts the policy (its UI sized by the caps Welcome announces)
    /// and sends its opening commands, then answers every message until the end of the stream, or
    /// until the policy wants the host restarted.
    /// </summary>
    public async Task<SessionEnd> RunAsync(CancellationToken ct = default)
    {
        var hello = new Hello { ProtocolVersion = _versions.Highest, MinVersion = _versions.Lowest, HostName = hostName };
        await _writer.WriteFrameAsync(new FromPolicy { Hello = hello }, ct);
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(ct);
        var reading = ReadAsync(stop.Token);
        try
        {
            var (welcome, offered) = await WelcomeAsync(ct);
            if (!_versions.Contains(welcome.ProtocolVersion))
                throw new SessionException($"kokeWM chose protocol version {welcome.ProtocolVersion}, this host speaks {_versions}");
            if (welcome.ProtocolVersion >= 2)
            {
                // A generation's opening declares what the world decides (its groups): it waits
                // for the world kokeWM sends right after Welcome.
                if (await WorldAsync(offered, ct) is not { } world) return SessionEnd.Closed;
                _replica.Full(world);
                policy.See(_replica.World!);
            }
            await WriteAsync(policy.Start(welcome.ProtocolVersion, offered.FirstOrDefault(), WireMapping.NodeLimitOf(welcome)), ct);
            foreach (var image in offered.Skip(1)) await WriteAsync(policy.Swap(image), ct);
            if (policy.RestartWanted) return SessionEnd.RestartWanted;
            while (true)
            {
                var frames = await _inbox.Reader.ReadAsync(ct) switch
                {
                    Input.Message m => Answer(m.Body),
                    Input.Swap s => policy.Swap(s.Image),
                    Input.End { Error: { } error } => Rethrow(error),
                    _ => null,
                };
                if (frames is null) return SessionEnd.Closed;
                await WriteAsync(frames, ct);
                if (policy.RestartWanted) return SessionEnd.RestartWanted;
            }
        }
        finally
        {
            stop.Cancel();
            await reading;
        }
    }

    // Waits for Welcome, and the generations offered meanwhile.
    async Task<(Welcome, List<PolicyImage>)> WelcomeAsync(CancellationToken ct)
    {
        List<PolicyImage> offered = [];
        while (true)
        {
            switch (await _inbox.Reader.ReadAsync(ct))
            {
                case Input.Swap s:
                    offered.Add(s.Image);
                    break;
                case Input.Message { Body.MsgCase: ToPolicy.MsgOneofCase.Welcome } m:
                    return (m.Body.Welcome, offered);
                case Input.Message m:
                    throw new SessionException($"expected Welcome, got {m.Body.MsgCase}");
                case Input.End { Error: { } error }:
                    return Rethrow<(Welcome, List<PolicyImage>)>(error);
                default:
                    throw new SessionException("kokeWM closed the connection before Welcome");
            }
        }
    }

    // Waits for the whole world kokeWM sends right after Welcome (the policy's opening declares
    // what that world decides, its groups say), and the generations offered meanwhile; null when
    // the connection ends first.
    async Task<W.World?> WorldAsync(List<PolicyImage> offered, CancellationToken ct)
    {
        while (true)
        {
            switch (await _inbox.Reader.ReadAsync(ct))
            {
                case Input.Swap s:
                    offered.Add(s.Image);
                    break;
                case Input.Message { Body.MsgCase: ToPolicy.MsgOneofCase.FullState } m:
                    return m.Body.FullState;
                case Input.Message m:
                    throw new SessionException($"expected the whole world after Welcome, got {m.Body.MsgCase}");
                case Input.End { Error: { } error }:
                    return Rethrow<W.World?>(error);
                default:
                    return null;
            }
        }
    }

    // What the host sends on `message`.
    IReadOnlyList<FromPolicy> Answer(ToPolicy message)
    {
        IReadOnlyList<FromPolicy> frames;
        switch (message.MsgCase)
        {
            case ToPolicy.MsgOneofCase.Ping:
                frames = [new FromPolicy { Pong = new Pong { Nonce = message.Ping.Nonce } }];
                break;
            case ToPolicy.MsgOneofCase.FullState:
                _replica.Full(message.FullState);
                policy.See(_replica.World!);
                frames = [];
                break;
            case ToPolicy.MsgOneofCase.WorldDelta:
                frames = _replica.Delta(message.WorldDelta).Follow switch
                {
                    WorldFollow.Held => Seen(),
                    WorldFollow.Resync => [new FromPolicy { Resync = new Empty() }],
                    _ => [],
                };
                break;
            case ToPolicy.MsgOneofCase.Request:
                frames = policy.Decide(message.Request);
                break;
            case ToPolicy.MsgOneofCase.Event:
                frames = policy.Notify(message.Event);
                break;
            case ToPolicy.MsgOneofCase.None:
                // A kind of message newer than this host.
                frames = [];
                break;
            default:
                throw new SessionException($"unexpected {message.MsgCase} after the handshake");
        }
        policy.Tick();
        return frames;
    }

    // The policy decides on the world held now.
    IReadOnlyList<FromPolicy> Seen()
    {
        policy.See(_replica.World!);
        return [];
    }

    async Task WriteAsync(IReadOnlyList<FromPolicy> frames, CancellationToken ct)
    {
        foreach (var frame in frames) await _writer.WriteFrameAsync(frame, ct);
    }

    // Reads the connection into the inbox, each message parsed before the next is read (the
    // reader's memory is good until then), and its end last.
    async Task ReadAsync(CancellationToken ct)
    {
        var reader = new FrameReader(input);
        Exception? error = null;
        try
        {
            while (await reader.ReadFrameAsync(ct) is { } body)
                _inbox.Writer.TryWrite(new Input.Message(ToPolicy.Parser.ParseFrom(body.Span)));
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
        }
        catch (Exception e)
        {
            error = e;
        }
        _inbox.Writer.TryWrite(new Input.End(error));
    }

    static IReadOnlyList<FromPolicy> Rethrow(Exception error) => Rethrow<IReadOnlyList<FromPolicy>>(error);

    static T Rethrow<T>(Exception error)
    {
        ExceptionDispatchInfo.Throw(error);
        return default!;
    }
}
