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

static class FrameBytes
{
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
