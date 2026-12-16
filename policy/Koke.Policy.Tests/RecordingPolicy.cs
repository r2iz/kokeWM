// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// Answers a request by placing at (the window's index, world serial), allows activations, runs
/// the commands queued for any other request and answers an event with the commands queued for it; decides the commands queued for a request along with its
/// answer; starts a session with <see cref="FirstCommands"/>; records what it was asked.
/// </summary>
sealed class RecordingPolicy : IPolicy
{
    public List<(ulong Serial, Request Request)> Requests { get; } = [];
    public List<Point> Pointers { get; } = [];
    public List<(ulong Serial, Event Event)> Events { get; } = [];
    public Queue<Command[]> EventAnswers { get; } = new();
    public Queue<Command[]> AlongAnswers { get; } = new();
    public Queue<Command[]> RunAnswers { get; } = new();
    public Command[] FirstCommands { get; init; } = [];

    /// <summary>The placement the policy answers for window <paramref name="index"/> with, on the world of <paramref name="serial"/>.</summary>
    public static Reply.Manage PlacedAt(uint index, ulong serial) =>
        new(index, serial, null, WindowState.Normal, true, DecorationMode.Client);

    /// <summary><see cref="PlacedAt"/> as kokeWM receives it.</summary>
    public static W.Reply WirePlacedAt(uint index, ulong serial) => WireMapping.ToWire(PlacedAt(index, serial));

    public Decision Decide(World world, Request request)
    {
        Requests.Add((world.Serial, request));
        Pointers.Add(world.Pointer);
        var along = AlongAnswers.TryDequeue(out var queued) ? queued : [];
        return request switch
        {
            Request.Activate => new Decision(new Reply.Allow(true), along),
            Request.Manage manage => new Decision(PlacedAt(manage.Id.Index, world.Serial), along),
            _ => new Decision(new Reply.Run(RunAnswers.TryDequeue(out var run) ? run : []), along),
        };
    }

    public IReadOnlyList<Command> Notify(World world, Event e)
    {
        Events.Add((world.Serial, e));
        return EventAnswers.TryDequeue(out var commands) ? commands : [];
    }

    public IReadOnlyList<Command> Connected() => FirstCommands;
}
