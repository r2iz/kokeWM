// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using static Koke.Policy.Tests.Decorated;

namespace Koke.Policy.Tests;

/// <summary>
/// The SDK's cursor API (m6-plan C5, 4.8; the contract's DeclareCursor): what a cursor declares,
/// the trees and numbers it refuses as kokeWM would (or would clamp), the builder's list, the
/// opening's images sent once a connection, and an image kokeWM did not hold sent again with its
/// cursors once.
/// </summary>
public class CursorTests
{
    static readonly UiColor Ring = Colour.FromHex("#3366FFFF");

    static World Empty => new() { Serial = 1 };

    static IPolicy Built(PolicyContext context, params Cursor[] cursors) => new PolicyBuilder(context).Cursors(cursors).Build();

    static Command.DeclareCursor Declared(uint id, CursorDecl cursor) => new(new CursorId(id), cursor);

    [Fact]
    public void AnImageCursorDeclaresItsImageFirstWithTheDefaults()
    {
        var image = Image(9);
        var opening = Built(Stage3(), new Cursor(image, new Point(1, 1))).Connected(Empty);
        Assert.Equal(
            [
                new Command.DeclareImage(image),
                Declared(1, new CursorDecl(new CursorLook.Image(image.Key), new Point(1, 1), new CursorScope.Everywhere(), CursorForm.Replace) { Brightness = 1 }),
            ],
            opening);
    }

    [Fact]
    public void CursorsAreNumberedInTheirOrderAndANewGenerationSendsNoImageAgain()
    {
        var image = Image(9);
        var session = new UiSession();
        var foot = new CursorScope.Windows(new WindowMatch { AppId = "foot" });
        var hover = new CursorScope.Hover(new UiSlotId(1), new UiNodeId(7));
        Cursor[] cursors =
        [
            new(image, new Point(0, 0)) { Scope = foot },
            new(image, new Point(-4, 2.5)) { Scope = hover, Form = CursorForm.Decorate, Brightness = 2.5 },
        ];
        var first = Built(Stage3(session), cursors).Connected(Empty);
        Assert.Equal(
            [
                new Command.DeclareImage(image),
                Declared(1, new CursorDecl(new CursorLook.Image(image.Key), new Point(0, 0), foot, CursorForm.Replace) { Brightness = 1 }),
                Declared(2, new CursorDecl(new CursorLook.Image(image.Key), new Point(-4, 2.5), hover, CursorForm.Decorate) { Brightness = 2.5 }),
            ],
            first);
        // A hot reload's generation on the same connection: its reset forgot the cursors, not the image.
        Assert.Equal(first.Skip(1), Built(Stage3(session), cursors).Connected(Empty));
    }

    [Fact]
    public void ATreeCursorIsItsNodesAsADecorationDeclaresThem()
    {
        var dot = Image(5);
        var cursor = new Cursor(
            new Box
            {
                Width = 24,
                Height = 24,
                CornerRadius = 12,
                BorderWidth = 2,
                BorderColour = Ring,
                Children = [new Icon(UiIcon.Close) { Key = "x" }, new Sprite(dot) { Width = 2, Height = 2 }],
            },
            new Point(12, 12)) { Form = CursorForm.Decorate };
        var opening = Built(Stage3(), cursor).Connected(Empty);
        Assert.Equal(new Command.DeclareImage(dot), opening[0]);
        var declared = Assert.IsType<Command.DeclareCursor>(Assert.Single(opening.Skip(1)));
        var tree = Assert.IsType<CursorLook.Tree>(declared.Cursor!.Look).Root;
        Assert.Equal(12f, tree.Style!.CornerRadius);
        Assert.Equal([new UiContent.Icon(UiIcon.Close), new UiContent.Image(dot.Key)], tree.Children.Select(c => c.Content));
        var ids = Nodes(tree).Select(n => n.Id.Value).ToList();
        Assert.Equal(3, ids.Distinct().Count());
        Assert.DoesNotContain(0u, ids);
        Assert.All(Nodes(tree), n => Assert.True(n.Present is null && n.Cases.Count == 0 && n.Role is null));
        // The same tree is the same declaration (the ids are its structure's).
        Assert.Equal(declared, Built(Stage3(), cursor).Connected(Empty)[^1]);
    }

    sealed class Focus : Component
    {
        protected override Node Build(DecorationState state) => new Box { Background = state.Focused ? Ring : Colour.White };
    }

