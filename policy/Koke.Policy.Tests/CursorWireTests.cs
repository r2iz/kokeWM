// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.Decorated;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The host writes the SDK's <see cref="Command.DeclareCursor"/> as the contract's (stage 3): each
/// look, scope and form, the hotspot and the brightness, and a forgotten cursor as its id alone;
/// the gate leaves it out of a session of stage 2.
/// </summary>
public class CursorWireTests
{
    static W.DeclareCursor Wire(Command.DeclareCursor declare) => WireMapping.ToWire(declare).DeclareCursor;

    [Fact]
    public void AnImageCursorEverywhereIsTheContractsDeclareCursor()
    {
        var key = Image(9).Key;
        var wire = Wire(new(new CursorId(3), new CursorDecl(new CursorLook.Image(key), new Point(1.5, -2), new CursorScope.Everywhere(), CursorForm.Replace) { Brightness = 2.5 }));
        Assert.Equal(
            new W.DeclareCursor
            {
                Id = new W.CursorId { Value = 3 },
                Look = new W.CursorLook { Image = ByteString.CopyFrom([.. key.Bytes]) },
                Hotspot = new W.Point { X = 1.5, Y = -2 },
                Scope = new W.CursorScope { Everywhere = new W.Empty() },
                Form = W.CursorForm.Replace,
                Brightness = 2.5,
            },
            wire);
    }

    [Fact]
    public void ATreeOverWindowsAndAHoverAreTheContracts()
    {
        var root = new UiNode { Id = new UiNodeId(5), Content = new UiContent.Icon(UiIcon.Close) };
        var windows = Wire(new(new CursorId(1), new CursorDecl(
            new CursorLook.Tree(root), new Point(0, 0), new CursorScope.Windows(new WindowMatch { AppId = "foot", Roles = [WindowRole.Dialog] }), CursorForm.Decorate)));
        Assert.Equal(5u, windows.Look.Tree.Id.Value);
        Assert.Equal(W.UiIcon.Close, windows.Look.Tree.Content.Icon);
        Assert.Equal(new W.WindowMatch { AppId = "foot", Roles = { W.WindowRole.Dialog } }, windows.Scope.Windows);
        Assert.Equal(W.CursorForm.Decorate, windows.Form);
        Assert.Equal(0, windows.Brightness);
        var hover = Wire(new(new CursorId(2), new CursorDecl(
            new CursorLook.Tree(root), new Point(0, 0), new CursorScope.Hover(new UiSlotId(4), new UiNodeId(7)), CursorForm.Replace)));
        Assert.Equal(new W.UiNodeRef { Slot = new W.UiSlotId { Value = 4 }, Node = new W.UiNodeId { Value = 7 } }, hover.Scope.Hover);
    }

    [Fact]
    public void AForgottenCursorIsItsIdAlone()
    {
        Assert.Equal(new W.DeclareCursor { Id = new W.CursorId { Value = 6 } }, Wire(new(new CursorId(6), null)));
    }

    [Fact]
    public void AVersion2SessionLeavesTheCursorOut()
    {
        var log = new StringWriter();
        var command = WireMapping.ToWire(new Command.DeclareCursor(new CursorId(1), null));
        Assert.Equal(3u, TierGate.VersionOf(command));
        Assert.Empty(new TierGate(2, log, "host").Commands([command]));
        Assert.Contains("DeclareCursor", log.ToString());
    }
}
