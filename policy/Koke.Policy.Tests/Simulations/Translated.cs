// SPDX-License-Identifier: GPL-3.0-or-later
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.Loader;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Tests.Simulations;

/// <summary>
/// A policy source with simulations compiled as kokeWM's host compiles it (the translator ran),
/// loaded on its own: each simulation's translated programs (<see cref="SimulationPrograms"/>)
/// and its C# entries to run as the reference.
/// </summary>
sealed class Translated
{
    readonly Assembly _assembly;

    Translated(Assembly assembly) => _assembly = assembly;

    /// <summary>Compiles <paramref name="source"/>; fails the test with the diagnostics when it does not compile.</summary>
    public static async Task<Translated> CompileAsync(CompilerFixture shared, string source)
    {
        var (image, diagnostics) = await DiagnosticsAsync(shared, source);
        Assert.True(image is not null, string.Join("\n", diagnostics));
        var context = new AssemblyLoadContext("koke-simulation-test", isCollectible: true);
        return new Translated(context.LoadFromStream(new MemoryStream(image!)));
    }

    /// <summary>The compile of <paramref name="source"/> (one file, Policy.cs): its image when it compiled, and its diagnostics.</summary>
    public static async Task<(byte[]? Image, IReadOnlyList<string> Diagnostics)> DiagnosticsAsync(CompilerFixture shared, string source)
    {
        using var dir = new TempDir();
        var path = dir.Sub("source");
        Directory.CreateDirectory(path);
        File.WriteAllText(Path.Combine(path, "Policy.cs"), source);
        var result = await shared.Compiler.CompileAsync(Koke.Policy.Host.SourceSet.Read(path));
        return (result.Assembly, result.Diagnostics);
    }

    public Simulation Of(string typeName) => new(_assembly.GetType(typeName, throwOnError: true)!);

    /// <summary>An overview frame program of the source, made by its parameterless constructor.</summary>
    public Koke.Policy.Sdk.Overview.OverviewFrame Frame(string typeName) =>
        (Koke.Policy.Sdk.Overview.OverviewFrame)Activator.CreateInstance(_assembly.GetType(typeName, throwOnError: true)!)!;

    /// <summary>One simulation: its programs, and its C# entries on a state of its own.</summary>
    public sealed class Simulation
    {
        readonly object _instance;
        readonly MethodInfo _run;

        public Simulation(Type type)
        {
            _instance = Activator.CreateInstance(type)!;
            var baseType = type.BaseType!;
            while (!baseType.IsGenericType || baseType.GetGenericTypeDefinition() != typeof(WindowSimulation<>)) baseType = baseType.BaseType!;
            StateType = baseType.GetGenericArguments()[0];
            _run = baseType.GetMethod("Run", BindingFlags.Instance | BindingFlags.NonPublic)!;
            Programs = SimulationPrograms.Of(type);
            NativeState = Activator.CreateInstance(StateType)!;
        }

        public Type StateType { get; }

        public SimulationProgramSet Programs { get; }

        /// <summary>The C# entries' state (boxed).</summary>
        public object NativeState { get; private set; }

        /// <summary>Runs the C# of <paramref name="entry"/> on <see cref="NativeState"/>.</summary>
        public void RunNative(string entry, SimulationInput input)
        {
            var args = new object[] { entry, NativeState, input };
            _run.Invoke(_instance, args);
            NativeState = args[1];
        }

        /// <summary>Runs the program of <paramref name="entry"/> (none: nothing, as kokeWM does for a left-out entry) on <paramref name="slots"/>.</summary>
        public void RunProgram(string entry, double[] slots, SimulationInput input, IReadOnlyDictionary<string, double>? config = null)
        {
            if (!Programs.Entries.TryGetValue(entry, out var program)) return;
            Kir1State.Run(program.Code, slots, [.. program.Inputs.Select(i => Value(i, input, config))]);
        }

        /// <summary>The native state's lanes in the programs' slot order (by the slots' names).</summary>
        public double[] NativeSlots() => [.. Programs.SlotNames.Select(name => Lane(NativeState, name))];

        public double[] NewSlots() => new double[Programs.SlotNames.Count];
    }

    /// <summary>An input's value as kokeWM gives it.</summary>
    public static double Value(IrInput input, SimulationInput i, IReadOnlyDictionary<string, double>? config) => input switch
    {
        IrInput.Simulation { Symbol: var s } => s switch
        {
            SimulationSymbolCode.RestLeft => i.Rest.Left,
            SimulationSymbolCode.RestTop => i.Rest.Top,
            SimulationSymbolCode.RestRight => i.Rest.Right,
            SimulationSymbolCode.RestBottom => i.Rest.Bottom,
            SimulationSymbolCode.AnchorX => i.Anchor.X,
            SimulationSymbolCode.AnchorY => i.Anchor.Y,
            SimulationSymbolCode.PointerX => i.Pointer.X,
            SimulationSymbolCode.PointerY => i.Pointer.Y,
            SimulationSymbolCode.PointerVelocityX => i.PointerVelocity.X,
            SimulationSymbolCode.PointerVelocityY => i.PointerVelocity.Y,
            SimulationSymbolCode.Dt => i.Dt,
            SimulationSymbolCode.Scale => i.Scale,
            _ => throw new ArgumentOutOfRangeException(nameof(input)),
        },
        IrInput.Config { Path: var path } => config![path],
        _ => throw new ArgumentOutOfRangeException(nameof(input)),
    };

    /// <summary>The lane at <paramref name="path"/> (<c>Position[3].X</c>) of a boxed struct, as a register holds it.</summary>
    static double Lane(object value, string path)
    {
        object current = value;
        foreach (var part in Parts(path))
        {
            if (part.Index is int index)
            {
                var element = current.GetType().GetFields(BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic).Single().FieldType;
                current = typeof(Translated).GetMethod(nameof(Element), BindingFlags.Static | BindingFlags.NonPublic)!
                    .MakeGenericMethod(current.GetType(), element).Invoke(null, [current, index])!;
            }
            else
            {
                current = current.GetType().GetField(part.Name!, BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic)!.GetValue(current)!;
            }
        }
        return current switch
        {
            double d => d,
            int n => n,
            bool b => b ? 1 : 0,
            _ => throw new InvalidOperationException($"{path} is a {current.GetType()}"),
        };
    }

    static IEnumerable<(string? Name, int? Index)> Parts(string path)
    {
        foreach (var dotted in path.Split('.'))
        {
            var name = dotted;
            int bracket = name.IndexOf('[');
            if (bracket != 0) yield return (bracket < 0 ? name : name[..bracket], null);
            while (bracket >= 0)
            {
                int close = name.IndexOf(']', bracket);
                yield return (null, int.Parse(name[(bracket + 1)..close], System.Globalization.CultureInfo.InvariantCulture));
                bracket = name.IndexOf('[', close);
            }
        }
    }

    static object Element<TArray, TElement>(object array, int index)
        where TArray : struct
    {
        var copy = (TArray)array;
        return Unsafe.Add(ref Unsafe.As<TArray, TElement>(ref copy), index)!;
    }
}
