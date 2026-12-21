//! In step mode, the game should see every tick last exactly 1/60 s, however long it really took.
//! The game measures time with QueryPerformanceCounter. This module implements a virtual clock that
//! advances by one tick per step and is swapped in for the real clock.

use std::sync::atomic::{AtomicI64, AtomicU32, AtomicUsize, Ordering};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

use crate::stepper::STEP_MODE;

/// Tick rate of the games. Both run their loop at 60 Hz.
pub(crate) const TICK_RATE: i64 = 60;

// Thread id of the game's main loop. Recorded by the tick barrier.
pub(crate) static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);

// The main thread's clock in step mode. Advances `VIRTUAL_QPC` by exactly `TICK_QPC` per tick.
pub(crate) static VIRTUAL_QPC: AtomicI64 = AtomicI64::new(0);
pub(crate) static TICK_QPC: AtomicI64 = AtomicI64::new(0);

// Original QueryPerformanceCounter function pointer. Used to call the real clock outside step mode.
pub(crate) static ORIG_QPC: AtomicUsize = AtomicUsize::new(0);
// Offset to keep time monotonically increasing after exiting the virtual clock.
pub(crate) static QPC_OFFSET: AtomicI64 = AtomicI64::new(0);

/// The real QueryPerformanceCounter.
pub(crate) fn real_qpc() -> i64 {
    // SAFETY: `install` stores the real QueryPerformanceCounter before the game's entry point runs,
    // and nothing calls this earlier.
    let orig: unsafe extern "system" fn(*mut i64) -> i32 =
        unsafe { core::mem::transmute(ORIG_QPC.load(Ordering::Relaxed)) };
    let mut now: i64 = 0;
    // SAFETY: `now` is a valid output.
    unsafe { orig(&mut now) };
    now
}

/// QueryPerformanceCounter replacement. The main thread reads the virtual clock in step mode, all
/// other reads see the offset real clock.
///
/// # Safety
///
/// `out` must be valid for writes, as for QueryPerformanceCounter.
pub(crate) unsafe extern "system" fn query_performance_counter(out: *mut i64) -> i32 {
    // SAFETY: GetCurrentThreadId has no preconditions.
    let main_thread = unsafe { GetCurrentThreadId() } == MAIN_THREAD.load(Ordering::Relaxed);
    // Only the main thread runs the game simulation. Other threads do real-time work like audio and
    // streaming, which may stall on a frozen clock.
    // TODO: Try what happens if all threads use the virtual clock.
    let now = if STEP_MODE.load(Ordering::Acquire) && main_thread {
        VIRTUAL_QPC.load(Ordering::Relaxed)
    } else {
        real_qpc() + QPC_OFFSET.load(Ordering::Relaxed)
    };
    // SAFETY: `out` is valid for writes, guaranteed by the caller.
    unsafe { *out = now };
    1
}
