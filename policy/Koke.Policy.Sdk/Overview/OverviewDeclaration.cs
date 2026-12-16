// SPDX-License-Identifier: MIT
using System.Buffers.Binary;
using System.Globalization;
using System.Security.Cryptography;
using System.Text;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Sdk.Overview;

/// <summary>A node as the contract's OverviewNode has it: its outputs by their places in the frame program's.</summary>
sealed record OverviewNodeDecl(OverviewView View, bool ForEach, uint Transform, uint? Tint, bool Panels, uint? Depth);

/// <summary>A driven value as the contract's OverviewValue has it.</summary>
sealed record OverviewValueDecl(IrProgramDecl Target, UiAnimation Animation, EffectPrecision Precision);

/// <summary>
/// An overview mode as the SDK declares it to kokeWM (<see cref="Command.DeclareOverview"/>): its
/// frame program translated, its driven values' targets recorded, its nodes' outputs by place,
/// held to the caps of the contract the SDK can see before sending. <see cref="Of"/> makes one;
/// <see cref="PolicyBuilder.OverviewModes"/> does it for a policy's modes.
/// </summary>
public sealed class OverviewDeclaration
{
    /// <summary>The most node templates of a mode (the freeze table 1.7).</summary>
    public const int MaxTemplates = 64;

    /// <summary>The items kokeWM draws of a <see cref="OverviewNode.ForEach"/> node (more are not drawn), and the times the cost of one counts.</summary>
    public const int MaxItems = 64;

    /// <summary>The most inputs of a mode (DeclarationLimits.overview_inputs).</summary>
    public const int MaxInputs = 64;

    /// <summary>The most driven values of a mode.</summary>
    public const int MaxModeValues = 8;

    /// <summary>The most driven values of an item.</summary>
    public const int MaxItemValues = 4;

    /// <summary>The highest weighted cost of a mode after its expansion (DeclarationLimits.overview_total_cost).</summary>
    public const int MaxTotalCost = 65_536;

    /// <summary>The buttons a pointer entry may hold: BTN_LEFT, BTN_RIGHT, BTN_MIDDLE.</summary>
    static readonly uint[] Buttons = [0x110, 0x111, 0x112];

    static readonly string[] HomographyLanes = ["M11", "M12", "M13", "M21", "M22", "M23", "M31", "M32", "M33"];

    OverviewDeclaration(OverviewMode mode, OverviewProgram frame, IrProgramDecl frameDecl, List<OverviewNodeDecl> nodes,
        List<OverviewValueDecl> modeValues, List<OverviewValueDecl> itemValues, long totalCost)
    {
        Mode = mode;
        Outputs = frame.Outputs;
        Frame = frameDecl;
        Nodes = nodes;
        ModeValues = modeValues;
        ItemValues = itemValues;
        TotalCost = totalCost;
        Revision = RevisionOf();
    }

    /// <summary>The mode as the policy gave it (its entry, source, closing, inputs, drag, wheel, motions and config paths go over as they are).</summary>
    internal OverviewMode Mode { get; }

    /// <summary>The frame program's outputs, by their lanes' names.</summary>
    internal IReadOnlyList<string> Outputs { get; }

    internal IrProgramDecl Frame { get; }

    internal IReadOnlyList<OverviewNodeDecl> Nodes { get; }

    internal IReadOnlyList<OverviewValueDecl> ModeValues { get; }

    internal IReadOnlyList<OverviewValueDecl> ItemValues { get; }

    /// <summary>The weighted cost after the expansion: each node's frame cost (64 times for a <see cref="OverviewNode.ForEach"/> one), each mode value's target's, and 64 times each item value's.</summary>
    internal long TotalCost { get; }

    /// <summary>The declaration's revision (not 0): a hash of what it declares, so that the same mode declared again has the same.</summary>
    internal uint Revision { get; }

