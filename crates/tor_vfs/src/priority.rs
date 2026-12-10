//! Background threads run below the frame's own threads.
//!
//! The loading screen's workers (area geometry, spawner walk, looks, the
//! armory) fan out over most cores while the window keeps drawing. At the
//! same priority they took the cores from the engine's frame threads, and
//! loading-screen frames ran 100-400 ms. A worker marks its thread with
//! [`background`], and a scoped helper thread it starts takes its parent's
//! priority with [`Inherit`].

/// A thread's scheduling priority, as the OS numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inherit(i32);

#[cfg(windows)]
mod os {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn GetThreadPriority(thread: isize) -> i32;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }
    /// `THREAD_PRIORITY_BELOW_NORMAL`.
    pub const BELOW_NORMAL: i32 = -1;
    /// `THREAD_PRIORITY_ERROR_RETURN`.
    const ERROR: i32 = 0x7fff_ffff;
    pub fn get() -> Option<i32> {
        // SAFETY: the pseudo-handle of the calling thread is always valid.
        let p = unsafe { GetThreadPriority(GetCurrentThread()) };
        (p != ERROR).then_some(p)
    }
    pub fn set(priority: i32) {
        // SAFETY: as above; a refused priority leaves the thread as it was.
        unsafe {
            SetThreadPriority(GetCurrentThread(), priority);
        }
    }
}

#[cfg(not(windows))]
mod os {
    pub const BELOW_NORMAL: i32 = -1;
    pub fn get() -> Option<i32> {
        None
    }
    pub fn set(_priority: i32) {}
}

/// Runs the calling thread below normal priority, so the frame's threads
/// come first.
pub fn background() {
    os::set(os::BELOW_NORMAL);
}

impl Inherit {
    /// The calling thread's priority, to hand to a thread it starts.
    pub fn here() -> Option<Self> {
        os::get().map(Self)
    }

    /// Gives the calling thread the priority taken by [`Inherit::here`].
    pub fn apply(self) {
        if os::get() != Some(self.0) {
            os::set(self.0);
        }
    }
}

/// Takes the starting thread's priority on the thread this runs on: call
/// first thing in a scoped helper thread.
pub fn inherit(from: Option<Inherit>) {
    if let Some(p) = from {
        p.apply();
    }
}
