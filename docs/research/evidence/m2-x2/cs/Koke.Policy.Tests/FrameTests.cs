using Google.Protobuf;
using Koke.Policy.Wire;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

public class FrameTests
{
    static FromPolicy Hello(string name = "x2") =>
        new() { Hello = new Hello { ProtocolVersion = 1, HostName = name } };

    static ToPolicy Ping(ulong nonce) => new() { Ping = new Ping { Nonce = nonce } };

    static async Task<WireException> ReadFails(byte[] bytes, int max = Frames.DefaultMaxFrame) =>
        await Assert.ThrowsAsync<WireException>(async () =>
            await new FrameReader(new MemoryStream(bytes), max).ReadFrameAsync());

    [Fact]
    public async Task GoldenPingFrameFromProstDecodes()
    {
        byte[] prost = [0x05, 0x1A, 0x03, 0x08, 0xAC, 0x02];
        var frames = await FrameBytes.ReadAll(prost, ToPolicy.Parser);
        Assert.Equal([Ping(300)], frames);
    }

    [Fact]
    public async Task WriterEmitsTheStockDelimitedFormat()
    {
        var ms = new MemoryStream();
        await new FrameWriter(ms).WriteFrameAsync(Hello());
        Assert.Equal(FrameBytes.Of(Hello()), ms.ToArray());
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
        var bytes = FrameBytes.Of(Hello());
        var e = await ReadFails(bytes[..^1]);
        Assert.Equal(WireError.UnexpectedEof, e.Error);
    }

    [Fact]
    public async Task TheStreamEndingInsideAPrefixIsAnError()
    {
        var e = await ReadFails([0x80]);
        Assert.Equal(WireError.UnexpectedEof, e.Error);
    }

    [Fact]
    public async Task ABodyOfExactlyTheCapIsAccepted()
    {
        byte[] bytes = [0xAC, 0x02, .. new byte[300]];
        var body = await new FrameReader(new MemoryStream(bytes), 300).ReadFrameAsync();
        Assert.Equal(300, body!.Value.Length);
    }

    [Fact]
    public async Task AnAnnouncedLengthOverTheCapFailsBeforeTheBody()
    {
        var e = await ReadFails([0xAD, 0x02], max: 300); // 301, no body follows
        Assert.Equal(WireError.FrameTooLarge, e.Error);
    }

    [Fact]
    public async Task APrefixTooLongForTheCapFailsWithoutWaitingForItsEnd()
    {
        var e = await ReadFails([0xFF, 0xFF, 0xFF]);
        Assert.Equal(WireError.FrameTooLarge, e.Error);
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
