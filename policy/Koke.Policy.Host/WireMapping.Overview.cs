// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk.Overview;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

// The policy's overview modes (stage 4; m7-stage4-freeze 1.4) as the contract's DeclareOverview
// (stage 5's drop and sends too, m8-stage5-freeze 1.1, 1.2), its answers as OverviewCommand, and
// kokeWM's Custom actions (Event.overview_custom) as the SDK's event: a forgotten mode is its id
// alone; the instance and request go back as they came.
static partial class WireMapping
{
    static W.OverviewModeId ToWire(OverviewModeId id) => new() { Value = id.Value };

    static OverviewModeId? ToSdk(W.OverviewModeId? id) => id is null ? null : new OverviewModeId(id.Value);

    static W.DeclareOverview ToWire(Sdk.Command.DeclareOverview declare)
    {
        var wire = new W.DeclareOverview { Id = ToWire(declare.Id) };
        if (declare.Mode is not { } decl) return wire;
        var mode = decl.Mode;
        var body = new W.OverviewBody
        {
            Entry = ToWire(mode.Entry),
            Source = (W.OverviewSource)mode.Source,
            Closing = (W.OverviewClosing)mode.Closing,
            HoldsModifiers = mode.HoldsModifiers,
            ShowsGroupSwitch = mode.ShowsGroupSwitch,
            GroupCause = (W.GroupSwitchCause)mode.GroupCause,
            WindowSource = (W.ActivationSource)mode.WindowSource,
            Background = mode.Background.Rgba,
            Nodes = { decl.Nodes.Select(ToWire) },
            Frame = ToWire(decl.Frame),
            Inputs = { mode.Inputs.Select(ToWire) },
            Drag = mode.Drag is { } drag ? ToWire(drag) : null,
            Wheel = mode.Wheel is { } wheel ? ToWire(wheel) : null,
            OpenAnimation = ToWire(mode.OpenAnimation),
            ModeValues = { decl.ModeValues.Select(ToWire) },
            ItemValues = { decl.ItemValues.Select(ToWire) },
            BackgroundFromConfig = mode.BackgroundFromConfig ?? "",
            OpenAnimationFromConfig = mode.OpenAnimationFromConfig ?? "",
            PointerChooses = mode.PointerChooses,
        };
        wire.Body = body;
        wire.DefaultPackage = mode.DefaultPackage;
        wire.Revision = decl.Revision;
        return wire;
    }

    static W.OverviewEntry ToWire(OverviewEntry entry)
    {
        var wire = new W.OverviewEntry
        {
            Flags = entry.Flags is { } flags
                ? new W.BindingFlags { Repeat = flags.Repeat, WhenLocked = flags.WhenLocked, WhenInhibited = flags.WhenInhibited }
                : null,
            ConfigAction = entry.ConfigAction ?? "",
        };
        switch (entry)
        {
            case OverviewEntry.Key key:
                wire.Key = key.Keys;
                break;
            case OverviewEntry.Pointer pointer:
                wire.Pointer = new W.OverviewPointerEntry { Modifiers = pointer.Modifiers, Button = pointer.Button };
                break;
            default:
                throw new ArgumentOutOfRangeException(nameof(entry), entry, "no entry of the contract");
        }
        return wire;
    }

    static W.OverviewNode ToWire(OverviewNodeDecl node)
    {
        var wire = new W.OverviewNode
        {
            View = (W.OverviewView)node.View,
            ForEach = node.ForEach,
            Transform = node.Transform,
            Panels = node.Panels,
        };
        if (node.Tint is { } tint) wire.Tint = tint;
        if (node.Depth is { } depth) wire.Depth = depth;
        return wire;
    }

    static W.OverviewValue ToWire(OverviewValueDecl value) => new()
    {
        Target = ToWire(value.Target),
        Animation = ToWire(value.Animation),
        Precision = (W.EffectPrecision)value.Precision,
    };

    static W.OverviewAction ToWire(OverviewAction action) => action switch
    {
        OverviewAction.ShowGroup => new W.OverviewAction { ShowGroup = new W.Empty() },
        OverviewAction.ShowWindow => new W.OverviewAction { ShowWindow = new W.Empty() },
        OverviewAction.Step step => new W.OverviewAction { Step = step.By },
        OverviewAction.Number number => new W.OverviewAction { Number = number.Place },
        OverviewAction.Direction direction => new W.OverviewAction { Direction = (W.SnapEdge)direction.Edge },
        OverviewAction.Close => new W.OverviewAction { Close = new W.Empty() },
        OverviewAction.Custom custom => new W.OverviewAction { Custom = custom.Action },
        OverviewAction.ShowUnderPointer => new W.OverviewAction { ShowUnderPointer = new W.Empty() },
        OverviewAction.SendWindow send => new W.OverviewAction { SendWindow = ToWire(send) },
        _ => throw new ArgumentOutOfRangeException(nameof(action), action, "no action of the contract"),
    };

