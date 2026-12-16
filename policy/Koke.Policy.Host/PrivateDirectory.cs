// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Policy.Host;

/// <summary>A directory the host would read code from, which is not private (m3-plan 3.31).</summary>
public sealed class UnsafeDirectoryException(string message) : IOException(message);

/// <summary>
/// A directory only this user can write into: the compile cache and the markers hold what the
/// host turns into running code, so another user who could write there could run code as this
/// one. It is made with mode 0700 when it is missing; an existing one must be a directory (not
/// a link to one), owned by this user, and not writable by its group or others.
/// </summary>
public static class PrivateDirectory
{
    const uint TypeMask = 0xF000, DirectoryType = 0x4000, GroupOrOtherWrite = 0x12;

    /// <summary>Makes <paramref name="path"/> (and its missing parents) private if missing, then checks it.</summary>
    /// <exception cref="UnsafeDirectoryException">It is not private.</exception>
    /// <exception cref="IOException">It cannot be made or looked at.</exception>
    public static string Ensure(string path)
    {
        if (OperatingSystem.IsWindows()) throw new PlatformNotSupportedException("the policy host runs on Linux");
        if (!Directory.Exists(path) && !File.Exists(path) && new FileInfo(path).LinkTarget is null)
            Directory.CreateDirectory(path, UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute);
        Check(path);
        return path;
    }

    /// <summary>Checks that <paramref name="path"/> is a private directory.</summary>
    /// <exception cref="UnsafeDirectoryException">It is not.</exception>
    /// <exception cref="IOException">It cannot be looked at.</exception>
    public static void Check(string path)
    {
        var (owner, mode) = Native.OwnerAndMode(path);
        if ((mode & TypeMask) != DirectoryType)
            throw new UnsafeDirectoryException($"{path} is no directory (a link is not followed)");
        if (owner != Native.EffectiveUser())
            throw new UnsafeDirectoryException($"{path} belongs to user {owner}, not to this one");
        if ((mode & GroupOrOtherWrite) != 0)
            throw new UnsafeDirectoryException($"{path} is writable by its group or others (mode {Convert.ToString(mode & 0x1FF, 8)})");
    }
}
