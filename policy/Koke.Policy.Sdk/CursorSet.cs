// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// The cursors of a policy (stage 3; m6-plan 4.8, C5): declared, ids 1 on in their order, when a
/// session or generation opens (after its reset of the declarations, which forgot the ones
/// before), each after the images it shows that kokeWM may not hold (once a connection:
/// <see cref="UiSession"/>). An image kokeWM evicted is sent again before its next use, and a
/// cursor kokeWM refused for an image it did not hold is sent again with all its images, once an
/// opening.
/// </summary>
sealed class CursorSet
{
    /// <summary>The kinds of events the cursors hear.</summary>
    public static readonly Type[] Heard = [typeof(Event.ImagesEvicted), typeof(Event.DeclarationsRefused)];

    readonly PolicyContext _context;
    readonly IReadOnlyList<Cursor> _cursors;
    // The cursors (by their place) sent again for an image kokeWM did not hold since the opening,
    // which are not sent again for it until the next.
    readonly HashSet<int> _resent = [];

    public CursorSet(PolicyContext context, IReadOnlyList<Cursor> cursors)
    {
        _context = context;
        _cursors = cursors;
    }

    /// <summary>
    /// The commands a session or generation opens with: every cursor declared, each of which may
    /// be sent again once (a generation opened again, as a failed trial goes back to it, too).
    /// </summary>
    public IReadOnlyList<Command> Open(World world)
    {
        if (_resent.Count > 0)
        {
            int[] resent = [.. _resent];
            _resent.Clear();
            _context.Ui.Undoable(() => _resent.UnionWith(resent));
        }
        return [.. _cursors.SelectMany((_, at) => Declare(at))];
    }

    /// <summary>What <paramref name="e"/> asks of the cursors, added to <paramref name="changes"/>.</summary>
    public void Handle(Changes changes, Event e)
    {
        switch (e)
        {
            case Event.ImagesEvicted evicted:
                foreach (var key in evicted.Keys) _context.Ui.Forget(key);
                break;
            case Event.DeclarationsRefused refused:
                var cursors = refused.Declarations.Where(r => r.Kind == DeclarationKind.Cursor).ToList();
                foreach (var r in cursors.Where(r => r is not { Reason: DeclarationRefusal.UnknownImage, Image: not null }))
                    _context.Log.WriteLine($"kokeWM refused a cursor of the policy's (command {r.Index} of its batch): {r.Detail}");
                Unknown(changes, [.. cursors.Where(r => r.Reason == DeclarationRefusal.UnknownImage).Select(r => r.Image).OfType<UiImageKey>().Distinct()]);
                break;
        }
    }

    // The cursor at `at` declared (id at + 1), after the images it shows that kokeWM may not hold.
    List<Command> Declare(int at)
    {
        var cursor = _cursors[at];
        return
        [
            .. cursor.Images.Where(image => _context.Ui.ToSend(image.Key)).Select(image => new Command.DeclareImage(image)),
            new Command.DeclareCursor(new CursorId((uint)at + 1), cursor.Declaration),
        ];
    }

    // kokeWM did not hold `keys` (each cursor that shows one is refused for it, for the first it
    // does not hold): each such cursor is sent again once, with all its images (another may be
    // gone too, evicted while no part of the policy heard of it), each once.
    void Unknown(Changes changes, IReadOnlyList<UiImageKey> keys)
    {
        var refused = Enumerable.Range(0, _cursors.Count).Where(at => _cursors[at].Images.Any(image => keys.Contains(image.Key))).ToList();
        foreach (var key in keys) _context.Ui.Forget(key);
        foreach (int at in refused.Where(at => !_resent.Contains(at)))
        {
            foreach (var image in _cursors[at].Images) _context.Ui.Forget(image.Key);
        }
        foreach (int at in refused)
        {
            if (!_resent.Add(at))
            {
                _context.Log.WriteLine($"kokeWM again does not hold an image of the policy's cursor {at + 1}; it is not sent again");
                continue;
            }
            _context.Ui.Undoable(() => _resent.Remove(at));
            foreach (var command in Declare(at)) changes.Append(command);
        }
    }
}
