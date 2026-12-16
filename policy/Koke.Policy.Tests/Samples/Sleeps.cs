// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): every decision takes 300 ms.
using Koke.Policy.Sdk;

public static class Sleeps
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new Slow();

    sealed class Slow : IPolicy
    {
        public Decision Decide(World world, Request request)
        {
            Thread.Sleep(300);
            return new Decision(new Reply.Allow(true), []);
        }

        public IReadOnlyList<Command> Notify(World world, Event e) => [];

        public IReadOnlyList<Command> Connected() => [];
    }
}