    /// <summary>
    /// The declaration of <paramref name="mode"/>: its frame program's translated KIR1, its driven
    /// values' targets recorded, and its nodes' fields as output places; checked against the caps
    /// of the contract the SDK can see (64 templates, 64 inputs, 8 mode and 4 item values, each
    /// program's code, inputs and weighted cost, the cost after the expansion, the keys' lengths,
    /// a click's node, a step or a number that moves, the drag's and the wheel's numbers), and a
    /// drop's and a send's rules (stage 5; m8-stage5-freeze 1.5: a drop on a ForEach Group node of
    /// a GroupGrid mode without a drag, one at most, sending the window it lifted to the group
    /// under the pointer; a send's window and group for the mode's source, its number 1 to 64, a
    /// direction of the contract, never a drag's release's).
    /// kokeWM checks the config paths' kinds and refuses one it does not know.
    /// </summary>
    /// <exception cref="OverviewException">The mode cannot be declared: the message says why.</exception>
    public static OverviewDeclaration Of(OverviewMode mode)
    {
        ArgumentNullException.ThrowIfNull(mode);
        string name = mode.Frame.GetType().Name;
        CheckEntry(mode.Entry);
        CheckEnums(mode);
        if (mode.Nodes.Count > MaxTemplates)
            throw new OverviewException($"the mode of {name} has {mode.Nodes.Count} node templates, more than kokeWM's {MaxTemplates}");
        if (mode.ModeValues.Count > MaxModeValues)
            throw new OverviewException($"the mode of {name} drives {mode.ModeValues.Count} values, more than kokeWM's {MaxModeValues}");
        if (mode.ItemValues.Count > MaxItemValues)
            throw new OverviewException($"the mode of {name} drives {mode.ItemValues.Count} values of each item, more than kokeWM's {MaxItemValues}");
        CheckInputs(mode);
        if (mode.Drag is { } drag) CheckDrag(drag, mode.Source);
        if (mode.Wheel is { } wheel) CheckWheel(wheel);
        var frame = mode.Frame.Program;
        var nodes = mode.Nodes.Select(n => Node(name, frame, n)).ToList();
        var frameDecl = new IrProgramDecl(frame.Code, [.. frame.Inputs.Select(i => FrameInput(name, mode, i))]);
        var modeValues = mode.ModeValues.Select((v, i) => Value(name, $"mode value {i}", v)).ToList();
        var itemValues = mode.ItemValues.Select((v, i) => Value(name, $"item value {i}", v)).ToList();
        long frameCost = IrCost.Of(frame.Code).Units;
        long total = mode.Nodes.Sum(n => (n.ForEach ? MaxItems : 1) * frameCost)
            + modeValues.Sum(v => IrCost.Of(v.Target.Code).Units)
            + MaxItems * itemValues.Sum(v => IrCost.Of(v.Target.Code).Units);
        if (total > MaxTotalCost)
            throw new OverviewException(
                $"the mode of {name} costs {total} units after its expansion (its frame program's {frameCost} for each node, {MaxItems} times for a ForEach one, and its values' targets'), more than kokeWM's {MaxTotalCost}");
        return new(mode, frame, frameDecl, nodes, modeValues, itemValues, total);
    }

    static void Name(string what, string text)
    {
        if (text.Length == 0 || Encoding.UTF8.GetByteCount(text) > OverviewMode.MaxPath)
            throw new OverviewException($"{what} \"{text}\" is not 1 to {OverviewMode.MaxPath} bytes");
    }

    static void CheckEntry(OverviewEntry entry)
    {
        switch (entry)
        {
            case OverviewEntry.Key key:
                Name("an entry's keys", key.Keys);
                break;
            case OverviewEntry.Pointer pointer:
                Name("an entry's modifiers", pointer.Modifiers);
                if (!Buttons.Contains(pointer.Button))
                    throw new OverviewException($"an entry's button 0x{pointer.Button:x} is not BTN_LEFT, BTN_RIGHT or BTN_MIDDLE");
                break;
            default:
                throw new OverviewException("a mode needs an entry: its keys or its pointer");
        }
    }

