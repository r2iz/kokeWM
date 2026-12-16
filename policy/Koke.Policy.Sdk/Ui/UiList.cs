// SPDX-License-Identifier: MIT
using System.Collections;
using System.Runtime.CompilerServices;

namespace Koke.Policy.Sdk;

/// <summary>
/// A list in a UI declaration (stage 3): it never changes, and two lists are equal when their
/// items are, in order, so that declarations compare by what they declare. A collection
/// expression makes one: <c>Children = [title, buttons]</c>.
/// </summary>
[CollectionBuilder(typeof(UiList), nameof(UiList.Create))]
public sealed class UiList<T> : IReadOnlyList<T>, IEquatable<UiList<T>>
{
    readonly T[] _items;

    internal UiList(T[] items)
    {
        _items = items;
    }

    /// <summary>The list without items.</summary>
    public static UiList<T> Empty { get; } = new([]);

    /// <inheritdoc/>
    public int Count => _items.Length;

    /// <inheritdoc/>
    public T this[int index] => _items[index];

    /// <inheritdoc/>
    public IEnumerator<T> GetEnumerator() => ((IEnumerable<T>)_items).GetEnumerator();

    IEnumerator IEnumerable.GetEnumerator() => _items.GetEnumerator();

    /// <summary>Whether <paramref name="other"/> has the same items in the same order.</summary>
    public bool Equals(UiList<T>? other) => other is not null && _items.AsSpan().SequenceEqual(other._items, EqualityComparer<T>.Default);

    /// <inheritdoc/>
    public override bool Equals(object? obj) => obj is UiList<T> other && Equals(other);

    /// <inheritdoc/>
    public override int GetHashCode()
    {
        var hash = new HashCode();
        foreach (var item in _items) hash.Add(item);
        return hash.ToHashCode();
    }

    /// <summary>The items, as a collection expression writes them.</summary>
    public override string ToString() => $"[{string.Join(", ", _items)}]";
}

/// <summary>Makes <see cref="UiList{T}"/>s (what a collection expression calls).</summary>
public static class UiList
{
    /// <summary>A list of <paramref name="items"/>, in their order.</summary>
    public static UiList<T> Create<T>(ReadOnlySpan<T> items) => items.IsEmpty ? UiList<T>.Empty : new(items.ToArray());
}
