// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Wire;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

public class FrameTests
{
    static FromPolicy Hello(string name = "test") =>
        new() { Hello = new Hello { ProtocolVersion = 1, HostName = name } };

    static ToPolicy Ping(ulong nonce) => new() { Ping = new Ping { Nonce = nonce } };

    static async Task<WireException> ReadFails(Stream stream, int max = Frames.DefaultMaxFrame) =>
        await Assert.ThrowsAsync<WireException>(async () => await new FrameReader(stream, max).ReadFrameAsync());

    static Task<WireException> ReadFails(byte[] bytes, int max = Frames.DefaultMaxFrame) =>
        ReadFails(new MemoryStream(bytes), max);

    [Fact]
    public async Task AGoldenPingFrameDecodes()
    {
        // ToPolicy { ping (3) { nonce (1): 300 } }, a 5-byte body: the golden frame koke-policy's
        // wire tests share.
        byte[] golden = [0x05, 0x1A, 0x03, 0x08, 0xAC, 0x02];
        Assert.Equal([Ping(300)], await FrameBytes.ReadAll(golden, ToPolicy.Parser));
    }

    [Fact]
    public async Task TheWriterEmitsTheStockDelimitedFormat()
    {
        var ms = new MemoryStream();
        await new FrameWriter(ms).WriteFrameAsync(Hello());
        Assert.Equal(FrameBytes.Of(Hello()), ms.ToArray());
    }

    [Fact]
    public async Task TheWriterWritesEachFrameAtOnce()
    {
        var ms = new CountingStream();
        var writer = new FrameWriter(ms);
        await writer.WriteFrameAsync(Hello());
        await writer.WriteFrameAsync(Hello(new string('a', 300)));
        Assert.Equal(2, ms.Writes);
        Assert.Equal(FrameBytes.Of(Hello(), Hello(new string('a', 300))), ms.ToArray());
    }

    [Fact]
    public async Task FramesSplitIntoSingleBytesComeOutWhole()
    {
        var reader = new FrameReader(new TrickleStream(FrameBytes.Of(Ping(1), Ping(2))));
        var first = ToPolicy.Parser.ParseFrom((await reader.ReadFrameAsync())!.Value.Span);
        var second = ToPolicy.Parser.ParseFrom((await reader.ReadFrameAsync())!.Value.Span);
        Assert.Equal((Ping(1), Ping(2)), (first, second));
        Assert.Null(await reader.ReadFrameAsync());
    }

    [Fact]
    public async Task AFrameLargerThanTheReadBufferComesOutWhole()
    {
        var big = Hello(new string('b', 200_000));
        var reader = new FrameReader(new MemoryStream(FrameBytes.Of(Ping(1), big, Ping(2))));
        Assert.Equal(Ping(1), ToPolicy.Parser.ParseFrom((await reader.ReadFrameAsync())!.Value.Span));
        Assert.Equal(big, FromPolicy.Parser.ParseFrom((await reader.ReadFrameAsync())!.Value.Span));
        Assert.Equal(Ping(2), ToPolicy.Parser.ParseFrom((await reader.ReadFrameAsync())!.Value.Span));
    }

    [Fact]
    public async Task AnEmptyMessageIsAZeroLengthFrameNotTheEnd()
    {
        var reader = new FrameReader(new MemoryStream([0x00]));
        var body = await reader.ReadFrameAsync();
        Assert.True(body is { Length: 0 });
        Assert.Null(await reader.ReadFrameAsync());
    }

    [Fact]
    public async Task TheStreamEndingInsideABodyIsAnError()
    {
        var e = await ReadFails(FrameBytes.Of(Hello())[..^1]);
        Assert.Equal(WireError.UnexpectedEof, e.Error);
    }

    [Fact]
    public async Task TheStreamEndingInsideAPrefixIsAnError()
    {
        var e = await ReadFails([0x80]);
        Assert.Equal(WireError.UnexpectedEof, e.Error);
    }

    [Fact]
    public async Task ABodyOfExactlyTheOneMebibyteCapIsAccepted()
    {
        byte[] bytes = [0x80, 0x80, 0x40, .. new byte[Frames.DefaultMaxFrame]];
        var body = await new FrameReader(new MemoryStream(bytes)).ReadFrameAsync();
        Assert.Equal(Frames.DefaultMaxFrame, body!.Value.Length);
    }

    [Fact]
    public async Task AnAnnouncedLengthOverTheCapFailsBeforeTheBody()
    {
        // 1 MiB + 1 in three bytes; no body follows, and the reader must not wait for one.
        var e = await ReadFails(new EndlessAfterStream([0x81, 0x80, 0x40]));
        Assert.Equal(WireError.FrameTooLarge, e.Error);
    }

    [Fact]
    public async Task APrefixLongerThanTheCapNeedsFailsAtItsThirdByte()
    {
        var e = await ReadFails(new EndlessAfterStream([0xFF, 0xFF, 0xFF]));
        Assert.Equal(WireError.FrameTooLarge, e.Error);
    }

    [Fact]
    public async Task ASmallerCapShortensThePrefixItAccepts()
    {
        Assert.Equal(300, (await new FrameReader(new MemoryStream([0xAC, 0x02, .. new byte[300]]), 300)
            .ReadFrameAsync())!.Value.Length);
        Assert.Equal(WireError.FrameTooLarge, (await ReadFails([0xAD, 0x02], max: 300)).Error);
        Assert.Equal(WireError.FrameTooLarge, (await ReadFails(new EndlessAfterStream([0x80, 0x80]), max: 300)).Error);
    }

    [Fact]
    public async Task TheWriterRefusesAMessageOverTheCapAndWritesNothing()
    {
        var ms = new MemoryStream();
        var e = await Assert.ThrowsAsync<WireException>(async () =>
            await new FrameWriter(ms, maxFrame: 8).WriteFrameAsync(Hello(new string('a', 16))));
        Assert.Equal(WireError.FrameTooLarge, e.Error);
        Assert.Equal(0, ms.Length);
    }
}