    // A value the contract does not have is a BadEnum to kokeWM, which drops the whole frame;
    // a cause or a source past J-5392's is INVALID.
    static void CheckEnums(OverviewMode mode)
    {
        if (!Enum.IsDefined(mode.Source)) throw new OverviewException($"the mode's source {mode.Source} is no source of the contract");
        if (!Enum.IsDefined(mode.Closing)) throw new OverviewException($"the mode's closing {mode.Closing} is no closing of the contract");
        if (mode.GroupCause is not (GroupSwitchCause.Expo or GroupSwitchCause.Cube))
            throw new OverviewException($"the mode asks a group switch with {mode.GroupCause}: an overview asks with Expo or Cube (J-5392)");
        if (mode.WindowSource is not (ActivationSource.Overview or ActivationSource.Switcher))
            throw new OverviewException($"the mode asks an activation with {mode.WindowSource}: an overview asks with Overview or Switcher (J-5392)");
        foreach (var value in mode.ModeValues.Concat(mode.ItemValues))
        {
            if (value is not null && !Enum.IsDefined(value.Precision))
                throw new OverviewException($"a driven value's precision {value.Precision} is no precision of the contract");
        }
    }

    // Where an action is taken: the rules of a send are a drop's, another input's, or a drag's
    // release's (KP/overview.rs' ActionAt).
    enum ActionAt
    {
        Input,
        Drop,
        Release,
    }

    static void CheckInputs(OverviewMode mode)
    {
        if (mode.Inputs.Count > MaxInputs)
            throw new OverviewException($"the mode takes {mode.Inputs.Count} inputs, more than kokeWM's {MaxInputs}");
        int drops = 0;
        foreach (var input in mode.Inputs)
        {
            switch (input.On)
            {
                case OverviewTrigger.Key key:
                    Name("an input's keys", key.Keys);
                    break;
                case OverviewTrigger.Click click when click.Node < 0 || click.Node >= mode.Nodes.Count:
                    throw new OverviewException($"an input clicks node {click.Node}, which the mode does not have");
                case OverviewTrigger.Drop drop:
                    CheckDrop(mode, drop, ++drops);
                    break;
            }
            bool dropped = input.On is OverviewTrigger.Drop;
            if (dropped && input.Action is not OverviewAction.SendWindow { Window: SendWindow.Dragged, To: SendTarget.UnderPointer })
                throw new OverviewException($"a drop's action is not SendDragged (the lifted window to the group under the pointer): {input.Action}");
            CheckAction(input.Action, mode.Source, dropped ? ActionAt.Drop : ActionAt.Input);
        }
    }

    // A drop (stage 5), the `nth` of the mode's, against KP/overview.rs' rules: on a ForEach node
    // of a Group view, in a mode of the grid of groups, one alone, and none with a drag.
    static void CheckDrop(OverviewMode mode, OverviewTrigger.Drop drop, int nth)
    {
        if (drop.Node < 0 || drop.Node >= mode.Nodes.Count)
            throw new OverviewException($"an input drops on node {drop.Node}, which the mode does not have");
        if (mode.Nodes[drop.Node] is not { View: OverviewView.Group, ForEach: true })
            throw new OverviewException($"an input drops on node {drop.Node}, not a ForEach node of a Group view");
        if (mode.Source != OverviewSource.GroupGrid)
            throw new OverviewException($"a drop in a mode of another source than GroupGrid ({mode.Source})");
        if (nth > 1)
            throw new OverviewException("a second drop in the mode: it takes one at most");
        if (mode.Drag is not null)
            throw new OverviewException("a drop in a mode with a drag: the press would be both's");
    }

