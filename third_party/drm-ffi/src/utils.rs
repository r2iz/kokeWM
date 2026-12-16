use std::io;

/// Takes an `Option<&mut Vec<T>>` style buffer and gets its pointer, for the kernel to write
/// through.
macro_rules! map_ptr {
    ($buffer:expr) => {
        match $buffer {
            Some(b) => b.as_mut_ptr() as _,
            None => 0 as _,
        }
    };
}

/// Takes an `Option<&mut Vec<T>>` style buffer and gets its allocated length.
macro_rules! map_len {
    ($buffer:expr) => {
        match $buffer {
            Some(b) => b.capacity() as _,
            None => 0,
        }
    };
}

/// Takes an `Option<&mut Vec<T>>` style buffer and reserves space.
macro_rules! map_reserve {
    ($buffer:expr, $size:expr) => {
        match $buffer {
            Some(ref mut b) => crate::utils::map_reserve_inner(b, $size),
            _ => (),
        }
    };
}

pub(crate) fn map_reserve_inner<T>(b: &mut Vec<T>, size: usize) {
    let old_len = b.len();
    if size <= old_len {
        return;
    }
    b.reserve_exact(size - old_len);

    // `memset` to 0, at least so Valgrind doesn't complain
    unsafe {
        let ptr = b.as_mut_ptr().add(old_len) as *mut u8;
        ptr.write_bytes(0, (size - old_len) * std::mem::size_of::<T>());
    }
}

/// Takes an `Option<&mut Vec<T>>` style buffer and shrinks it.
macro_rules! map_set {
    ($buffer:expr, $min:expr) => {
        match $buffer {
            Some(ref mut b) => unsafe { b.set_len($min) },
            _ => (),
        }
    };
}

/// How many filling calls a two-call wrapper makes before it gives up on counts that keep
/// growing.
pub(crate) const FILL_ATTEMPTS: usize = 8;

/// Makes the filling call of a two-call ioctl until the kernel fills the buffers.
///
/// `fill` sizes the buffers from the kernel's last answer (at first, the sizing call's), makes
/// the call, and returns the kernel's answer with whether it filled every buffer it was given.
/// When an object gained elements between the two calls, the kernel writes some or none of
/// them and reports the new count, and the buffers are sized again. After `FILL_ATTEMPTS`
/// calls that each found more elements, this gives up with `EAGAIN`.
pub(crate) fn fill_buffers<A>(
    mut answer: A,
    mut fill: impl FnMut(&A) -> io::Result<(A, bool)>,
) -> io::Result<A> {
    for _ in 0..FILL_ATTEMPTS {
        let (next, filled) = fill(&answer)?;
        if filled {
            return Ok(next);
        }
        answer = next;
    }
    Err(rustix::io::Errno::AGAIN.into())
}

/// Whether the kernel filled `buffer`, given room for `room` elements, when it reports `count`
/// of them: it writes all of them only if they fit. A buffer the caller did not pass has
/// nothing to fill.
pub(crate) fn kernel_filled<T, N: PartialOrd>(
    buffer: &Option<&mut Vec<T>>,
    room: N,
    count: N,
) -> bool {
    buffer.is_none() || count <= room
}
