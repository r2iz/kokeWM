// SPDX-License-Identifier: MIT
using Microsoft.CodeAnalysis;

namespace Koke.Policy.Translate
{
    /// <summary>
    /// The structural budget of one entry (m7-plan 4.3, J-5444, J-5558): what the symbolic run may
    /// spend before it refuses (KOKE7014), whether it writes instructions or not, so that no
    /// source makes the compile grow without bound. Every count is of the whole entry, inlined
    /// methods' too.
    /// </summary>
    sealed class Budget
    {
        /// <summary>The most iterations of one loop.</summary>
        public const int LoopIterations = 4096;

        /// <summary>The most loop bodies run in all: nested loops count their product, summed over the entry.</summary>
        public const int Iterations = 4096;

        /// <summary>The most inlined calls in all.</summary>
        public const int InlineCalls = 4096;

        /// <summary>The deepest inlining.</summary>
        public const int InlineDepth = 32;

        /// <summary>The most lanes a run-time branch saves and joins, summed over the entry (its copy-on-write snapshots).</summary>
        public const int SnapshotLanes = 65_536;

        /// <summary>The most raw instructions, before the SDK folds and shares them.</summary>
        public const int RawInstructions = 200_000;

        /// <summary>The most lanes of one value's type (a slot is one).</summary>
        public const int TypeLanes = 4096;

        /// <summary>The most types one simulation's layouts lay out, and its state's lanes' names walk through (CX3-1).</summary>
        public const int TypeVisits = 65_536;

        /// <summary>The most lanes of the locals, parameters and temporaries made, summed over the entry.</summary>
        public const int MadeLanes = 1 << 20;

        int _iterations, _inlineCalls, _snapshotLanes, _madeLanes;

        public int IterationsRun => _iterations;

        public void Iteration(IOperation at)
        {
            if (++_iterations > Iterations)
                throw new Refusal(Diags.TooLarge, at, $"more than {Iterations} loop iterations in all (nested loops count the product of their iterations)");
        }

        public void InlineCall(IOperation at)
        {
            if (++_inlineCalls > InlineCalls)
                throw new Refusal(Diags.TooLarge, at, $"more than {InlineCalls} inlined calls in all");
        }

        public void Snapshot(int lanes, IOperation? at)
        {
            if ((_snapshotLanes += lanes) > SnapshotLanes)
                throw new Refusal(Diags.TooLarge, at, $"run-time branches save and join more than {SnapshotLanes} values in all");
        }

        public void Made(int lanes, IOperation? at)
        {
            if ((_madeLanes += lanes) > MadeLanes)
                throw new Refusal(Diags.TooLarge, at, $"more than {MadeLanes} values of locals and parameters made in all");
        }
    }

    /// <summary>
    /// The budget of one compile, shared by all its simulations and their entries (J-5788): the
    /// per-entry budget bounds one entry, not how many entries a policy has (a simulation that
    /// others derive from is translated again for each). Their raw instructions are held until the
    /// compile ends, and go into the policy's assembly as string literals, whose user strings hold
    /// at most 16 MiB (CS8103 past them).
    /// </summary>
    sealed class CompileBudget
    {
        /// <summary>The most raw instructions of the compile's simulations together.</summary>
        public const int RawInstructions = 1 << 18;

        int _raw;

        /// <summary>Whether a refusal spent it: nothing more of the compile is translated.</summary>
        public bool Spent => _raw > RawInstructions;

        public void Raw(IOperation? at)
        {
            if (++_raw > RawInstructions)
                throw new Refusal(Diags.TooLarge, at, $"the policy's simulations translate to more than {RawInstructions} raw instructions in all");
        }
    }
}
