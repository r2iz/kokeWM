using System.Net.Sockets;
using Koke.Policy.Wire;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

/// <summary>Runs the session through every message kind before Hello, so that the first request is not JIT-cold.</summary>
static class Warmup
{
    public static async Task RunAsync()
    {
        await RunInMemoryAsync();
        await RunOverSocketAsync();
    }

    // The parsers, the policy and the framing.
    static async Task RunInMemoryAsync()
    {
        var input = new MemoryStream();
        var w = new FrameWriter(input);
        var id = new PolicyWindowId { Index = 1, Generation = 1 };
        var rect = new Rect { X = 1, Y = 2, Width = 3, Height = 4 };
        var world = new World { Serial = 1, Windows = { new WindowInfo { Id = id, AppId = "a", Geometry = rect } } };
        world.Outputs.Add(new OutputInfo { Name = "o", Logical = rect, Scale120 = 120 });
        await w.WriteFrameAsync(new ToPolicy { Welcome = new Welcome { ProtocolVersion = PolicySession.ProtocolVersion } });
        await w.WriteFrameAsync(new ToPolicy { Ping = new Ping { Nonce = 1 } });
        await w.WriteFrameAsync(new ToPolicy
        {
            Request = new Request { Seq = 1, BudgetMs = 1, Manage = new Manage { Id = id, Hints = new ManageHints { AppId = "a", Title = "t" } } },
        });
        await w.WriteFrameAsync(new ToPolicy { Request = new Request { Seq = 2, Binding = new Binding { Callback = 1 } } });
        await w.WriteFrameAsync(new ToPolicy { Request = new Request { Seq = 3, Activate = new Activate { Id = id, Token = "t" } } });
        await w.WriteFrameAsync(new ToPolicy { FullState = new FullState { Seq = 4, World = world } });
        input.Position = 0;
        await new PolicySession(input, new MemoryStream()).RunAsync();
    }

    // The asynchronous socket path: a few awaited round trips over a private socket pair.
    static async Task RunOverSocketAsync()
    {
        var (ours, theirs) = Native.SocketPair();
        using var ourStream = new NetworkStream(ours, ownsSocket: true);
        using var theirStream = new NetworkStream(theirs, ownsSocket: true);
        var session = new PolicySession(theirStream, theirStream).RunAsync();
        var reader = new FrameReader(ourStream);
        var writer = new FrameWriter(ourStream);
        await reader.ReadFrameAsync();
        await writer.WriteFrameAsync(new ToPolicy { Welcome = new Welcome { ProtocolVersion = PolicySession.ProtocolVersion } });
        var request = new ToPolicy { Request = new Request { Seq = 1, Manage = new Manage { Id = new PolicyWindowId { Index = 1 } } } };
        for (int i = 0; i < 8; i++)
        {
            await writer.WriteFrameAsync(request);
            await reader.ReadFrameAsync();
        }
        ours.Shutdown(SocketShutdown.Send);
        await session;
    }
}