    static void CheckAction(OverviewAction? action, OverviewSource source, ActionAt at)
    {
        switch (action)
        {
            case null:
                throw new OverviewException("an input of the mode does nothing: give it an action");
            case OverviewAction.Step { By: 0 }:
            case OverviewAction.Number { Place: 0 }:
                throw new OverviewException($"the action {action} moves the choice nowhere (a step is -1 or +1, a number 1 on)");
            case OverviewAction.Direction { Edge: var edge } when edge == SnapEdge.Unspecified || !Enum.IsDefined(edge):
                throw new OverviewException($"the action {action} moves the choice in no direction of the contract");
            case OverviewAction.SendWindow send:
                CheckSend(send, source, at);
                break;
        }
    }

    // A send (stage 5) taken at `at` in a mode of `source`, against KP/overview.rs' rules.
    static void CheckSend(OverviewAction.SendWindow send, OverviewSource source, ActionAt at)
    {
        if (at == ActionAt.Release) throw new OverviewException($"a drag's release does not send: {send}");
        bool ofGroups = source is OverviewSource.GroupGrid or OverviewSource.GroupRow;
        string? wrong = send.Window switch
        {
            null => "without its window",
            SendWindow.Dragged when at != ActionAt.Drop => "of the dragged window outside a drop",
            SendWindow.UnderPointer when !ofGroups => "of the window under the pointer in a mode of no group source",
            SendWindow.Chosen when ofGroups => "of the chosen window in a mode of no window source",
            _ => null,
        };
        wrong ??= send.To switch
        {
            null => "without its group",
            SendTarget.UnderPointer when !ofGroups => "to the group under the pointer in a mode of no group source",
            SendTarget.Chosen when !ofGroups => "to the chosen group in a mode of no group source",
            SendTarget.Number { Place: < 1 or > MaxItems } => "to a number outside 1..=64",
            // A value the contract does not have is a BadEnum to kokeWM, which drops the whole frame.
            SendTarget.Direction { Edge: var edge } when edge == SnapEdge.Unspecified || !Enum.IsDefined(edge) => "in no direction of the contract",
            _ => null,
        };
        if (wrong is not null) throw new OverviewException($"a send {wrong}: {send}");
    }

    // The wire carries these as floats: a double past float's range is infinite there.
    static void Finite(string what, params double?[] values)
    {
        if (values.Any(v => v is { } d && !float.IsFinite((float)d))) throw new OverviewException($"{what} is not finite");
    }

    static void CheckDrag(OverviewDrag drag, OverviewSource source)
    {
        Finite("the drag's scale", drag.ScaleX, drag.ScaleY);
        Finite("the drag's second axis's clamp", drag.MinY, drag.MaxY);
        if (drag.MinY > drag.MaxY) throw new OverviewException("the drag's second axis's least value is over its most");
        if (drag.Snap is not null && drag.Pages is not null) throw new OverviewException("the drag snaps to multiples or to pages, not both");
        if (drag.Snap is { } snap && !(float.IsFinite((float)snap) && (float)snap > 0)) throw new OverviewException($"the drag snaps to multiples of {snap}: a finite number above 0 (as a float)");
        if (drag.Pages is { } pages && !(double.IsFinite(pages.Period) && pages.Period > 0))
            throw new OverviewException($"the drag's pages divide a period of {pages.Period}: a finite number above 0");
        if (drag.OnRelease is { } release) CheckAction(release, source, ActionAt.Release);
    }

    static void CheckWheel(OverviewWheel wheel)
    {
        Finite("the wheel", wheel.Step, wheel.Min, wheel.Max);
        if (wheel.Min > wheel.Max) throw new OverviewException("the wheel's least value is over its most");
    }

