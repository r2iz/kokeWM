// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>The fields of <see cref="UiStyle"/>, each a place of a style's array (null: unspecified).</summary>
enum StyleField
{
    Direction,
    AlignItems,
    JustifyContent,
    Gap,
    Padding,
    Margin,
    Width,
    Height,
    MinWidth,
    MinHeight,
    MaxWidth,
    MaxHeight,
    Grow,
    Shrink,
    BorderWidth,
    BorderColor,
    CornerRadius,
    Opacity,
    FontFamily,
    FontSize,
    FontWeight,
    Color,
    TextAlign,
    Overflow,
    Offset,
    Scale,
    Rotation,
    Origin,
    Fill,
    Backdrop,
    Shadows,
    Blend,
    TextShadows,
}

/// <summary>A style as an array of its fields, which the merge of the combinations compares field by field.</summary>
static class StyleFields
{
    public const int Count = (int)StyleField.TextShadows + 1;

    public static object?[] Empty() => new object?[Count];

    public static bool IsEmpty(object?[] fields) => Array.TrueForAll(fields, f => f is null);

    public static bool Same(object?[] a, object?[] b)
    {
        for (int i = 0; i < Count; i++)
        {
            if (!Equals(a[i], b[i])) return false;
        }
        return true;
    }

    public static int Hash(object?[] fields)
    {
        var hash = new HashCode();
        foreach (var field in fields) hash.Add(field);
        return hash.ToHashCode();
    }

    /// <summary>The style of <paramref name="f"/>; null when no field is specified.</summary>
    public static UiStyle? Style(object?[] f) => IsEmpty(f) ? null : new UiStyle
    {
        Direction = (UiDirection?)f[(int)StyleField.Direction],
        AlignItems = (UiAlign?)f[(int)StyleField.AlignItems],
        JustifyContent = (UiJustify?)f[(int)StyleField.JustifyContent],
        Gap = (float?)f[(int)StyleField.Gap],
        Padding = (UiEdges?)f[(int)StyleField.Padding],
        Margin = (UiEdges?)f[(int)StyleField.Margin],
        Width = (UiLength?)f[(int)StyleField.Width],
        Height = (UiLength?)f[(int)StyleField.Height],
        MinWidth = (UiLength?)f[(int)StyleField.MinWidth],
        MinHeight = (UiLength?)f[(int)StyleField.MinHeight],
        MaxWidth = (UiLength?)f[(int)StyleField.MaxWidth],
        MaxHeight = (UiLength?)f[(int)StyleField.MaxHeight],
        Grow = (float?)f[(int)StyleField.Grow],
        Shrink = (float?)f[(int)StyleField.Shrink],
        BorderWidth = (float?)f[(int)StyleField.BorderWidth],
        BorderColor = (UiColor?)f[(int)StyleField.BorderColor],
        CornerRadius = (float?)f[(int)StyleField.CornerRadius],
        Opacity = (float?)f[(int)StyleField.Opacity],
        FontFamily = (UiFontFamily?)f[(int)StyleField.FontFamily],
        FontSize = (float?)f[(int)StyleField.FontSize],
        FontWeight = (uint?)f[(int)StyleField.FontWeight],
        Color = (UiColor?)f[(int)StyleField.Color],
        TextAlign = (UiTextAlign?)f[(int)StyleField.TextAlign],
        Overflow = (UiOverflow?)f[(int)StyleField.Overflow],
        Offset = (UiVec2?)f[(int)StyleField.Offset],
        Scale = (UiVec2?)f[(int)StyleField.Scale],
        Rotation = (float?)f[(int)StyleField.Rotation],
        Origin = (UiOrigin?)f[(int)StyleField.Origin],
        Fill = (UiFill?)f[(int)StyleField.Fill],
        Backdrop = (UiBackdrop?)f[(int)StyleField.Backdrop],
        Shadows = (UiList<UiShadow>?)f[(int)StyleField.Shadows],
        Blend = (UiBlend?)f[(int)StyleField.Blend],
        TextShadows = (UiList<UiTextShadow>?)f[(int)StyleField.TextShadows],
    };
}

/// <summary>Compares styles' arrays by value, for grouping the combinations of one style.</summary>
sealed class StyleComparer : IEqualityComparer<object?[]>
{
    public static StyleComparer Instance { get; } = new();

    public bool Equals(object?[]? x, object?[]? y) => x is not null && y is not null && StyleFields.Same(x, y);

    public int GetHashCode(object?[] obj) => StyleFields.Hash(obj);
}
