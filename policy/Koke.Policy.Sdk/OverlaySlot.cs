// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// A place of the policy's for one <see cref="Overlay"/> at a time (stage 8;
/// <see cref="PolicyBuilder.Overlay"/> makes it). Showing another in it while one is shown changes
/// that one in place, without a flicker, and its time begins anew. In a session of an earlier stage
/// it shows nothing.
/// </summary>
/// <remarks>
/// kokeWM shows none while the screen is locked, and lets one go after a minute without a pause.
/// Of what the policy shows and hides in answer to one event it reads the first 64.
/// </remarks>
public sealed class OverlaySlot
{
    /// <summary>The kinds of events a slot hears.</summary>
    internal static readonly Type[] Heard = [typeof(Event.ImagesEvicted), typeof(Event.DeclarationsRefused)];

    readonly PolicyContext _context;
    readonly OverlayId _id;

    // What to show again, once, if kokeWM turns out not to hold an image of it; null: nothing.
    Overlay? _retried;

    internal OverlaySlot(PolicyContext context, OverlayId id)
    {
        _context = context;
        _id = id;
    }

    /// <summary>Whether the session's kokeWM has overlays (stage 8).</summary>
    public bool Supported => _context.ProtocolVersion >= 8;

    /// <summary>Shows <paramref name="overlay"/> from now on, for its time, in place of what the slot shows.</summary>
    public void Show(Changes changes, Overlay overlay)
    {
        ArgumentNullException.ThrowIfNull(changes);
        ArgumentNullException.ThrowIfNull(overlay);
        if (!Supported) return;
        Retry(overlay);
        Send(changes, overlay);
    }

    /// <summary>Lets go of what the slot shows, which fades now.</summary>
    public void Hide(Changes changes)
    {
        ArgumentNullException.ThrowIfNull(changes);
        if (!Supported) return;
        Retry(null);
        changes.Append(new Command.ShowOverlay(_id, null));
    }

    /// <summary>What <paramref name="e"/> asks of the slot, added to <paramref name="changes"/>.</summary>
    internal void Handle(Changes changes, Event e)
    {
        switch (e)
        {
            case Event.ImagesEvicted evicted:
                foreach (var key in evicted.Keys) _context.Ui.Forget(key);
                break;
            case Event.DeclarationsRefused refused:
                foreach (var r in refused.Declarations.Where(r => r.Kind == DeclarationKind.Overlay && r.DeclaredId == _id.Value)) Refused(changes, r);
                break;
        }
    }

    // An image is evicted while no part of the policy hears of it, too: the overlay that lacks one
    // is sent once more with all of its images.
    void Refused(Changes changes, RefusedDeclaration refused)
    {
        if (refused is not { Reason: DeclarationRefusal.UnknownImage, Image: { } lacked } || _retried is not { } overlay)
        {
            _context.Log.WriteLine($"kokeWM refused overlay {_id.Value} of the policy's ({refused.Reason?.ToString() ?? "?"}): {refused.Detail}");
            return;
        }
        // The refusal of one shown before this one.
        if (overlay.Images.All(image => image.Key != lacked)) return;
        foreach (var image in overlay.Images) _context.Ui.Forget(image.Key);
        Retry(null);
        Send(changes, overlay);
    }

    void Send(Changes changes, Overlay overlay)
    {
        foreach (var image in overlay.Images.Where(image => _context.Ui.ToSend(image.Key))) changes.Append(new Command.DeclareImage(image));
        changes.Append(new Command.ShowOverlay(_id, overlay.Declaration));
    }

    void Retry(Overlay? overlay)
    {
        var before = _retried;
        _retried = overlay;
        _context.Ui.Undoable(() => _retried = before);
    }
}
