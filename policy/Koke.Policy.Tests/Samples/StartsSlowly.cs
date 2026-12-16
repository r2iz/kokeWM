// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry and its opening take 150 ms each.
using Koke.Policy.Sdk;

public static class StartsSlowly
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        Thread.Sleep(150);
        return new Slow();
    }

    sealed class Slow : IPolicy
    {
        public Decision Decide(World world, Request request) => new(new Reply.Allow(true), []);

        public IReadOnlyList<Command> Notify(World world, Event e) => [];

        public IReadOnlyList<Command> Connected()
        {
            Thread.Sleep(150);
            return [];
        }
    }
}
