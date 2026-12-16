using Koke.Policy.Host;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

public class SessionTests
{
    static ToPolicy Welcome(uint version = PolicySession.ProtocolVersion) =>
        new() { Welcome = new Welcome { ProtocolVersion = version } };

    static PolicyWindowId Id(uint index, uint generation) => new() { Index = index, Generation = generation };

    static Rect R(double x, double y, double w, double h) => new() { X = x, Y = y, Width = w, Height = h };

    static async Task<(List<FromPolicy> Out, Exception? Error)> Run(params ToPolicy[] input)
    {
        var output = new MemoryStream();
        Exception? error = null;
        try
        {
            await new PolicySession(new MemoryStream(FrameBytes.Of(input)), output).RunAsync();
        }
        catch (Exception e)
        {
            error = e;
        }
        return (await FrameBytes.ReadAll(output.ToArray(), FromPolicy.Parser), error);
    }

    static FromPolicy HelloV1 => new() { Hello = new Hello { ProtocolVersion = 1, HostName = "koke-policy-x2" } };

    [Fact]
    public async Task HelloFirstThenOneAnswerPerMessageUntilTheEnd()
    {
        var manage = new Request { Seq = 5, BudgetMs = 100, Manage = new Manage { Id = Id(3, 2) } };
        var (output, error) = await Run(Welcome(), new ToPolicy { Ping = new Ping { Nonce = 7 } },
            new ToPolicy { Request = manage });
        Assert.Null(error);
        var reply = new Reply
        {
            Seq = 5,
            Manage = new ManageReply { Rect = R(30, 20, 640, 480), Focus = true, Decoration = DecorationMode.Client },
        };
        Assert.Equal([HelloV1, new FromPolicy { Pong = new Pong { Nonce = 7 } }, new FromPolicy { Reply = reply }],
            output);
    }

    [Fact]
    public async Task BindingAndActivateRequestsAreAnswered()
    {
        var (output, error) = await Run(Welcome(),
            new ToPolicy { Request = new Request { Seq = 1, Binding = new Binding { Callback = 9 } } },
            new ToPolicy { Request = new Request { Seq = 2, Activate = new Activate { Id = Id(4, 1), Token = "t" } } });
        Assert.Null(error);
        var focus = new Commands { Commands_ = { new Command { Focus = new Focus { Id = Id(9, 1) } } } };
        Assert.Equal([HelloV1, new FromPolicy { Reply = new Reply { Seq = 1, Commands = focus } },
            new FromPolicy { Reply = new Reply { Seq = 2, Allow = true } }], output);
    }

    [Fact]
    public async Task FullStatePlacesTheFirstFourWindowsOnePixelFurther()
    {
        var world = new World { Serial = 1 };
        for (uint i = 0; i < 6; i++)
            world.Windows.Add(new WindowInfo { Id = Id(i, 1), Geometry = R(i * 100, 50, 300, 200) });
        var (output, error) = await Run(Welcome(), new ToPolicy { FullState = new FullState { Seq = 8, World = world } });
        Assert.Null(error);
        var places = new Commands();
        for (uint i = 0; i < 4; i++)
            places.Commands_.Add(new Command { Place = new Place { Id = Id(i, 1), Rect = R(i * 100 + 1, 51, 300, 200) } });
        Assert.Equal([HelloV1, new FromPolicy { Reply = new Reply { Seq = 8, Commands = places } }], output);
    }

    [Fact]
    public async Task AnotherProtocolVersionEndsTheSessionAfterHello()
    {
        var (output, error) = await Run(Welcome(2), new ToPolicy { Ping = new Ping { Nonce = 1 } });
        Assert.IsType<SessionException>(error);
        Assert.Equal([HelloV1], output);
    }

    [Fact]
    public async Task AnythingButWelcomeFirstEndsTheSession()
    {
        var (output, error) = await Run(new ToPolicy { Ping = new Ping { Nonce = 1 } });
        Assert.IsType<SessionException>(error);
        Assert.Equal([HelloV1], output);
    }

    [Fact]
    public async Task ClosingBeforeWelcomeEndsTheSession()
    {
        var (_, error) = await Run();
        Assert.IsType<SessionException>(error);
    }

    [Fact]
    public async Task AMessageOfAnUnknownKindIsSkipped()
    {
        var (output, error) = await Run(Welcome(), new ToPolicy(), new ToPolicy { Ping = new Ping { Nonce = 3 } });
        Assert.Null(error);
        Assert.Equal([HelloV1, new FromPolicy { Pong = new Pong { Nonce = 3 } }], output);
    }

    [Fact]
    public async Task ASecondWelcomeEndsTheSession()
    {
        var (_, error) = await Run(Welcome(), Welcome());
        Assert.IsType<SessionException>(error);
    }
}
