// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// What the runs of a window's tree read that its slot's declaration does not hold, as they had it:
/// the atoms (false), and whether the title and the app id as texts (empty).
/// </summary>
sealed record Unheld(IReadOnlyList<UiAtom> Atoms, bool Title, bool AppId);

/// <summary>
/// What the rebuilds of a slot's windows read that the slot's own tree never does: its declarations
/// hold it too.
/// </summary>
sealed class Learned
{
    readonly List<UiAtom> _atoms = [];

    public IReadOnlyCollection<UiAtom> Atoms => _atoms;

    public bool Title { get; private set; }

    public bool AppId { get; private set; }

    /// <summary>Learns <paramref name="read"/> too: whether any of it is new.</summary>
    public bool Add(Unheld read)
    {
        var atoms = read.Atoms.Except(_atoms).ToList();
        bool isNew = atoms.Count > 0 || (read.Title && !Title) || (read.AppId && !AppId);
        _atoms.AddRange(atoms);
        Title |= read.Title;
        AppId |= read.AppId;
        return isNew;
    }
}
