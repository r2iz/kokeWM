// SPDX-License-Identifier: MIT
using System.Text;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Policy.Sdk;

/// <summary>
/// A cursor of the policy's, which kokeWM draws (stage 3; m6-plan 4.8): an image or a small tree
/// of the decorations' nodes, its hotspot, where it applies (<see cref="Scope"/>), whether it is
/// drawn instead of the plain cursor or behind it (<see cref="Form"/>), its brightness on an
/// HDR output, and whether its tree plays its motion against the pointer and the buttons
/// (<see cref="Live"/>, stage 5). The policy declares its cursors with
/// <see cref="PolicyBuilder.Cursors"/>. What kokeWM would refuse or clamp is refused here, when
/// it is made (what depends on its form or its liveness, when the policy declares it).
/// </summary>
/// <example>
/// <code>
/// new Cursor(crosshair, new Point(8, 8)) { Scope = new CursorScope.Windows(new WindowMatch { AppId = "foot" }) }
/// new Cursor(new Box { Width = 24, Height = 24, CornerRadius = 12, BorderWidth = 2, BorderColour = ring }, new Point(12, 12))
/// {
///     Form = CursorForm.Decorate,
/// }
/// new Cursor(new Box { Width = 24, Height = 24, CornerRadius = 12, BorderWidth = 2, BorderColour = ring, Scale = Prop.Look(n => n.Pressed ? 0.85f : 1f) }, new Point(12, 12))
/// {
///     Form = CursorForm.Decorate,
///     Live = new CursorLive { Buttons = CursorButtons.Left | CursorButtons.Right },
/// }
/// </code>
/// </example>
public sealed class Cursor
{
    /// <summary>The farthest a hotspot is from the look's origin, in logical pixels (kokeWM clamps it there).</summary>
    public const double MaxHotspot = 256;

    /// <summary>The highest brightness kokeWM takes (it clamps the rest there).</summary>
    public const double MaxBrightness = 8;

    /// <summary>
    /// A cursor that shows <paramref name="image"/>, whose <paramref name="hotspot"/> is where the
    /// pointer is, in the image's logical pixels; the SDK sends the image with its declaration.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">The hotspot is not finite, or past <see cref="MaxHotspot"/>.</exception>
    public Cursor(UiImage image, Point hotspot)
    {
        ArgumentNullException.ThrowIfNull(image);
        Hotspot = Within(hotspot);
        Look = new CursorLook.Image(image.Key);
        Images = [image];
    }

    /// <summary>
    /// A cursor that shows <paramref name="tree"/> (nodes of the decorations', at most 64), whose
    /// <paramref name="hotspot"/> is where the pointer is, in the tree's logical pixels; the SDK
    /// sends the images it shows with its declaration. The tree reads no window's state (there is
    /// no window), no bindable (it is declared once) and no window's title or app id; it has no
    /// role, no resize edges, no click callback, no client area and no backdrop; kokeWM draws it
    /// once a scale, and its hover and pressed looks do not change it, unless it is
    /// <see cref="Live"/> (stage 5).
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">The hotspot is not finite, or past <see cref="MaxHotspot"/>.</exception>
    /// <remarks>
    /// kokeWM draws a tree's solid and image fills, its borders (of a width and a color that is
    /// not transparent) and its images, not its texts, icons, shadows or gradients: a tree that replaces the plain cursor (<see cref="CursorForm.Replace"/>)
    /// needs one of the paints it draws, else <see cref="PolicyBuilder.Cursors"/> refuses it.
    /// </remarks>
    /// <exception cref="DecorationException">The tree is not one kokeWM takes as a cursor's: the message says why.</exception>
    public Cursor(Node tree, Point hotspot)
    {
        ArgumentNullException.ThrowIfNull(tree);
        Hotspot = Within(hotspot);
        var (root, images) = CursorTree.Resolve(tree);
        Look = new CursorLook.Tree(root);
        Images = images;
    }

    /// <summary>Where the pointer is, in the look's logical pixels (for <see cref="CursorForm.Decorate"/>, from the plain cursor's hotspot).</summary>
    public Point Hotspot { get; }

    /// <summary>Where it applies: everywhere by default (<see cref="CursorScope.Windows"/> for some windows, <see cref="CursorScope.Hover"/> for a node of a decoration).</summary>
    /// <exception cref="ArgumentException">Windows of an app id longer than 256 bytes (a role other than Normal and Dialog is refused as the <see cref="WindowMatch"/> is made).</exception>
    public CursorScope Scope
    {
        get;
        init
        {
            ArgumentNullException.ThrowIfNull(value);
            if (value is CursorScope.Windows { Match: var match })
            {
                ArgumentNullException.ThrowIfNull(match);
                if (Encoding.UTF8.GetByteCount(match.AppId) > MaxAppId)
                    throw new ArgumentException($"a cursor's windows have an app id of at most {MaxAppId} bytes", nameof(value));
                // Its roles are Normal and Dialog alone: the match refuses another as it is made.
            }
            field = value;
        }
    } = new CursorScope.Everywhere();