    sealed class Titled : Component
    {
        protected override Node Build(DecorationState state) => new Text(state.Title);
    }

    sealed class Sized : Component
    {
        readonly Bindable<float> _width = new(4);

        protected override Node Build(DecorationState state) => new Box { Width = _width.Value };
    }

    public static TheoryData<string, Func<Node>> RefusedTrees() => new()
    {
        { "a client area", () => new Box { Children = [new ClientArea()] } },
        { "a role", () => new IconButton(UiRole.Close, UiIcon.Close) },
        { "resize edges", () => new Box { Edges = new ResizeEdges(true, false, false, false) } },
        { "a click", () => new Box { Clicked = (_, _) => { } } },
        { "a backdrop", () => new Box { Backdrop = new UiBackdrop { BlurRadius = 8 } } },
        { "the window's title", () => new Box { Children = [new WindowTitle()] } },
        { "the window's app id", () => new WindowAppId() },
        { "65 nodes", () => new Box { Children = [.. Enumerable.Range(0, 64).Select(i => new Box { Key = $"{i}" })] } },
        { "a window's state", () => new Focus() },
        { "the title's text", () => new Titled() },
        { "a bindable", () => new Sized() },
    };

    [Theory]
    [MemberData(nameof(RefusedTrees))]
    public void ATreeKokeWmWouldRefuseIsRefusedWhenTheCursorIsMade(string what, Func<Node> tree)
    {
        var e = Assert.Throws<DecorationException>(() => new Cursor(tree(), new Point(0, 0)));
        Assert.False(string.IsNullOrWhiteSpace(e.Message), what);
    }

    sealed class ReadsHasIcon : Component
    {
        protected override Node Build(DecorationState state) => new Box { Width = state.HasIcon ? 16 : 8 };
    }

    [Fact]
    public void CursorsRejectTheWindowIconAndItsState()
    {
        var root = new Box { Background = Colour.White, Children = [new WindowIcon { Present = false }] };
        Assert.Contains("window's app icon", Assert.Throws<DecorationException>(() => new Cursor(root, new Point(0, 0))).Message);
        Assert.Contains("HasIcon", Assert.Throws<DecorationException>(() => new Cursor(new ReadsHasIcon(), new Point(0, 0))).Message);
    }

    /// <summary>
    /// cp-m6-4-review I2-3: a replacing cursor whose tree has no paint kokeWM draws (an icon, a
    /// text, a shadow or a gradient alone: it draws a tree's solid fills, borders and images)
    /// is refused when the policy declares it, as kokeWM would leave it out (it would hide the
    /// plain cursor and show nothing); the same tree decorating the plain cursor is taken, and
    /// so is a replacing tree of a transparent fill (a paint, whatever its color).
    /// </summary>
    [Fact]
    public void AReplacingTreeKokeWmDrawsNothingOfIsRefusedByTheBuilder()
    {
        Node IconAlone() => new Box { Width = 16, Height = 16, Children = [new Icon(UiIcon.Close)] };
        var replacing = new Cursor(IconAlone(), new Point(0, 0));
        var e = Assert.Throws<DecorationException>(() => new PolicyBuilder(Stage3()).Cursors(replacing));
        Assert.Contains("draws nothing", e.Message);
        var decorating = new Cursor(IconAlone(), new Point(0, 0)) { Form = CursorForm.Decorate };
        Assert.Single(Built(Stage3(), decorating).Connected(Empty).OfType<Command.DeclareCursor>());
        var clear = new Cursor(new Box { Width = 16, Height = 16, Background = Colour.FromHex("#00000000") }, new Point(0, 0));
        Assert.Single(Built(Stage3(), clear).Connected(Empty).OfType<Command.DeclareCursor>());
    }

    /// <summary>
    /// cp-m6-4-review I2-3 (the verifier of WS): kokeWM draws a border of a width and a color
    /// that is not transparent (koke-ui's scene), so a replacing tree whose only paint is a
    /// border without a color, or of a transparent one, draws nothing and is refused as an icon
    /// alone is; with a color it is taken.
    /// </summary>
    [Fact]
    public void AReplacingTreeOfABorderWithoutAColorIsRefusedByTheBuilder()
    {
        Cursor Bordered(UiColor? colour) => new(
            colour is { } c
                ? new Box { Width = 16, Height = 16, BorderWidth = 2, BorderColour = c }
                : new Box { Width = 16, Height = 16, BorderWidth = 2 },
            new Point(0, 0));
        foreach (var colour in new UiColor?[] { null, Colour.FromHex("#3366FF00") })
        {
            var e = Assert.Throws<DecorationException>(() => new PolicyBuilder(Stage3()).Cursors(Bordered(colour)));
            Assert.Contains("draws nothing", e.Message);
        }
        Assert.Single(Built(Stage3(), Bordered(Ring)).Connected(Empty).OfType<Command.DeclareCursor>());
    }

