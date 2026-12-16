// SPDX-License-Identifier: MIT
using System.Buffers;
using System.Numerics;
using Google.Protobuf;

namespace Koke.Policy.Wire;

/// <summary>Limits of the length-delimited framing shared with kokeWM.</summary>
public static class Frames
{
    /// <summary>Largest frame body either side accepts (1 MiB).</summary>
    public const int DefaultMaxFrame = 1 << 20;
}

/// <summary>Why the byte stream cannot be read or written as frames.</summary>
public enum WireError
{
    /// <summary>A body is larger than the cap, or its length prefix is longer than the cap needs.</summary>
    FrameTooLarge,
    /// <summary>The stream ended inside a frame.</summary>
    UnexpectedEof,
}

/// <summary>A framing failure; the connection cannot continue.</summary>
public sealed class WireException(WireError error, string message) : Exception(message)
{
    /// <summary>What went wrong.</summary>
    public WireError Error { get; } = error;
}

/// <summary>Reads frame bodies from a stream that may deliver them in arbitrary pieces.</summary>
public sealed class FrameReader
{
    readonly Stream _stream;
    readonly int _max;
    readonly int _maxPrefix;
    byte[] _buf = new byte[4096];
    int _start;
    int _end;

    /// <summary>A reader that rejects bodies longer than <paramref name="maxFrame"/> bytes.</summary>
    public FrameReader(Stream stream, int maxFrame = Frames.DefaultMaxFrame)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(maxFrame);
        _stream = stream;
        _max = maxFrame;
        // The varint bytes the cap needs: 3 for 1 MiB.
        _maxPrefix = Math.Max(1, (32 - BitOperations.LeadingZeroCount((uint)maxFrame) + 6) / 7);
    }

    /// <summary>
    /// The next frame body, or null at a clean end of stream. The memory is valid until the next call.
    /// </summary>
    public async ValueTask<ReadOnlyMemory<byte>?> ReadFrameAsync(CancellationToken ct = default)
    {
        if (_start == _end) _start = _end = 0;
        int prefix, length;
        while (!TryReadPrefix(out prefix, out length))
        {
            if (await FillAsync(_maxPrefix, ct)) continue;
            if (_start == _end) return null;
            throw new WireException(WireError.UnexpectedEof, "the stream ended inside a length prefix");
        }
        int total = prefix + length;
        while (_end - _start < total)
        {
            if (!await FillAsync(total, ct))
                throw new WireException(WireError.UnexpectedEof, "the stream ended inside a frame");
        }
        var body = new ReadOnlyMemory<byte>(_buf, _start + prefix, length);
        _start += total;
        return body;
    }

    // Fails as soon as the prefix is over the cap: by its value, or by running past the bytes the
    // cap needs, without waiting for the rest of it.
    bool TryReadPrefix(out int prefix, out int length)
    {
        ulong value = 0;
        int available = _end - _start;
        for (int i = 0; i < _maxPrefix && i < available; i++)
        {
            byte b = _buf[_start + i];
            value |= (ulong)(b & 0x7F) << (7 * i);
            if ((b & 0x80) != 0) continue;
            if (value > (ulong)_max) throw TooLarge(value.ToString());
            prefix = i + 1;
            length = (int)value;
            return true;
        }
        if (available >= _maxPrefix) throw TooLarge("more");
        prefix = length = 0;
        return false;
    }

    WireException TooLarge(string announced) =>
        new(WireError.FrameTooLarge, $"a frame announces {announced} bytes, over the {_max}-byte cap");

    // Reads more bytes, with room for `needed` bytes from the frame's start; false at the end of the stream.
    async ValueTask<bool> FillAsync(int needed, CancellationToken ct)
    {
        if (_start + needed > _buf.Length)
        {
            int pending = _end - _start;
            byte[] target = needed > _buf.Length ? new byte[Math.Max(needed, _buf.Length * 2)] : _buf;
            Buffer.BlockCopy(_buf, _start, target, 0, pending);
            _buf = target;
            _start = 0;
            _end = pending;
        }
        int n = await _stream.ReadAsync(_buf.AsMemory(_end), ct);
        _end += n;
        return n > 0;
    }
}

/// <summary>Writes each message as one frame with a single write.</summary>
public sealed class FrameWriter
{
    readonly Stream _stream;
    readonly int _max;

    /// <summary>A writer that refuses bodies longer than <paramref name="maxFrame"/> bytes.</summary>
    public FrameWriter(Stream stream, int maxFrame = Frames.DefaultMaxFrame)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(maxFrame);
        _stream = stream;
        _max = maxFrame;
    }

    /// <summary>Writes <paramref name="message"/> as one frame.</summary>
    public async ValueTask WriteFrameAsync(IMessage message, CancellationToken ct = default)
    {
        int size = message.CalculateSize();
        if (size > _max)
            throw new WireException(WireError.FrameTooLarge, $"a {size}-byte message is over the {_max}-byte cap");
        int prefix = CodedOutputStream.ComputeLengthSize(size);
        byte[] buf = ArrayPool<byte>.Shared.Rent(prefix + size);
        try
        {
            int at = 0;
            for (uint v = (uint)size; ; v >>= 7)
            {
                if (v < 0x80) { buf[at++] = (byte)v; break; }
                buf[at++] = (byte)(v | 0x80);
            }
            message.WriteTo(buf.AsSpan(prefix, size));
            await _stream.WriteAsync(buf.AsMemory(0, prefix + size), ct);
            await _stream.FlushAsync(ct);
        }
        finally
        {
            ArrayPool<byte>.Shared.Return(buf);
        }
    }
}
