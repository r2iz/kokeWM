// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry returns, its opening commands throw.
using Koke.Policy.Sdk;

public static class ThrowsAsItConnects
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new Connects();

    sealed class Connects : IPolicy
    {
        public Decision Decide(World world, Request request) => new(new Reply.Allow(true), []);

        public IReadOnlyList<Command> Notify(World world, Event e) => [];

        public IReadOnlyList<Command> Connected() => throw new InvalidOperationException("the sample throws as it connects");
    }
}