    [Fact]
    public void SixtyFourNodesAreACursorsTree()
    {
        // A paint kokeWM draws: a replacing tree of none is refused (I2-3).
        var tree = new Box { Background = Ring, Children = [.. Enumerable.Range(0, 63).Select(i => new Box { Key = $"{i}" })] };
        var declared = Assert.IsType<Command.DeclareCursor>(Assert.Single(Built(Stage3(), new Cursor(tree, new Point(0, 0))).Connected(Empty)));
        Assert.Equal(64, Nodes(Assert.IsType<CursorLook.Tree>(declared.Cursor!.Look).Root).Count());
    }

    [Theory]
    [InlineData(double.NaN, 0)]
    [InlineData(0, double.PositiveInfinity)]
    [InlineData(double.NegativeInfinity, 0)]
    [InlineData(256.5, 0)]
    [InlineData(0, -257)]
    public void AHotspotKokeWmWouldRefuseOrClampIsRefused(double x, double y)
    {
        Assert.Throws<ArgumentOutOfRangeException>(() => new Cursor(Image(1), new Point(x, y)));
        Assert.Throws<ArgumentOutOfRangeException>(() => new Cursor(new Box(), new Point(x, y)));
    }

    [Theory]
    [InlineData(double.NaN)]
    [InlineData(double.PositiveInfinity)]
    [InlineData(0)]
    [InlineData(-1)]
    [InlineData(8.001)]
    public void ABrightnessKokeWmWouldRefuseOrReadOtherwiseIsRefused(double brightness)
    {
        Assert.Throws<ArgumentOutOfRangeException>(() => new Cursor(Image(1), new Point(0, 0)) { Brightness = brightness });
    }

    [Fact]
    public void TheEndsOfTheRangesAreTaken()
    {
        var cursor = new Cursor(Image(1), new Point(-256, 256))
        {
            Brightness = 8,
            Scope = new CursorScope.Windows(new WindowMatch { AppId = new string('a', 256) }),
        };
        Assert.Equal(8, cursor.Brightness);
        Assert.Equal(new Point(-256, 256), cursor.Hotspot);
    }

    [Fact]
    public void AFormOrAScopeKokeWmWouldRefuseIsRefused()
    {
        Assert.Throws<ArgumentOutOfRangeException>(() => new Cursor(Image(1), new Point(0, 0)) { Form = 0 });
        Assert.Throws<ArgumentOutOfRangeException>(() => new Cursor(Image(1), new Point(0, 0)) { Form = (CursorForm)3 });
        // 129 two-byte characters: 258 bytes.
        string tooLong = new('é', 129);
        Assert.True(Encoding.UTF8.GetByteCount(tooLong) > 256);
        Assert.Throws<ArgumentException>(() => new Cursor(Image(1), new Point(0, 0)) { Scope = new CursorScope.Windows(new WindowMatch { AppId = tooLong }) });
        Assert.Throws<ArgumentNullException>(() => new Cursor(Image(1), new Point(0, 0)) { Scope = null! });
        Assert.Throws<ArgumentNullException>(() => new Cursor((UiImage)null!, new Point(0, 0)));
        Assert.Throws<ArgumentNullException>(() => new Cursor((Node)null!, new Point(0, 0)));
    }

