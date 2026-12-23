//! COM on this thread, for as long as something needs it.
#![allow(unsafe_code)]

use std::io;
use std::marker::PhantomData;

use windows::Win32::System::Com::{
    COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};

use super::io_error;

/// Uninitializes COM on drop. The raw pointer marker makes it `!Send`: COM must be uninitialized on
/// the thread that initialized it.
pub(super) struct Com(PhantomData<*const ()>);

impl Com {
    pub(super) fn init(model: COINIT) -> io::Result<Com> {
        // SAFETY: plain arguments; `Com`, which can't leave this thread, undoes it.
        unsafe { CoInitializeEx(None, model) }
            .ok()
            .map_err(io_error)?;
        Ok(Com(PhantomData))
    }

    /// In the apartment the thread has, or the multithreaded one.
    pub(super) fn any() -> io::Result<Com> {
        // The second succeeds on a thread that is single-threaded already.
        Com::init(COINIT_MULTITHREADED).or_else(|_| Com::init(COINIT_APARTMENTTHREADED))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: matches the successful `CoInitializeEx` in `Com::init`, on the same thread, since
        // `Com` is `!Send`.
        unsafe { CoUninitialize() };
    }
}
