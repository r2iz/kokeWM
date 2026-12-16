// SPDX-License-Identifier: GPL-3.0-or-later
using System.Buffers.Binary;
using System.Text;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Simulations;
using Koke.Policy.Tests.Effects;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// What the SDK makes of a translated simulation (m7-plan 4.3, 4.5): the raw instructions the
/// translator wrote, replayed through the one encoder (<see cref="IrBuilder"/>) into one KIR1
/// program per entry, over the state's typed slots (f64 first, then i32: the freeze table 1.3's
/// SimulationBody), with loads of the state as the entry started and a store only for a slot it
/// changed, and the entry's inputs as the contract's symbols.
/// </summary>
public class SimulationProgramTests
{
    /// <summary>A state program loads its slots by their types and stores what it is given (the replay leaves out a slot's own load).</summary>
    [Fact]
    public void AStateProgramLoadsTypedSlotsAndStoresWhatChanged()
    {
        var b = new IrBuilder();
        int x = b.Load(0, IrType.F64);
        int n = b.Load(2, IrType.I32);
        int dt = b.Read(new SimulationLeaf(new IrInput.Simulation(SimulationSymbolCode.Dt)));
        int moved = b.Apply(IrOp.Add, x, dt);
        int counted = b.Apply(IrOp.Add, n, b.ConstantI32(1));
        var (code, inputs) = b.EncodeState("step", [IrType.F64, IrType.F64, IrType.I32], [(0, moved), (2, counted)],
            node => b.LeafOf(node) is SimulationLeaf leaf ? leaf.Input : null);
        Assert.Equal(
            """
            slots 3: f64 f64 i32; inputs 1
            entry step: 8 instructions
              r0 = load.f64 s0
              r1 = load.i32 s2
              r2 = input 0
              r3 = add.f64 r0 r2
              r4 = const.i32 1
              r5 = add.i32 r1 r4
              store.f64 s0 <- r3
              store.i32 s2 <- r5

            """.ReplaceLineEndings("\n"),
            Kir1Listing.Of(code));
        Assert.Equal([new IrInput.Simulation(SimulationSymbolCode.Dt)], inputs);
    }

    /// <summary>A slot is stored as its own type: an f64 value into an i32 slot is the translator's fault, refused.</summary>
    [Fact]
    public void AStoreOfAnotherTypeIsRefused()
    {
        var b = new IrBuilder();
        int x = b.Load(0, IrType.F64);
        Assert.Throws<InvalidOperationException>(() => b.EncodeState("step", [IrType.I32], [(0, x)], _ => (IrInput?)null));
    }

    /// <summary>The translator's payload (one string literal of the generated code) replays into a program for each entry it holds.</summary>
    [Fact]
    public void APayloadReplaysIntoAProgramPerEntry()
    {
        // step: s0 = s0 + config("effects.wobbly.friction") * dt; s1 (i32) = s1 * 3.
        var payload = new Payload(["Position[0].X", "Anchor"], [0, 1], ["effects.wobbly.friction"]);
        payload.Entry("step", [BitConverter.DoubleToInt64Bits(0.5), 3],
        [
            (2, 0, 0, 0, 0), // r0 = load f64 slot 0
            (3, 0, 12, 0, 0), // r1 = input config 0
            (3, 0, 10, 0, 0), // r2 = input dt
            (12, 0, 1, 2, 0), // r3 = r1 * r2
            (10, 0, 0, 3, 0), // r4 = r0 + r3
            (2, 1, 1, 0, 0), // r5 = load i32 slot 1
            (1, 1, 1, 0, 0), // r6 = const i32 3
            (12, 1, 5, 6, 0), // r7 = r5 * r6
            (4, 0, 0, 4, 0), // store slot 0 <- r4
            (4, 1, 1, 7, 0), // store slot 1 <- r7
        ]);
        payload.Entry("init", [], []);
        var set = SimulationPrograms.Replay(payload.Text());
        Assert.Equal(["Position[0].X", "Anchor"], set.SlotNames);
        Assert.Equal((1, 1), (set.F64Slots, set.I32Slots));
        Assert.Equal(["init", "step"], set.Entries.Keys.Order());
        var step = set.Entries["step"];
        Assert.Equal([new IrInput.Config("effects.wobbly.friction"), new IrInput.Simulation(SimulationSymbolCode.Dt)], step.Inputs);
        Assert.Contains("r3 = mul.f64 r1 r2", Kir1Listing.Of(step.Code));
        Assert.Contains("store.i32 s1 <- ", Kir1Listing.Of(step.Code));
        Assert.Equal("slots 2: f64 i32; inputs 0\nentry init: 0 instructions\n", Kir1Listing.Of(set.Entries["init"].Code).ReplaceLineEndings("\n"));
    }