    // A send (stage 5) as the contract's OverviewSend; OverviewDeclaration.Of checked that it
    // names its window and group.
    static W.OverviewSend ToWire(OverviewAction.SendWindow send)
    {
        var wire = new W.OverviewSend { Follow = send.Follow };
        switch (send.Window)
        {
            case SendWindow.Dragged:
                wire.Dragged = new W.Empty();
                break;
            case SendWindow.UnderPointer:
                wire.UnderPointer = new W.Empty();
                break;
            case SendWindow.Chosen:
                wire.Chosen = new W.Empty();
                break;
            default:
                throw new ArgumentOutOfRangeException(nameof(send), send.Window, "no window of the contract's sends");
        }
        switch (send.To)
        {
            case SendTarget.UnderPointer:
                wire.ToUnderPointer = new W.Empty();
                break;
            case SendTarget.Chosen:
                wire.ToChosen = new W.Empty();
                break;
            case SendTarget.Number number:
                wire.ToNumber = number.Place;
                break;
            case SendTarget.Direction direction:
                wire.ToDirection = (W.SnapEdge)direction.Edge;
                break;
            default:
                throw new ArgumentOutOfRangeException(nameof(send), send.To, "no group of the contract's sends");
        }
        return wire;
    }

    static W.OverviewInput ToWire(OverviewInput input)
    {
        var wire = new W.OverviewInput { Action = ToWire(input.Action) };
        switch (input.On)
        {
            case OverviewTrigger.Key key:
                wire.Key = key.Keys;
                break;
            case OverviewTrigger.Click click:
                wire.Click = (uint)click.Node;
                break;
            case OverviewTrigger.Release:
                wire.Release = new W.Empty();
                break;
            case OverviewTrigger.Drop drop:
                wire.Drop = (uint)drop.Node;
                break;
            default:
                throw new ArgumentOutOfRangeException(nameof(input), input.On, "no input of the contract");
        }
        return wire;
    }

    static W.OverviewDrag ToWire(OverviewDrag drag)
    {
        var wire = new W.OverviewDrag
        {
            ScaleX = (float)drag.ScaleX,
            ScaleXFromConfig = drag.ScaleXFromConfig ?? "",
            ScaleYFromConfig = drag.ScaleYFromConfig ?? "",
            SnapAnimationFromConfig = drag.SnapAnimationFromConfig ?? "",
            OnRelease = drag.OnRelease is { } release ? ToWire(release) : null,
        };
        if (drag.ScaleY is { } scaleY) wire.ScaleY = (float)scaleY;
        if (drag.MinY is { } min) wire.MinY = (float)min;
        if (drag.MaxY is { } max) wire.MaxY = (float)max;
        if (drag.Snap is { } snap) wire.Snap = (float)snap;
        if (drag.Pages is { } pages) wire.Pages = new W.OverviewPaging { Period = pages.Period, Reversed = pages.Reversed };
        if (drag.Snap is not null || drag.Pages is not null) wire.SnapAnimation = ToWire(drag.SnapAnimation);
        return wire;
    }

    static W.OverviewWheel ToWire(OverviewWheel wheel) => new()
    {
        Step = (float)wheel.Step,
        StepFromConfig = wheel.StepFromConfig ?? "",
        Min = (float)wheel.Min,
        Max = (float)wheel.Max,
    };

    static W.OverviewCommand ToWire(Sdk.Command.AnswerOverview answer)
    {
        var wire = new W.OverviewCommand { Mode = ToWire(answer.Mode), Instance = answer.Instance, Request = answer.Request };
        if (answer.Answer == OverviewAnswer.Choose) wire.Choose = new W.Empty();
        else wire.Close = new W.Empty();
        return wire;
    }

    static Sdk.Event.OverviewCustom ToSdk(W.OverviewCustom custom) => new(
        ToSdk(custom.Mode) ?? default,
        custom.Action,
        ToSdk(custom.Output),
        custom.Revision,
        custom.Instance,
        custom.Request)
    {
        Window = ToSdkOrNull(custom.Window),
        Group = custom.Group is null ? null : ToSdk(custom.Group),
    };
}
