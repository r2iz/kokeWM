// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Default;
using Koke.Policy.Host;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The policy contract's conformance vectors (m2-plan W5; the second stage's, m4-plan V8), played
/// to the default policy served by the host on a socket in the vector's stage, as kokeWM plays
/// them: the whole world after Welcome and again whenever it changed (here in the second stage
/// too: koke-policy's test sends that stage's changes), requests numbered once, a ping after each
/// event to collect its commands. Every answer carries its request's seq and kind, no command
/// names a window that is not in the world, new windows go where the vectors expect (where
/// FloatingPolicy puts them), the default policy binds every key a vector presses, and a session
/// of the second stage opens with ResetDeclarations and every declaration of its opening in one
/// batch. koke-policy's tests play the same vectors to FloatingPolicy and to this host's
/// executable, where kokeWM's own check accepts every batch and every answer comes within its
/// budget.
/// </summary>
[Collection(InheritedDescriptors.Name)]
public class ConformanceTests
{
    public static TheoryData<string> Vectors => new(ConformanceVectors.Names());

    [Theory]
    [MemberData(nameof(Vectors))]
    public async Task TheDefaultPolicyKeepsTheContractThroughTheHost(string vector)
    {
        var read = ConformanceVectors.Read(vector);
        using var play = new Play(read.Stage);
        foreach (var step in read.Steps) await play.StepAsync(step);
        await play.EndSessionAsync();
    }

    /// <summary>A vector played step by step, a session at a time, in <paramref name="stage"/>.</summary>
    sealed class Play(uint stage) : IDisposable
    {
        World? _world;
        Served? _session;
        Dictionary<string, CallbackId> _callbacks = [];
        ulong _seq;

        public async Task StepAsync(VectorStep step)
        {
            switch (step)
            {
                case WorldStep s:
                    _world = s.World;
                    break;
                case ReconnectStep:
                    await EndSessionAsync();
                    break;
                case ManageStep s:
                    var placed = await AskAsync(s.At, new Request { Manage = s.Manage }, Reply.KindOneofCase.Manage);
                    if (s.Expect is { } expect)
                        Assert.True(expect.Equals(placed.Manage), $"{s.At}: placed at {placed.Manage}, not at {expect} (as kokeWM's two policies place)");
                    break;
                case PressStep s:
                    await OpenAsync(s.At);
                    Assert.True(_callbacks.TryGetValue(s.Keys, out var callback), $"{s.At}: the policy bound {s.Keys} to no callback");
                    var commands = await AskAsync(s.At, new Request { Binding = new Binding { Callback = callback, Pointer = s.Pointer } }, Reply.KindOneofCase.Commands);
                    Accept(commands.Commands.Commands_, s.At);
                    break;
                case ActivateStep s:
                    await AskAsync(s.At, new Request { Activate = s.Activate }, Reply.KindOneofCase.Allow);
                    break;
                case ActivateGroupStep s:
                    await AskAsync(s.At, new Request { ActivateGroup = s.Request }, Reply.KindOneofCase.ActivateGroup);
                    break;
                case EventStep s:
                    await OpenAsync(s.At);
                    Accept(await _session!.NotifyAsync(_world!, s.Event), s.At);
                    break;
            }
        }

        public async Task EndSessionAsync()
        {
            if (_session is null) return;
            await _session.EndAsync();
            _session = null;
        }

        /// <summary>Closes kokeWM's end of a session that a failed step left open.</summary>
        public void Dispose() => _session?.Dispose();

        async Task OpenAsync(string at)
        {
            if (_session is not null) return;
            Assert.True(_world is not null, $"{at}: the vector shows no world before it");
            var (session, opening) = await Served.StartAsync(_world, stage);
            _session = session;
            _callbacks = [];
            Accept(opening, $"{at} (the session's opening)");
        }

        async Task<Reply> AskAsync(string at, Request request, Reply.KindOneofCase kind)
        {
            await OpenAsync(at);
            request.Seq = ++_seq;
            request.BudgetMs = kind == Reply.KindOneofCase.Commands ? 50u : 100u;
            var (answer, commands) = await _session!.AskAsync(_world!, request);
            Accept(commands, at);
            Accept(answer.Along?.Commands_ ?? [], $"{at} (the answer's along)");
            Assert.True(answer.Seq == request.Seq, $"{at}: an answer carries its request's seq");
            Assert.True(answer.Reply?.KindCase == kind, $"{at}: a {request.KindCase} is answered with {kind}, not {answer.Reply}");
            return answer.Reply;
        }

        /// <summary>Checks the window ids of <paramref name="commands"/> and follows the bindings they declare.</summary>
        void Accept(IEnumerable<Command> commands, string at)
        {
            foreach (var command in commands)
            {
                if (Target(command) is { } id)
                    Assert.True(_world!.Windows.Any(w => w.Id.Equals(id)), $"{at}: {command} names a window that is not in the world");
                if (command.KindCase == Command.KindOneofCase.SetBindings)
                {
                    _callbacks = command.SetBindings.Bindings
                        .Where(b => b.Action?.KindCase == BindingAction.KindOneofCase.Callback)
                        .ToDictionary(b => b.Spec.Trim(), b => b.Action.Callback);
                }
            }
        }