    /// <summary>An entry past kokeWM's cost (step 4,096 units, an event entry 8,192) is refused, naming the op that costs most.</summary>
    [Fact]
    public void AnEntryPastItsCostIsRefusedNamingItsCostliestOp()
    {
        var payload = new Payload(["X"], [0], []);
        var raw = new List<(int, int, int, int, int)> { (2, 0, 0, 0, 0) };
        for (int i = 0; i < 80; i++) raw.Add((56, 0, raw.Count - 1, 0, 0));
        raw.Add((4, 0, 0, raw.Count - 1, 0));
        payload.Entry("step", [], raw);
        var refused = Assert.Throws<SimulationException>(() => SimulationPrograms.Replay(payload.Text()));
        Assert.Contains("step program costs", refused.Message);
        Assert.Contains("more than kokeWM's 4096", refused.Message);
        Assert.Contains("80 sin at 56 units each", refused.Message);
    }

    /// <summary>The translator's payload, written as its generated code holds it (Koke.Policy.Translate's RawPayload).</summary>
    internal sealed class Payload(string[] names, int[] types, string[] configs)
    {
        readonly List<(string Name, long[] Constants, IReadOnlyList<(int Op, int Type, int A, int B, int C)> Raw)> _entries = [];

        public void Entry(string name, long[] constants, IReadOnlyList<(int, int, int, int, int)> raw) => _entries.Add((name, constants, raw));

        public string Text()
        {
            var bytes = new List<byte>("KSP1"u8.ToArray());
            void U16(int v) => bytes.AddRange(BitConverter.GetBytes((ushort)v));
            void Str8(string s) { bytes.Add((byte)Encoding.UTF8.GetByteCount(s)); bytes.AddRange(Encoding.UTF8.GetBytes(s)); }
            U16(names.Length);
            for (int i = 0; i < names.Length; i++)
            {
                bytes.Add((byte)types[i]);
                Str8(names[i]);
            }
            U16(configs.Length);
            foreach (var c in configs)
            {
                U16(Encoding.UTF8.GetByteCount(c));
                bytes.AddRange(Encoding.UTF8.GetBytes(c));
            }
            bytes.Add((byte)_entries.Count);
            foreach (var (name, constants, raw) in _entries)
            {
                Str8(name);
                bytes.AddRange(BitConverter.GetBytes((uint)constants.Length));
                foreach (long k in constants) bytes.AddRange(BitConverter.GetBytes(k));
                bytes.AddRange(BitConverter.GetBytes((uint)raw.Count));
                foreach (var (op, type, a, b, c) in raw)
                {
                    bytes.Add((byte)op);
                    bytes.Add((byte)type);
                    bytes.AddRange(BitConverter.GetBytes(a));
                    bytes.AddRange(BitConverter.GetBytes(b));
                    bytes.AddRange(BitConverter.GetBytes(c));
                }
            }
            Assert.True(BinaryPrimitives.ReadUInt16LittleEndian(bytes.ToArray().AsSpan(4)) == names.Length);
            return Convert.ToBase64String(bytes.ToArray());
        }
    }
}
