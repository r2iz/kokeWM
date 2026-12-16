// SPDX-License-Identifier: GPL-3.0-or-later
using System.Net.Sockets;
using Koke.Policy.Wire;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>kokeWM's end of a connection: frames out and in.</summary>
sealed class KokeWmEnd(int fd) : IDisposable
{
    readonly Socket _socket = new(new SafeSocketHandle(fd, ownsHandle: true));
    NetworkStream? _stream;
    FrameReader? _reader;
    FrameWriter? _writer;

    NetworkStream Stream => _stream ??= new NetworkStream(_socket, ownsSocket: false);

    public async Task<FromPolicy?> ReceiveAsync()
    {
        _reader ??= new FrameReader(Stream);
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        return await _reader.ReadFrameAsync(timeout.Token) is { } body ? FromPolicy.Parser.ParseFrom(body.Span) : null;
    }

    public ValueTask SendAsync(ToPolicy message) => (_writer ??= new FrameWriter(Stream)).WriteFrameAsync(message);

    public void Close() => _socket.Shutdown(SocketShutdown.Send);

    public void Dispose()
    {
        _stream?.Dispose();
        _socket.Dispose();
    }
}