        static PolicyWindowId? Target(Command command) => command.KindCase switch
        {
            Command.KindOneofCase.Place => command.Place.Id,
            Command.KindOneofCase.Focus => command.Focus,
            Command.KindOneofCase.Raise => command.Raise,
            Command.KindOneofCase.Lower => command.Lower,
            Command.KindOneofCase.SetVisible => command.SetVisible.Id,
            Command.KindOneofCase.SetState => command.SetState.Id,
            Command.KindOneofCase.SetMinimized => command.SetMinimized.Id,
            Command.KindOneofCase.Close => command.Close,
            Command.KindOneofCase.CancelInteractive => command.CancelInteractive,
            Command.KindOneofCase.SetTag => command.SetTag.Id,
            Command.KindOneofCase.SetGroup => command.SetGroup.Id,
            _ => null,
        };
    }

    /// <summary>The default policy served by the host on one end of a socketpair, and kokeWM's end.</summary>
    sealed class Served : IDisposable
    {
        const string Name = "koke-policy-default";
        static readonly TimeSpan Patience = TimeSpan.FromSeconds(20);

        readonly KokeWmEnd _kokewm;
        readonly Task<int> _host;
        // The whole world the host has: the last one sent.
        World _sent;
        ulong _nonce;

        Served(KokeWmEnd kokewm, Task<int> host, World world)
        {
            _kokewm = kokewm;
            _host = host;
            _sent = world;
        }

        /// <summary>The default policy, with its workspaces: they place no new window differently.</summary>
        static HostSetup Subject() => new(Name, DefaultPolicy.Create);

        /// <summary>
        /// Serves a new default policy; after its hello, welcomes it in <paramref name="stage"/> and
        /// sends the whole <paramref name="world"/>. A session of the second stage opens with
        /// ResetDeclarations and every declaration of its opening in one batch.
        /// </summary>
        public static async Task<(Served, List<Command>)> StartAsync(World world, uint stage)
        {
            var (ours, theirs) = TestNative.InheritablePair();
            var kokewm = new KokeWmEnd(ours);
            var host = Task.Run(() => PolicyHost.ServeAsync(theirs, Subject()));
            Assert.Equal(PolicySession.ProtocolVersion, (await kokewm.ReceiveAsync())?.Hello?.ProtocolVersion);
            await kokewm.SendAsync(new ToPolicy { Welcome = new Welcome { ProtocolVersion = stage } });
            await kokewm.SendAsync(new ToPolicy { FullState = world });
            var served = new Served(kokewm, host, world);
            var batches = await served.SyncBatchesAsync();
            if (stage >= 2)
            {
                Assert.True(batches.Count > 0 && batches[0].FirstOrDefault()?.KindCase == Command.KindOneofCase.ResetDeclarations,
                    "a stage-2 host's opening starts with ResetDeclarations");
                Assert.DoesNotContain(batches.Skip(1).SelectMany(b => b), Declares);
            }
            return (served, [.. batches.SelectMany(b => b)]);
        }

        // Whether the command declares a set kokeWM keeps for the policy (ADR-022 decision 15).
        static bool Declares(Command command) => command.KindCase is Command.KindOneofCase.ResetDeclarations
            or Command.KindOneofCase.SetBindings or Command.KindOneofCase.SetAnimationRules
            or Command.KindOneofCase.DeclareSnapZones or Command.KindOneofCase.DeclareGroups;

        public async Task<(Answer, List<Command>)> AskAsync(World world, Request request)
        {
            await SyncWorldAsync(world);
            await _kokewm.SendAsync(new ToPolicy { Request = request });
            var commands = new List<Command>();
            while (true)
            {
                var message = await _kokewm.ReceiveAsync() ?? throw new InvalidOperationException("the host closed the connection");
                switch (message.MsgCase)
                {
                    case FromPolicy.MsgOneofCase.Answer:
                        return (message.Answer, commands);
                    case FromPolicy.MsgOneofCase.Commands:
                        commands.AddRange(message.Commands.Commands_);
                        break;
                    default:
                        throw new InvalidOperationException($"the host sent {message} while a request awaited its answer");
                }
            }
        }

        public async Task<List<Command>> NotifyAsync(World world, Event e)
        {
            await SyncWorldAsync(world);
            await _kokewm.SendAsync(new ToPolicy { Event = e });
            return await SyncAsync();
        }

        /// <summary>Closes kokeWM's end: the host sends nothing more and ends with 0.</summary>
        public async Task EndAsync()
        {
            _kokewm.Close();
            Assert.Equal(0, await _host.WaitAsync(Patience));
            Assert.Null(await _kokewm.ReceiveAsync());
            _kokewm.Dispose();
        }

        public void Dispose() => _kokewm.Dispose();

        async Task SyncWorldAsync(World world)
        {
            if (world.Equals(_sent)) return;
            _sent = world;
            await _kokewm.SendAsync(new ToPolicy { FullState = world });
        }

        // The commands the host sends before it answers a ping (it answers in order).
        async Task<List<Command>> SyncAsync() => [.. (await SyncBatchesAsync()).SelectMany(b => b)];

        // The batches (Commands messages) the host sends before it answers a ping.
        async Task<List<List<Command>>> SyncBatchesAsync()
        {
            ulong nonce = ++_nonce;
            await _kokewm.SendAsync(new ToPolicy { Ping = new Ping { Nonce = nonce } });
            var batches = new List<List<Command>>();
            while (true)
            {
                var message = await _kokewm.ReceiveAsync() ?? throw new InvalidOperationException("the host closed the connection");
                if (message.MsgCase == FromPolicy.MsgOneofCase.Pong && message.Pong.Nonce == nonce) return batches;
                if (message.MsgCase != FromPolicy.MsgOneofCase.Commands)
                    throw new InvalidOperationException($"the host sent {message} before its pong");
                batches.Add([.. message.Commands.Commands_]);
            }
        }
    }
}
