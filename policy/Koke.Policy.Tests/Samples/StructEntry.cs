// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry returns a struct that is an
// IPolicy, which a delegate that returns IPolicy cannot bind.
using Koke.Policy.Sdk;

public readonly struct StructEntry : IPolicy
{
    [PolicyEntry]
    public static StructEntry Create(PolicyContext context) => new();

    public Decision Decide(World world, Request request) => new(new Reply.Run([]));

    public IReadOnlyList<Command> Notify(World world, Event e) => [];

    public IReadOnlyList<Command> Connected() => [];
}
