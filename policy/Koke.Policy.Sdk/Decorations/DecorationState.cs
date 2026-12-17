// SPDX-License-Identifier: MIT
using System.Text;

namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// The state of a window that a decoration's <c>Build</c> reads (ADR-031 decision 30): what
/// kokeWM knows of it and switches between on its own, without asking the policy. The SDK
/// records what <c>Build</c> reads and declares the tree of every combination of it, so that
/// kokeWM draws the right one at once (decision 31); a title or an app id read as text, or more
/// than kokeWM switches between, is rebuilt by the policy when it changes (decision 32). It is
/// read only while its <c>Build</c> runs, and has no size, scale or time: a tree depends on
/// nothing else.
/// </summary>
public sealed class DecorationState
{
    readonly Evaluation _evaluation;

    internal DecorationState(Evaluation evaluation)
    {
        _evaluation = evaluation;
    }

    /// <summary>The pointer is on the decoration (not on its client area).</summary>
    public bool Hovered => Read(UiStateAtom.Hovered);

    /// <summary>A button is held on the decoration.</summary>
    public bool Pressed => Read(UiStateAtom.Pressed);

    /// <summary>The window has the policy's focus.</summary>
    public bool Focused => Read(UiStateAtom.Focused);

    /// <summary>The window is maximized.</summary>
    public bool Maximized => Read(UiStateAtom.Maximized);

    /// <summary>The window is fullscreen (kokeWM draws no decoration then).</summary>
    public bool Fullscreen => Read(UiStateAtom.Fullscreen);

    /// <summary>The window is tiled at its left edge: a snap zone's result touches the output's, or the policy said so (<c>SetTiled</c>, stage 6).</summary>
    public bool SnappedLeft => Read(UiStateAtom.SnappedLeft);

    /// <summary>The window is tiled at its right edge: a snap zone's result touches the output's, or the policy said so (<c>SetTiled</c>, stage 6).</summary>
    public bool SnappedRight => Read(UiStateAtom.SnappedRight);

    /// <summary>The window is tiled at its top edge: a snap zone's result touches the output's, or the policy said so (<c>SetTiled</c>, stage 6).</summary>
    public bool SnappedTop => Read(UiStateAtom.SnappedTop);

    /// <summary>The window is tiled at its bottom edge: a snap zone's result touches the output's, or the policy said so (<c>SetTiled</c>, stage 6).</summary>
    public bool SnappedBottom => Read(UiStateAtom.SnappedBottom);

    /// <summary>The window is tiled at an edge (reads the edges until one is).</summary>
    public bool Snapped => SnappedLeft || SnappedRight || SnappedTop || SnappedBottom;

    /// <summary>The user moves the window.</summary>
    public bool Moving => Read(UiStateAtom.Moving);

    /// <summary>The user resizes the window.</summary>
    public bool Resizing => Read(UiStateAtom.Resizing);

    /// <summary>An activation of the window was not granted, and it has not had the focus since.</summary>
    public bool Urgent => Read(UiStateAtom.Urgent);

    /// <summary>The window is xwayland-satellite's.</summary>
    public bool Xwayland => Read(UiStateAtom.Xwayland);

    /// <summary>
    /// The window itself is shared: a screen cast of it, or a capture session of it (not of a
    /// monitor, not a cursor's alone), has lived a second, until three seconds after the last one
    /// ends. kokeWM switches it without telling the policy which window: it is never a rebuild
    /// input. Always false with a kokeWM whose contract is older than 5 (and then not read: the
    /// declaration does not depend on it).
    /// </summary>
    public bool Captured => Live()._evaluation.ReadStage5(UiStateAtom.Captured);

    /// <summary>
    /// Whether kokeWM has resolved the window's app icon. Always false below stage 5 of the contract.
    /// </summary>
    public bool HasIcon => Live()._evaluation.ReadStage5(UiStateAtom.HasIcon);

    /// <summary>Whether the window's title is <paramref name="text"/> (at most 256 bytes).</summary>
    public bool TitleIs(string text) => Read(UiMatchField.Title, UiMatchKind.Exact, text);

    /// <summary>Whether the window's title starts with <paramref name="text"/> (at most 256 bytes).</summary>
    public bool TitleStartsWith(string text) => Read(UiMatchField.Title, UiMatchKind.Prefix, text);

    /// <summary>Whether the window's title matches <paramref name="glob"/>: <c>*</c> any text, <c>?</c> one character (at most 256 bytes).</summary>
    public bool TitleLike(string glob) => Read(UiMatchField.Title, UiMatchKind.Glob, glob);

    /// <summary>Whether the window's app id is <paramref name="text"/> (at most 256 bytes).</summary>
    public bool AppIdIs(string text) => Read(UiMatchField.AppId, UiMatchKind.Exact, text);

