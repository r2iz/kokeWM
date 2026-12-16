//! A fake kernel for the crate's tests.
//!
//! In a test build, the ioctls that the kernel answers in their argument
//! (`ioctl_readwrite!`) call `answer`, which hands the argument to the kernel the test
//! installed with `with`. That kernel writes to the user buffers of the argument through
//! their addresses, as `put_user` and `copy_to_user` do.

use std::{
    any::Any,
    cell::RefCell,
    io,
    os::unix::io::{AsFd, BorrowedFd},
};

type Kernel = Box<dyn FnMut(&mut dyn Any) -> io::Result<()>>;

thread_local! {
    static KERNEL: RefCell<Option<Kernel>> = const { RefCell::new(None) };
}

/// Answers an ioctl with the installed fake kernel.
pub(crate) fn answer<A: Any>(arg: &mut A) -> io::Result<()> {
    KERNEL.with(|kernel| {
        let mut kernel = kernel.borrow_mut();
        let kernel = kernel.as_mut().expect("no fake kernel is installed");
        kernel(arg)
    })
}

/// Runs `test` with the ioctls on arguments of type `A` answered by `kernel`.
///
/// The fd given to `test` is never used.
pub(crate) fn with<A: Any, R>(
    mut kernel: impl FnMut(&mut A) -> io::Result<()> + 'static,
    test: impl FnOnce(BorrowedFd<'_>) -> R,
) -> R {
    let kernel: Kernel = Box::new(move |arg: &mut dyn Any| {
        let arg = arg
            .downcast_mut::<A>()
            .expect("an ioctl the fake kernel does not answer");
        kernel(arg)
    });
    KERNEL.with(|installed| *installed.borrow_mut() = Some(kernel));
    let stdin = io::stdin();
    let result = test(stdin.as_fd());
    KERNEL.with(|installed| *installed.borrow_mut() = None);
    result
}

/// Writes as many of `items` as there is `room` for to the user buffer at `address`, as the
/// kernel does for the arrays it fills with `put_user` in a loop (resources, properties,
/// lessees, the strings of the version).
pub(crate) fn put_what_fits<T: Copy>(address: u64, room: u32, items: &[T]) -> io::Result<()> {
    put_user(address, &items[..items.len().min(room as usize)])
}

/// Writes all of `items` to the user buffer at `address` if there is `room` for them, and
/// nothing otherwise, as the kernel does for the arrays it copies whole (modes, encoders and
/// formats, the bus ID).
pub(crate) fn put_all_or_nothing<T: Copy>(address: u64, room: u32, items: &[T]) -> io::Result<()> {
    if room as usize >= items.len() {
        put_user(address, items)
    } else {
        Ok(())
    }
}

fn put_user<T: Copy>(address: u64, items: &[T]) -> io::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    if address == 0 {
        return Err(rustix::io::Errno::FAULT.into());
    }
    let buffer = address as usize as *mut T;
    for (index, item) in items.iter().enumerate() {
        // SAFETY: the wrapper under test gave the kernel this address with room for at least
        // `items.len()` elements, which is what the kernel relies on too.
        unsafe { buffer.add(index).write(*item) };
    }
    Ok(())
}
