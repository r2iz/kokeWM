using System.Net.Sockets;
using System.Runtime.CompilerServices;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Wire;

// Spike host. Connects through an inherited socket (--fd N, or KOKE_POLICY_FD) or a socket path
// (--socket PATH) and serves the session until the compositor closes the connection.
//   --warmup     run one in-memory session before the handshake, so the first request is not JIT-cold
//   --raw-hello  baseline: send a hand-encoded Hello without loading Google.Protobuf, then wait for the end
int? fd = null;
string? path = null;
bool warmup = false, rawHello = false;
for (int i = 0; i < args.Length; i++)
{
    switch (args[i])
    {
        case "--fd" when i + 1 < args.Length: fd = int.Parse(args[++i]); break;
        case "--socket" when i + 1 < args.Length: path = args[++i]; break;
        case "--warmup": warmup = true; break;
        case "--raw-hello": rawHello = true; break;
        default:
            Console.Error.WriteLine($"koke-policy-x2: unknown argument {args[i]}");
            return 2;
    }
}
if (fd is null && path is null && Environment.GetEnvironmentVariable("KOKE_POLICY_FD") is { } env)
    fd = int.Parse(env);
if (fd is null == path is null)
{
    Console.Error.WriteLine("usage: koke-policy-x2 (--fd N | --socket PATH) [--warmup] [--raw-hello]");
    return 2;
}

if (fd is { } inherited) Native.SetCloseOnExec(inherited);
using var socket = fd is { } n
    ? new Socket(new SafeSocketHandle(n, ownsHandle: true))
    : Connect(path!);
using var stream = new NetworkStream(socket, ownsSocket: false);
if (rawHello)
{
    stream.Write([0x04, 0x0A, 0x02, 0x08, 0x01]); // FromPolicy { hello { protocol_version: 1 } }
    var sink = new byte[256];
    while (stream.Read(sink) > 0) { }
    return 0;
}
return await Serve(stream, warmup);

static Socket Connect(string path)
{
    var s = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
    s.Connect(new UnixDomainSocketEndPoint(path));
    return s;
}

// Kept out of line so that --raw-hello never loads Google.Protobuf or the wire assembly.
[MethodImpl(MethodImplOptions.NoInlining)]
static async Task<int> Serve(Stream stream, bool warmup)
{
    try
    {
        if (warmup) await Warmup.RunAsync();
        await new PolicySession(stream, stream).RunAsync();
        return 0;
    }
    catch (Exception e) when (e is SessionException or WireException or InvalidProtocolBufferException or IOException)
    {
        Console.Error.WriteLine($"koke-policy-x2: {e.Message}");
        return 1;
    }
}
