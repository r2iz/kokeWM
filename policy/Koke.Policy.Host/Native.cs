// SPDX-License-Identifier: GPL-3.0-or-later
using System.Net.Sockets;
using System.Runtime.InteropServices;

namespace Koke.Policy.Host;

/// <summary>The descriptor and file calls .NET does not expose.</summary>
static class Native
{
    const int AF_UNIX = 1, SOCK_STREAM = 1, SOCK_CLOEXEC = 0x80000;
    const int F_GETFD = 1, F_SETFD = 2, FD_CLOEXEC = 1;
    const int AT_FDCWD = -100, AT_SYMLINK_NOFOLLOW = 0x100, STATX_MODE = 0x2, STATX_UID = 0x8;
    const int O_RDONLY = 0, O_CLOEXEC = 0x80000;
    // Linux arm64 uses 0x10000 for O_DIRECT, not O_DIRECTORY.
    static readonly int O_DIRECTORY = RuntimeInformation.ProcessArchitecture == Architecture.Arm64 ? 0x4000 : 0x10000;

    [DllImport("libc", SetLastError = true)]
    static extern int socketpair(int domain, int type, int protocol, int[] sv);

    [DllImport("libc", SetLastError = true)]
    static extern int fcntl(int fd, int cmd, int arg);

    // struct statx is the same on every architecture: 256 bytes, stx_uid at 20, stx_mode at 28.
    [DllImport("libc", SetLastError = true)]
    static extern int statx(int dirfd, string path, int flags, uint mask, byte[] buffer);

    [DllImport("libc")]
    static extern uint geteuid();

    [DllImport("libc", SetLastError = true)]
    static extern int open(string path, int flags);

    [DllImport("libc", SetLastError = true)]
    static extern int fsync(int fd);

    [DllImport("libc", SetLastError = true)]
    static extern int close(int fd);

    /// <summary>A connected pair of Unix stream sockets, close-on-exec.</summary>
    public static (Socket, Socket) SocketPair()
    {
        var sv = new int[2];
        if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, sv) != 0)
            throw new SocketException(Marshal.GetLastPInvokeError());
        return (new Socket(new SafeSocketHandle(sv[0], true)), new Socket(new SafeSocketHandle(sv[1], true)));
    }

    /// <summary>Marks <paramref name="fd"/> close-on-exec.</summary>
    public static void SetCloseOnExec(int fd)
    {
        int flags = fcntl(fd, F_GETFD, 0);
        if (flags < 0 || fcntl(fd, F_SETFD, flags | FD_CLOEXEC) < 0)
            throw new SocketException(Marshal.GetLastPInvokeError());
    }

    /// <summary>The owner and the mode bits (type and permissions) of <paramref name="path"/> itself, a link not followed.</summary>
    /// <exception cref="IOException">It cannot be looked at.</exception>
    public static (uint Owner, uint Mode) OwnerAndMode(string path)
    {
        var buffer = new byte[256];
        if (statx(AT_FDCWD, path, AT_SYMLINK_NOFOLLOW, STATX_MODE | STATX_UID, buffer) != 0)
            throw new IOException($"statx {path}: errno {Marshal.GetLastPInvokeError()}");
        return (BitConverter.ToUInt32(buffer, 20), BitConverter.ToUInt16(buffer, 28));
    }

    /// <summary>The effective user of this process.</summary>
    public static uint EffectiveUser() => geteuid();

    /// <summary>Flushes directory <paramref name="path"/>'s entries to the disk (after a rename into it).</summary>
    /// <exception cref="IOException">The directory cannot be opened or flushed.</exception>
    public static void SyncDirectory(string path)
    {
        int fd = open(path, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
        if (fd < 0) throw new IOException($"open {path}: errno {Marshal.GetLastPInvokeError()}");
        try
        {
            if (fsync(fd) != 0) throw new IOException($"fsync {path}: errno {Marshal.GetLastPInvokeError()}");
        }
        finally
        {
            close(fd);
        }
    }
}
