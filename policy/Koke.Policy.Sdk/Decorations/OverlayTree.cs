// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// An overlay's tree as kokeWM takes one (stage 8; koke-policy's <c>ui::check::overlay_tree</c> and
/// <c>overlay::check</c>): a <see cref="WindowlessTree"/> of at most 64 nodes and of a size in
/// logical pixels, with nothing that reads an input (a role, resize edges, a hover or pressed look,
/// an interaction, transforms other than those of its appearing), a window or what lies under it.
/// </summary>
static class OverlayTree
{
    /// <summary>The most nodes kokeWM takes in an overlay's tree.</summary>
    public const int MaxNodes = 64;

    /// <summary>An overlay's largest side, in logical pixels.</summary>
    public const float MaxSide = 640;

    /// <summary>The tree <paramref name="root"/> declares as an overlay's, and the images it shows.</summary>
    /// <exception cref="DecorationException">kokeWM does not take it as an overlay's: the message says why.</exception>
    public static (UiNode Root, IReadOnlyList<UiImage> Images) Resolve(Node root)
    {
        var (tree, images) = WindowlessTree.Resolve(root, "Overlay", "an overlay's tree", MaxNodes);
        foreach (var node in WindowlessTree.Nodes(tree))
        {
            if (Foreign(node) is { } what) throw new DecorationException($"an overlay's tree has no {what}");
        }
        if (!Sized(tree.Style?.Width) || !Sized(tree.Style?.Height))
            throw new DecorationException($"an overlay's root has a Width and a Height, each 1 to {MaxSide} logical pixels");
        return (tree, images);
    }

    static bool Sized(UiLength? side) => side is UiLength.Px { Value: >= 1 and <= MaxSide };

    // What `node` has that kokeWM refuses in an overlay's tree (in koke-policy's order); null: none.
    static string? Foreign(UiNode node) => node switch
    {
        { Role: not null } or { Edges: not null } => "role, click callback or resize edges",
        { Hover: not null } or { Pressed: not null } => "hover or pressed look",
        { Bindings.Count: > 0 } => "interaction (the pointer never reaches it)",
        _ when node.Motion?.Tracks.Any(t => t.Trigger is not UiTrigger.Appear) == true => "transforms but OnAppear's",
        { Style.Backdrop: not null } => "backdrop",
        { Style.Fill: UiFill.Shader } => "shader fill",
        { Content: UiContent.ClientArea } => "client area",
        { Content: UiContent.WindowAppIcon } => "window's app icon",
        { Content: UiContent.Text { Value: UiText.WindowTitle or UiText.WindowAppId } } => "window's title or app id",
        _ => null,
    };
}