    // The place of the field's first lane when `lanes` follow it in order.
    static uint Field(string frame, OverviewProgram program, string field, string kind, string[] lanes)
    {
        string first = lanes.Length == 0 ? field : $"{field}.{lanes[0]}";
        int at = program.Outputs.ToList().IndexOf(first);
        bool fits = at >= 0 && at + Math.Max(lanes.Length, 1) <= program.Outputs.Count
            && lanes.Select((lane, i) => program.Outputs[at + i] == $"{field}.{lane}").All(b => b);
        return fits ? (uint)at : throw new OverviewException($"a node names {field}, which is no {kind} of {frame}'s outputs");
    }

    static OverviewNodeDecl Node(string frame, OverviewProgram program, OverviewNode node)
    {
        ArgumentNullException.ThrowIfNull(node);
        if (!Enum.IsDefined(node.View)) throw new OverviewException($"a node's view {node.View} is none of the contract's");
        uint transform = Field(frame, program, node.Transform, "Homography", HomographyLanes);
        uint? tint = node.Tint is { } t ? Field(frame, program, t, "OverviewTint", ["Brightness", "Alpha"]) : null;
        uint? depth = node.Depth is { } d ? Field(frame, program, d, "double", []) : null;
        return new(node.View, node.ForEach, transform, tint, node.Panels, depth);
    }

    static IrInput FrameInput(string frame, OverviewMode mode, OverviewLeaf leaf) => leaf switch
    {
        { Symbol: { } symbol } => new IrInput.Overview(symbol),
        { Extra: OverviewExtra.Config c } => new IrInput.Config(c.Path),
        { Extra: OverviewExtra.ModeValue m } => m.Place < mode.ModeValues.Count
            ? new IrInput.OverviewValue((uint)m.Place)
            : throw new OverviewException($"{frame} reads mode value {m.Place}, which the mode does not drive ({mode.ModeValues.Count} values)"),
        { Extra: OverviewExtra.ItemValue i } => i.Place < mode.ItemValues.Count
            ? new IrInput.OverviewValue((uint)(mode.ModeValues.Count + i.Place))
            : throw new OverviewException($"{frame} reads item value {i.Place}, which the mode does not drive ({mode.ItemValues.Count} values)"),
        _ => throw new InvalidOperationException($"no input {leaf}"),
    };

    // A driven value: its target recorded as one program of one output, "target".
    static OverviewValueDecl Value(string frame, string which, OverviewValue value)
    {
        ArgumentNullException.ThrowIfNull(value);
        var builder = new IrBuilder();
        UiList<byte> code;
        IReadOnlyList<OverviewLeaf> reads;
        try
        {
            var target = IrBuilder.Recording(builder, () => value.Target(new OverviewSymbols()));
            int node = target.In(builder);
            (code, reads) = builder.Encode("target", [node], n => builder.LeafOf(n) as OverviewLeaf);
        }
        catch (EffectException e)
        {
            throw new OverviewException($"the target of {frame}'s {which} cannot be recorded: {e.Message}", e);
        }
        if (code.Count > EffectRecorder.MaxProgramBytes)
            throw new OverviewException($"the target of {frame}'s {which} is {code.Count} bytes, more than {EffectRecorder.MaxProgramBytes}");
        if (reads.Count > EffectRecorder.MaxProgramInputs)
            throw new OverviewException($"the target of {frame}'s {which} reads {reads.Count} inputs, more than {EffectRecorder.MaxProgramInputs}");
        if (OverviewPrograms.PastCost($"{frame}'s {which}", "target", code) is { } past) throw new OverviewException(past);
        IrInput Input(OverviewLeaf leaf) => leaf switch
        {
            { Symbol: { } symbol } => new IrInput.Overview(symbol),
            { Extra: OverviewExtra.Config c } => new IrInput.Config(c.Path),
            _ => throw new InvalidOperationException($"a target reads {leaf}"),
        };
        return new(new IrProgramDecl(code, [.. reads.Select(Input)]), value.Animation, value.Precision);
    }

