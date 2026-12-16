// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Wire;

namespace Koke.Policy.Tests;

/// <summary>A read-only stream that hands out at most one byte per read.</summary>
sealed class TrickleStream(byte[] bytes) : MemoryStream(bytes, writable: false)
{
    public override int Read(byte[] buffer, int offset, int count) => base.Read(buffer, offset, Math.Min(count, 1));
    public override int Read(Span<byte> buffer) => base.Read(buffer[..Math.Min(buffer.Length, 1)]);
    public override ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken ct = default) =>
        ValueTask.FromResult(Read(buffer.Span));
    public override Task<int> ReadAsync(byte[] buffer, int offset, int count, CancellationToken ct) =>
        Task.FromResult(Read(buffer, offset, count));
}

/// <summary>A one-byte-per-read stream whose reader must stop after its bytes: a further read fails the test.</summary>
sealed class EndlessAfterStream(byte[] bytes) : Stream
{
    readonly TrickleStream _inner = new(bytes);

    public override int Read(Span<byte> buffer) =>
        _inner.Position < _inner.Length
            ? _inner.Read(buffer)
            : throw new InvalidOperationException("the reader waited for more bytes");
    public override int Read(byte[] buffer, int offset, int count) => Read(buffer.AsSpan(offset, count));
    public override ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken ct = default) =>
        ValueTask.FromResult(Read(buffer.Span));
    public override Task<int> ReadAsync(byte[] buffer, int offset, int count, CancellationToken ct) =>
        Task.FromResult(Read(buffer, offset, count));
    public override bool CanRead => true;
    public override bool CanSeek => false;
    public override bool CanWrite => false;
    public override long Length => throw new NotSupportedException();
    public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }
    public override void Flush() { }
    public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();
    public override void SetLength(long value) => throw new NotSupportedException();
    public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
}

/// <summary>A write-only stream that counts the writes it receives and keeps their bytes.</summary>
sealed class CountingStream : Stream
{
    readonly MemoryStream _bytes = new();

    public int Writes { get; private set; }

    public byte[] ToArray() => _bytes.ToArray();

    public override void Write(byte[] buffer, int offset, int count) => Write(buffer.AsSpan(offset, count));

    public override void Write(ReadOnlySpan<byte> buffer)
    {
        Writes++;
        _bytes.Write(buffer);
    }

    public override Task WriteAsync(byte[] buffer, int offset, int count, CancellationToken ct)
    {
        Write(buffer.AsSpan(offset, count));
        return Task.CompletedTask;
    }

    public override ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken ct = default)
    {
        Write(buffer.Span);
        return ValueTask.CompletedTask;
    }

    public override bool CanRead => false;
    public override bool CanSeek => false;
    public override bool CanWrite => true;
    public override long Length => throw new NotSupportedException();
    public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }
    public override void Flush() { }
    public override int Read(byte[] buffer, int offset, int count) => throw new NotSupportedException();
    public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();
    public override void SetLength(long value) => throw new NotSupportedException();
}

static class FrameBytes
{
    /// <summary>The messages framed by Google.Protobuf's own delimited writer.</summary>
    public static byte[] Of(params IMessage[] messages)
    {
        var ms = new MemoryStream();
        foreach (var m in messages) m.WriteDelimitedTo(ms);
        return ms.ToArray();
    }

    public static async Task<List<T>> ReadAll<T>(byte[] bytes, MessageParser<T> parser) where T : IMessage<T>
    {
        var reader = new FrameReader(new MemoryStream(bytes));
        var list = new List<T>();
        while (await reader.ReadFrameAsync() is { } body) list.Add(parser.ParseFrom(body.Span));
        return list;
    }
}
