// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk.Simulations;

namespace Koke.Policy.Sdk.Overview;

/// <summary>
/// What an overview mode's frame program reads (the freeze table 1.4's OverviewSymbol, in its
/// order): how open the mode is, the item it runs for and the count, the choice and its motion,
/// the drag's two axes, the wheel, the output's physical size, the item's logical rectangle, the
/// grid's rows and columns; and by method, the mode's and the item's driven values
/// (<see cref="ModeValue"/>, <see cref="ItemValue"/>) and config.toml's numbers
/// (<see cref="Config"/>). kokeWM gives them every frame; the C# body only runs in the SDK's
/// tests.
/// </summary>
public struct OverviewFrameInput
{
    /// <summary>0 closed .. 1 open (the opening motion's value).</summary>
    public double Open;

    /// <summary>
    /// The item's index (a node that is not <see cref="OverviewNode.ForEach"/>: 0). A mode of
    /// windows (<see cref="OverviewSource.OutputWindows"/>,
    /// <see cref="OverviewSource.ShownOutputWindows"/>) that closes after its motion keeps its
    /// items in their order at its choice or cancel to the end of its closing: the policy's
    /// raise of the window chosen, or another restacking then, moves the windows, not the items;
    /// a window that goes drops out and one that comes is not added (kokeWM's reading,
    /// judgment-log 142).
    /// </summary>
    public double Index;

    /// <summary>The source's item count (during such a closing, of the items kept).</summary>
    public double Count;

    /// <summary>The chosen item's index (during such a closing, on the items kept).</summary>
    public double Choice;

    /// <summary>The choice's motion's value (a scroll between items).</summary>
    public double ChoiceMotion;

    /// <summary>The drag's first axis (<see cref="OverviewDrag"/>).</summary>
    public double DragX;

    /// <summary>The drag's second axis.</summary>
    public double DragY;

    /// <summary>The wheel's value (<see cref="OverviewWheel"/>).</summary>
    public double Wheel;

    /// <summary>The output's physical width, px.</summary>
    public double OutputWidth;

    /// <summary>The output's physical height, px.</summary>
    public double OutputHeight;

    /// <summary>The item's logical rectangle: a window's frame, a group's output (a node that is not <see cref="OverviewNode.ForEach"/>: the output's).</summary>
    public Edges Item;

    /// <summary>The grid's rows (<see cref="OverviewSource.GroupGrid"/>).</summary>
    public double Rows;

    /// <summary>The grid's columns.</summary>
    public double Columns;

    // What the methods give when the C# body runs (the tests' reference); kokeWM gives its own.
    internal IReadOnlyDictionary<string, double>? ConfigValues;
    internal IReadOnlyList<double>? ModeValues;
    internal IReadOnlyList<double>? ItemValues;

    /// <summary>The config.toml number at <paramref name="path"/>, which kokeWM resolves; the path is a string constant.</summary>
    /// <exception cref="InvalidOperationException">The C# body runs outside the SDK's tests, which give the values.</exception>
    public readonly double Config(string path) =>
        ConfigValues is { } values && values.TryGetValue(path, out double value)
            ? value
            : throw new InvalidOperationException($"config value {path} is kokeWM's: an overview's C# runs only as kokeWM's translated program");

    /// <summary>The mode's driven value <paramref name="place"/> (<see cref="OverviewMode.ModeValues"/>); the place is a constant.</summary>
    /// <exception cref="InvalidOperationException">The C# body runs outside the SDK's tests, which give the values.</exception>
    public readonly double ModeValue(int place) =>
        ModeValues is { } values && place >= 0 && place < values.Count
            ? values[place]
            : throw new InvalidOperationException($"mode value {place} is kokeWM's: an overview's C# runs only as kokeWM's translated program");

    /// <summary>The item's driven value <paramref name="place"/> (<see cref="OverviewMode.ItemValues"/>; a node that is not <see cref="OverviewNode.ForEach"/>: 0); the place is a constant.</summary>
    /// <exception cref="InvalidOperationException">The C# body runs outside the SDK's tests, which give the values.</exception>
    public readonly double ItemValue(int place) =>
        ItemValues is { } values && place >= 0 && place < values.Count
            ? values[place]
            : throw new InvalidOperationException($"item value {place} is kokeWM's: an overview's C# runs only as kokeWM's translated program");
}

/// <summary>
/// A node's transform to the output (the freeze table 1.4's OverviewNode.transform): a 3x3
/// homography, row by row, that maps the node's unit square (its view's own coordinates, 0..1)
/// to the output's physical px. The translator knows its fields by its fixed table.
/// </summary>
public struct Homography
{
    /// <summary>Row 1.</summary>
    public double M11, M12, M13;

    /// <summary>Row 2.</summary>
    public double M21, M22, M23;

    /// <summary>Row 3.</summary>
    public double M31, M32, M33;
}

/// <summary>A node's tint (OverviewNode.tint): a brightness, then an alpha.</summary>
public struct OverviewTint
{
    /// <summary>The brightness its colors are multiplied by (the cube's facing light is the program's).</summary>
    public double Brightness;

    /// <summary>Its alpha.</summary>
    public double Alpha;
}

/// <summary>
/// What every overview frame program says of itself (stage 4; m7-plan 4.6). A frame program
/// derives from <see cref="OverviewFrame{TOutputs}"/>; an <see cref="OverviewMode"/> names one.
/// </summary>
public abstract class OverviewFrame
{
    private protected OverviewFrame()
    {
    }

    /// <summary>The translated program (<see cref="OverviewPrograms"/>).</summary>
    /// <exception cref="OverviewException">Its compile ran no translator, or its program is past kokeWM's caps.</exception>
    internal OverviewProgram Program => OverviewPrograms.Of(GetType());
}

/// <summary>
/// An overview mode's frame program (m7-plan 4.6, the freeze table 1.4): from what kokeWM gives
/// (<see cref="OverviewFrameInput"/>), it writes <typeparamref name="TOutputs"/>, a struct of
/// doubles, <see cref="Homography"/>, <see cref="OverviewTint"/> and structs and inline arrays of
/// them, whose fields the mode's nodes name (<see cref="OverviewNode.Transform"/>,
/// <see cref="OverviewNode.Tint"/>, <see cref="OverviewNode.Depth"/>). kokeWM runs it once for
/// each node that is not a <c>for_each</c> one and once per item for each that is, every frame,
/// on outputs that start at 0. kokeWM never runs this C#: the translator (Koke.Policy.Translate)
/// turns <see cref="Frame"/> into KIR1, or refuses it with a KOKE7xxx error at its line; the
/// C# it takes is a simulation entry's (constant <c>for</c> loops, <c>if</c> and <c>?:</c>, the
/// source's own static and struct methods, <see cref="Math"/> and <see cref="SimulationMath"/>).
/// </summary>
/// <typeparam name="TOutputs">What the program writes.</typeparam>
public abstract class OverviewFrame<TOutputs> : OverviewFrame
    where TOutputs : struct
{
    /// <summary>Writes the outputs of one node (or one item of a <c>for_each</c> node) for this frame.</summary>
    protected abstract void Frame(ref TOutputs output, in OverviewFrameInput input);

    /// <summary>Runs <see cref="Frame"/>'s C# on outputs that start at 0 (the reference the SDK's tests hold the translated program to).</summary>
    internal TOutputs Run(in OverviewFrameInput input)
    {
        TOutputs output = default;
        Frame(ref output, in input);
        return output;
    }
}
