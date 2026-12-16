// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its calls return at once, but the lists
// of commands they return take a second to walk.
using System.Collections;
using Koke.Policy.Sdk;

public static class HangsInItsCommands
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new Slow();

    sealed class Slow : IPolicy
    {
        public Decision Decide(World world, Request request) => new(new Reply.Allow(true), new SlowList());

        public IReadOnlyList<Command> Notify(World world, Event e) => new SlowList();

        public IReadOnlyList<Command> Connected() => new SlowList();
    }

    sealed class SlowList : IReadOnlyList<Command>
    {
        public Command this[int index] => throw new ArgumentOutOfRangeException(nameof(index));

        public int Count => 0;

        public IEnumerator<Command> GetEnumerator()
        {
            Thread.Sleep(1000);
            yield break;
        }

        IEnumerator IEnumerable.GetEnumerator() => GetEnumerator();
    }
}