    /// <summary>Whether the window's app id starts with <paramref name="text"/> (at most 256 bytes).</summary>
    public bool AppIdStartsWith(string text) => Read(UiMatchField.AppId, UiMatchKind.Prefix, text);

    /// <summary>Whether the window's app id matches <paramref name="glob"/> (at most 256 bytes).</summary>
    public bool AppIdLike(string glob) => Read(UiMatchField.AppId, UiMatchKind.Glob, glob);

    /// <summary>
    /// The window's title (cut to 512 bytes). A tree built from it is rebuilt by the policy each
    /// time it changes; a text node that shows it is <see cref="WindowTitle"/>, which kokeWM fills
    /// in without that.
    /// </summary>
    public string Title => Live()._evaluation.ReadText(UiMatchField.Title);

    /// <summary>The window's app id. A tree built from it is rebuilt by the policy each time it changes.</summary>
    public string AppId => Live()._evaluation.ReadText(UiMatchField.AppId);

    bool Read(UiStateAtom atom) => Live()._evaluation.Read(new UiAtom.State(atom));

    bool Read(UiMatchField field, UiMatchKind kind, string pattern)
    {
        ArgumentNullException.ThrowIfNull(pattern);
        if (Encoding.UTF8.GetByteCount(pattern) > Matching.MaxPattern)
            throw new ArgumentException($"a pattern is at most {Matching.MaxPattern} bytes", nameof(pattern));
        return Live()._evaluation.Read(new UiAtom.Matcher(field, kind, pattern));
    }

    DecorationState Live() => Evaluation.Current == _evaluation
        ? this
        : throw new InvalidOperationException("a decoration's state is read only while its Build (or Insets) runs, not later (in a callback, say)");
}

/// <summary>
/// The state of a node that a property's lambda reads (<see cref="Prop.Look{T}"/>): the SDK runs
/// the lambda for each and declares the node's hover and pressed overrides, which kokeWM applies
/// on its own.
/// </summary>
public sealed class NodeState
{
    readonly bool _hovered, _pressed;

    internal NodeState(bool hovered, bool pressed)
    {
        (_hovered, _pressed) = (hovered, pressed);
    }

    /// <summary>The pointer is on the node.</summary>
    public bool Hovered
    {
        get
        {
            ReadHovered = true;
            return _hovered;
        }
    }

    /// <summary>A button is held on the node.</summary>
    public bool Pressed
    {
        get
        {
            ReadPressed = true;
            return _pressed;
        }
    }

    internal bool ReadHovered { get; private set; }

    internal bool ReadPressed { get; private set; }
}

/// <summary>A decoration that cannot be declared as written: its message says why.</summary>
public sealed class DecorationException(string message) : Exception(message);

/// <summary>
/// One run of a decoration's <c>Build</c> or <c>Insets</c>: the atoms it reads, in the order it
/// first reads them, with the values it was given, the texts it reads, and the images and
/// bindables its tree uses. A run that is not <see cref="Current"/> reads nothing.
/// </summary>
sealed class Evaluation
{
    [ThreadStatic]
    static Evaluation? _current;

    // The value an atom has in this run: its combination's, or a rebuild input's; null for an
    // atom the run is not given (found for the first time), which is false.
    readonly Func<UiAtom, bool?> _given;
    readonly bool _insets;
    readonly string _title, _appId;
    readonly Dictionary<UiAtom, bool> _values = [];

    public Evaluation(Func<UiAtom, bool?> given, string title, string appId, bool insets, bool stage5)
    {
        (_given, _title, _appId, _insets, Stage5) = (given, title, appId, insets, stage5);
    }

    /// <summary>Whether this run has the stage 5 features of the contract.</summary>
    public bool Stage5 { get; }

    /// <summary>The run that is going on, on this thread.</summary>
    public static Evaluation? Current => _current;

    /// <summary>The atoms read, in the order first read.</summary>
    public List<UiAtom> Reads { get; } = [];

    /// <summary>The value each atom read had.</summary>
    public IReadOnlyDictionary<UiAtom, bool> Values => _values;

    public bool ReadTitle { get; private set; }

    public bool ReadAppId { get; private set; }

    /// <summary>The images the tree names, by key.</summary>
    public Dictionary<UiImageKey, UiImage> Images { get; } = [];

    /// <summary>The shaders the tree's fills name, by key (stage 4).</summary>
    public Dictionary<Shaders.ShaderKey, Shaders.Shader> Shaders { get; } = [];

    /// <summary>The bindables read.</summary>
    public HashSet<IBindable> Bindables { get; } = [];