    [Fact]
    public void TheBuilderTakesOneToSixtyFourCursorsOnce()
    {
        var one = new Cursor(Image(1), new Point(0, 0));
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage3()).Cursors());
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage3()).Cursors([.. Enumerable.Repeat(one, 65)]));
        Assert.Throws<ArgumentNullException>(() => new PolicyBuilder(Stage3()).Cursors(one, null!));
        Assert.Throws<InvalidOperationException>(() => new PolicyBuilder(Stage3()).Cursors(one).Cursors(one));
        var opening = Built(Stage3(), [.. Enumerable.Repeat(one, 64)]).Connected(Empty);
        Assert.Equal(Enumerable.Range(1, 64).Select(i => (uint)i), opening.OfType<Command.DeclareCursor>().Select(d => d.Id.Value));
    }

    [Fact]
    public void BeforeStage3NoCursorIsDeclaredAndTheLogSaysSoOnce()
    {
        var log = new StringWriter();
        var context = new PolicyContext { ProtocolVersion = 2, Log = log };
        var opening = Built(context, new Cursor(Image(1), new Point(0, 0))).Connected(Empty);
        Assert.DoesNotContain(opening, c => c is Command.DeclareCursor or Command.DeclareImage);
        var lines = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        Assert.Contains("stage 3", Assert.Single(lines));
    }

    static Event.DeclarationsRefused Refused(DeclarationRefusal reason, UiImageKey? image = null, uint index = 1) =>
        new([new RefusedDeclaration(DeclarationKind.Cursor, index, "refused") { Reason = reason, Image = image }]);

    [Fact]
    public void ACursorWhoseImageKokeWmDidNotHoldIsSentAgainWithItOnce()
    {
        var (lost, kept) = (Image(1), Image(2));
        var log = new StringWriter();
        var context = new PolicyContext { ProtocolVersion = 3, Log = log };
        var policy = Built(context, new Cursor(lost, new Point(0, 0)), new Cursor(kept, new Point(0, 0)), new Cursor(lost, new Point(1, 1)) { Form = CursorForm.Decorate });
        var opening = policy.Connected(Empty);
        var again = policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, lost.Key));
        Assert.Equal([new Command.DeclareImage(lost), opening[1], opening[4]], again);
        // Not held again: not sent again, and the log says so.
        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, lost.Key)));
        Assert.Contains("not sent again", log.ToString());
        // A refusal of another kind, or for a key no cursor shows, sends nothing.
        Assert.Empty(policy.Notify(Empty, new Event.DeclarationsRefused([new RefusedDeclaration(DeclarationKind.Ui, 0, "ui") { Reason = DeclarationRefusal.UnknownImage, Image = kept.Key }])));
        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, Image(3).Key)));
    }

    [Fact]
    public void TwoRefusalsOfOneImageSendItAndItsCursorsAgainOnce()
    {
        var image = Image(1);
        var log = new StringWriter();
        var session = new UiSession();
        Cursor[] cursors = [new(image, new Point(0, 0)), new(image, new Point(1, 1))];
        var policy = Built(new PolicyContext { ProtocolVersion = 3, Log = log, Ui = session }, cursors);
        var opening = policy.Connected(Empty);
        // kokeWM refuses each cursor that shows the image it does not hold.
        var both = new Event.DeclarationsRefused(
        [
            new RefusedDeclaration(DeclarationKind.Cursor, 1, "unknown image") { Reason = DeclarationRefusal.UnknownImage, Image = image.Key },
            new RefusedDeclaration(DeclarationKind.Cursor, 2, "unknown image") { Reason = DeclarationRefusal.UnknownImage, Image = image.Key },
        ]);
        Assert.Equal([new Command.DeclareImage(image), opening[1], opening[2]], policy.Notify(Empty, both));
        Assert.DoesNotContain("not sent again", log.ToString());
        // The image went with them: a new generation does not send it again.
        Assert.DoesNotContain(Built(Stage3(session), cursors).Connected(Empty), c => c is Command.DeclareImage);
    }

    [Fact]
    public void RefusalsOfTwoImagesSendBothBeforeATreeThatShowsThem()
    {
        var (a, b) = (Image(1), Image(2));
        var log = new StringWriter();
        var tree = new Box { Children = [new Sprite(a) { Width = 2, Height = 2 }, new Sprite(b) { Width = 2, Height = 2 }] };
        var policy = Built(new PolicyContext { ProtocolVersion = 3, Log = log }, new Cursor(a, new Point(0, 0)), new Cursor(b, new Point(0, 0)), new Cursor(tree, new Point(0, 0)));
        var opening = policy.Connected(Empty).OfType<Command.DeclareCursor>().ToList();
        var refused = new Event.DeclarationsRefused(
        [
            new RefusedDeclaration(DeclarationKind.Cursor, 1, "unknown image") { Reason = DeclarationRefusal.UnknownImage, Image = a.Key },
            new RefusedDeclaration(DeclarationKind.Cursor, 3, "unknown image") { Reason = DeclarationRefusal.UnknownImage, Image = b.Key },
            new RefusedDeclaration(DeclarationKind.Cursor, 5, "unknown image") { Reason = DeclarationRefusal.UnknownImage, Image = a.Key },
        ]);
        Assert.Equal([new Command.DeclareImage(a), opening[0], new Command.DeclareImage(b), opening[1], opening[2]], policy.Notify(Empty, refused));
        Assert.DoesNotContain("not sent again", log.ToString());
    }

    [Fact]
    public void ARoleKokeWmWouldNotReadIsRefusedWhenTheCursorIsMade()
    {
        // kokeWM cannot read a match of role 0 or of no role it knows: the whole message of the
        // opening (its reset, bindings, decorations and cursors) would go unread.
        foreach (var role in new[] { WindowRole.Unspecified, (WindowRole)3 })
        {
            Assert.Throws<ArgumentException>(() => new Cursor(Image(1), new Point(0, 0))
            {
                Scope = new CursorScope.Windows(new WindowMatch { AppId = "foot", Roles = [WindowRole.Normal, role] }),
            });
        }
        var dialogs = new Cursor(Image(1), new Point(0, 0)) { Scope = new CursorScope.Windows(new WindowMatch { Roles = [WindowRole.Normal, WindowRole.Dialog] }) };
        Assert.IsType<CursorScope.Windows>(dialogs.Scope);
    }

    [Fact]
    public void AGenerationOpenedAgainSendsACursorAgainOnceMore()
    {
        // A failed trial goes back to the generation before, as it is: its opening is a new
        // declaration of its cursors, each of which may be sent again once.
        var image = Image(1);
        var log = new StringWriter();
        var policy = Built(new PolicyContext { ProtocolVersion = 3, Log = log }, new Cursor(image, new Point(0, 0)));
        var opening = policy.Connected(Empty);
        Assert.Equal(2, policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, image.Key)).Count);
        Assert.Equal(opening.Skip(1), policy.Connected(Empty));
        Assert.Equal([new Command.DeclareImage(image), opening[1]], policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, image.Key)));
        Assert.DoesNotContain("not sent again", log.ToString());
    }

    [Fact]
    public void ATreeRefusedForOneImageIsSentAgainWithAllItsImages()
    {
        // kokeWM names the first image of a cursor it does not hold; one evicted without the
        // policy hearing of it (a generation with no UI heard the eviction) may follow it.
        var (a, b) = (Image(1), Image(2));
        var tree = new Box { Children = [new Sprite(a) { Width = 2, Height = 2 }, new Sprite(b) { Width = 2, Height = 2 }] };
        var policy = Built(Stage3(), new Cursor(tree, new Point(0, 0)));
        var opening = policy.Connected(Empty);
        var again = policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, a.Key));
        Assert.Equal([new Command.DeclareImage(a), new Command.DeclareImage(b), opening[^1]], again);
    }

    [Fact]
    public void AnInvalidCursorIsLoggedAndNotSentAgain()
    {
        var log = new StringWriter();
        var policy = Built(new PolicyContext { ProtocolVersion = 3, Log = log }, new Cursor(Image(1), new Point(0, 0)));
        policy.Connected(Empty);
        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.Invalid, index: 3)));
        Assert.Contains("refused", log.ToString());
    }

    [Fact]
    public void AnImageKokeWmEvictedIsSentBeforeItsNextDeclaration()
    {
        var image = Image(1);
        var session = new UiSession();
        Cursor[] cursors = [new(image, new Point(0, 0))];
        var first = Built(Stage3(session), cursors);
        Assert.IsType<Command.DeclareImage>(first.Connected(Empty)[0]);
        Assert.Empty(first.Notify(Empty, new Event.ImagesEvicted([image.Key])));
        Assert.Equal(new Command.DeclareImage(image), Built(Stage3(session), cursors).Connected(Empty)[0]);
    }

    [Fact]
    public void AResendTheHostDidNotSendIsMadeAgain()
    {
        var image = Image(1);
        var session = new UiSession();
        var policy = Built(Stage3(session), new Cursor(image, new Point(0, 0)));
        session.BeginEmission();
        policy.Connected(Empty);
        session.Commit();
        // The call that resends it is not sent (past the frame, say): the next call resends it again.
        session.BeginEmission();
        Assert.Equal(2, policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, image.Key)).Count);
        session.BeginEmission();
        Assert.Equal(2, policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, image.Key)).Count);
        session.Commit();
        Assert.Empty(policy.Notify(Empty, Refused(DeclarationRefusal.UnknownImage, image.Key)));
    }
}