    /// <summary>Instead of the plain cursor by default; <see cref="CursorForm.Decorate"/>: behind and around it.</summary>
    /// <exception cref="ArgumentOutOfRangeException">Not a form of the contract.</exception>
    public CursorForm Form
    {
        get;
        init => field = value is CursorForm.Replace or CursorForm.Decorate
            ? value
            : throw new ArgumentOutOfRangeException(nameof(value), value, "a cursor's form is Replace or Decorate");
    } = CursorForm.Replace;

    /// <summary>
    /// Whether its tree plays its motion (stage 5; null by default: drawn at rest): while one of
    /// the live cursor's buttons is held anywhere, its pressed styles show and its press tracks
    /// play, and its pointer and press drive its bindings in global logical pixels
    /// (<see cref="CursorLive"/>). A live tree has no hover style, no hover or focus track, no
    /// binding of a window's drag or resize nor of the pointer's X, Y or length, and no pressed
    /// style that changes its root's width or height; its angle drives its rotation alone, through
    /// maps of slope 1 or -1. kokeWM of an earlier stage gets it at rest (the host's gate).
    /// </summary>
    /// <exception cref="InvalidOperationException">Its look is an image (kokeWM plays a tree alone).</exception>
    /// <exception cref="DecorationException">Its tree is not one kokeWM takes as a live cursor's: the message says why, in kokeWM's words.</exception>
    public CursorLive? Live
    {
        get;
        init
        {
            if (value is not null)
            {
                if (Look is not CursorLook.Tree { Root: var root })
                    throw new InvalidOperationException("a live cursor of an image look: kokeWM plays a tree's motion alone");
                CursorTree.Check(root, live: true);
            }
            field = value;
        }
    }

    /// <summary>A factor on its (SDR) colors on an HDR output: above 0, at most <see cref="MaxBrightness"/>; 1 by default.</summary>
    /// <exception cref="ArgumentOutOfRangeException">Not finite, not above 0, or past <see cref="MaxBrightness"/>.</exception>
    public double Brightness
    {
        get;
        init => field = double.IsFinite(value) && value > 0 && value <= MaxBrightness
            ? value
            : throw new ArgumentOutOfRangeException(nameof(value), value, $"a cursor's brightness is above 0 and at most {MaxBrightness}");
    } = 1;

    /// <summary>What it looks like, as the contract has it.</summary>
    internal CursorLook Look { get; }

    /// <summary>The images its look shows, which the SDK sends before its declaration.</summary>
    internal IReadOnlyList<UiImage> Images { get; }

    /// <summary>It as the contract declares it.</summary>
    internal CursorDecl Declaration => new(Look, Hotspot, Scope, Form) { Brightness = Brightness, Live = Live };

    /// <summary>
    /// Refuses what kokeWM would leave out of the declaration once its form and its liveness are
    /// known (they are set after the look): a replacing cursor whose tree kokeWM draws nothing of
    /// (its texts, icons, shadows or gradients alone) would hide the plain cursor and show
    /// nothing; a tree at rest reads no angle (a live tree's alone).
    /// </summary>
    /// <exception cref="DecorationException">It replaces the plain cursor with a tree kokeWM draws nothing of, or its tree at rest reads an angle.</exception>
    internal void ValidateForDeclaration()
    {
        if (Live is null && Look is CursorLook.Tree { Root: var still }) CursorTree.Check(still, live: false);
        if (Form == CursorForm.Replace && Look is CursorLook.Tree { Root: var root } && !CursorTree.Draws(root))
            throw new DecorationException(
                "a replacing cursor's tree draws nothing kokeWM draws (it draws solid and image fills, borders and images, not texts, icons, shadows or gradients): it would hide the plain cursor and show nothing");
    }

    // The longest app id of a cursor's windows, in UTF-8 bytes (kokeWM's, a tag's).
    const int MaxAppId = 256;

    static Point Within(Point hotspot)
    {
        foreach (double at in (ReadOnlySpan<double>)[hotspot.X, hotspot.Y])
        {
            if (!double.IsFinite(at) || Math.Abs(at) > MaxHotspot)
                throw new ArgumentOutOfRangeException(nameof(hotspot), hotspot, $"a cursor's hotspot is finite and at most {MaxHotspot} from the look's origin");
        }
        return hotspot;
    }
}