    /// <summary><paramref name="run"/>'s result, with this run current while it runs.</summary>
    public T Run<T>(Func<T> run)
    {
        var outer = _current;
        _current = this;
        try
        {
            return run();
        }
        finally
        {
            _current = outer;
        }
    }

    public bool Read(UiAtom atom)
    {
        RefuseInInsets(atom);
        if (_values.TryGetValue(atom, out bool known)) return known;
        bool value = _given(atom) ?? false;
        Reads.Add(atom);
        _values[atom] = value;
        return value;
    }

    /// <summary>
    /// Reads a stage 5 atom when the session has it. Insets may never read it.
    /// </summary>
    public bool ReadStage5(UiStateAtom state)
    {
        var atom = new UiAtom.State(state);
        if (Stage5) return Read(atom);
        RefuseInInsets(atom);
        return false;
    }

    void RefuseInInsets(UiAtom atom)
    {
        if (_insets && !IsInsetsAtom(atom))
            throw new DecorationException($"a decoration's Insets reads only the window's maximized, fullscreen and snapped edges, not {Describe(atom)} (ADR-031 decision 33)");
    }

    public string ReadText(UiMatchField field)
    {
        if (_insets)
            throw new DecorationException($"a decoration's Insets reads only the window's maximized, fullscreen and snapped edges, not its {(field == UiMatchField.Title ? "title" : "app id")} (ADR-031 decision 33)");
        if (field == UiMatchField.Title)
        {
            ReadTitle = true;
            return _title;
        }
        ReadAppId = true;
        return _appId;
    }

    public void Uses(UiImage image) => Images.TryAdd(image.Key, image);

    public void Uses(Shaders.Shader shader) => Shaders.TryAdd(shader.Key, shader);

    public void Bound(IBindable bindable) => Bindables.Add(bindable);

    /// <summary>The atoms that the insets may read: the window-state atoms a configure carries.</summary>
    public static bool IsInsetsAtom(UiAtom atom) => atom is UiAtom.State
    {
        Value: UiStateAtom.Maximized or UiStateAtom.Fullscreen or UiStateAtom.SnappedLeft
            or UiStateAtom.SnappedRight or UiStateAtom.SnappedTop or UiStateAtom.SnappedBottom,
    };

    public static string Describe(UiAtom atom) => atom switch
    {
        UiAtom.State s => s.Value.ToString(),
        UiAtom.Matcher m => $"{m.Field} {m.Kind} \"{m.Pattern}\"",
        _ => atom.ToString(),
    };
}

/// <summary>How a matcher atom matches a window's title or app id (m6-plan 4.3a: the title cut to 512 bytes first).</summary>
static class Matching
{
    /// <summary>The longest pattern, in UTF-8 bytes.</summary>
    public const int MaxPattern = 256;

    /// <summary>The longest title kokeWM keeps, in UTF-8 bytes.</summary>
    public const int MaxTitle = 512;

    /// <summary><paramref name="text"/> cut at a character to at most <see cref="MaxTitle"/> bytes.</summary>
    public static string Cut(string text)
    {
        if (Encoding.UTF8.GetByteCount(text) <= MaxTitle) return text;
        int bytes = 0;
        var cut = new StringBuilder();
        foreach (var rune in text.EnumerateRunes())
        {
            bytes += rune.Utf8SequenceLength;
            if (bytes > MaxTitle) break;
            cut.Append(rune.ToString());
        }
        return cut.ToString();
    }

    public static bool Holds(UiAtom.Matcher matcher, string title, string appId)
    {
        string text = matcher.Field == UiMatchField.Title ? Cut(title) : appId;
        return matcher.Kind switch
        {
            UiMatchKind.Exact => text == matcher.Pattern,
            UiMatchKind.Prefix => text.StartsWith(matcher.Pattern, StringComparison.Ordinal),
            _ => Glob(matcher.Pattern, text),
        };
    }

    // `*` matches any run of characters (Unicode scalar values), `?` one: two pointers, the
    // last star's place to go back to.
    static bool Glob(string pattern, string text)
    {
        var p = pattern.EnumerateRunes().ToArray();
        var t = text.EnumerateRunes().ToArray();
        int pi = 0, ti = 0, star = -1, mark = 0;
        while (ti < t.Length)
        {
            if (pi < p.Length && (p[pi].Value == '?' || p[pi] == t[ti]))
            {
                pi++;
                ti++;
            }
            else if (pi < p.Length && p[pi].Value == '*')
            {
                star = pi++;
                mark = ti;
            }
            else if (star >= 0)
            {
                pi = star + 1;
                ti = ++mark;
            }
            else
            {
                return false;
            }
        }
        while (pi < p.Length && p[pi].Value == '*') pi++;
        return pi == p.Length;
    }
}