    // What the declaration says, written once in a fixed order and in the invariant culture
    // (records print their numbers by the current one): the same mode gives the same text.
    uint RevisionOf()
    {
        var culture = CultureInfo.CurrentCulture;
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        try
        {
            return Hash();
        }
        finally
        {
            CultureInfo.CurrentCulture = culture;
        }
    }

    uint Hash()
    {
        var text = new StringBuilder();
        void Program(IrProgramDecl p) => text.Append(Convert.ToHexString([.. p.Code])).Append('|').AppendJoin(',', p.Inputs).Append(';');
        Program(Frame);
        foreach (var v in ModeValues.Concat(ItemValues))
        {
            Program(v.Target);
            text.Append(v.Animation).Append(v.Precision).Append(';');
        }
        text.AppendJoin(';', Nodes).Append('|');
        var mode = Mode;
        text.Append(mode.Entry).Append(mode.Entry.Flags).Append(mode.Entry.ConfigAction).Append('|')
            .Append(mode.Source).Append(mode.Closing).Append(mode.HoldsModifiers).Append(mode.ShowsGroupSwitch)
            .Append(mode.GroupCause).Append(mode.WindowSource).Append(mode.Background).Append(mode.BackgroundFromConfig).Append('|')
            .AppendJoin(';', mode.Inputs).Append('|').Append(mode.Drag).Append(mode.Drag?.Pages).Append(mode.Drag?.OnRelease).Append('|')
            .Append(mode.Wheel).Append(mode.OpenAnimation).Append(mode.OpenAnimationFromConfig).Append(mode.PointerChooses).Append(mode.DefaultPackage);
        // A Curve.Lut prints its list's type, not its values: they are added after the rest.
        foreach (var motion in ModeValues.Concat(ItemValues).Select(v => v.Animation).Append(mode.OpenAnimation).Append(mode.Drag?.SnapAnimation))
        {
            if (motion is UiAnimation.Timed { Curve: Curve.Lut lut })
                text.Append("|lut:").AppendJoin(',', lut.Values.Select(BitConverter.SingleToInt32Bits));
        }
        uint hash = BinaryPrimitives.ReadUInt32LittleEndian(SHA256.HashData(Encoding.UTF8.GetBytes(text.ToString())));
        return hash == 0 ? 1 : hash;
    }
}

/// <summary>
/// A policy's overview modes (stage 4): each declared (ids 1 on, in their order) when a session
/// or generation opens, after the effects and simulations. kokeWM's refusals are logged.
/// </summary>
sealed class OverviewSet
{
    /// <summary>The kinds of events the set hears.</summary>
    public static readonly Type[] Heard = [typeof(Event.DeclarationsRefused)];

    /// <summary>The most modes declared at once (DeclarationLimits.overview_modes at stage 4).</summary>
    public const int MaxModes = 16;

    readonly PolicyContext _context;
    readonly IReadOnlyList<Command> _opening;

    /// <exception cref="OverviewException">A mode cannot be declared (<see cref="OverviewDeclaration.Of"/>).</exception>
    public OverviewSet(PolicyContext context, IReadOnlyList<OverviewMode> modes)
    {
        _context = context;
        _opening = [.. modes.Select((mode, i) => new Command.DeclareOverview(new OverviewModeId((uint)i + 1), OverviewDeclaration.Of(mode)))];
    }

    /// <summary>The commands a session or generation opens with: every mode declared.</summary>
    public IReadOnlyList<Command> Open(World world) => _opening;

    /// <summary>What <paramref name="e"/> tells of the modes: kokeWM's refusals, logged.</summary>
    public void Handle(Changes changes, Event e)
    {
        if (e is not Event.DeclarationsRefused refused) return;
        foreach (var r in refused.Declarations.Where(r => r.Kind == DeclarationKind.Overview))
            _context.Log.WriteLine($"kokeWM refused overview mode {r.DeclaredId?.ToString() ?? "?"} of the policy's (command {r.Index} of its batch): {r.Detail}");
    }
}
