//! Step the game tick by tick. A barrier in the game loop holds the main thread until we allow
//! the next tick.

use ilhook::x64::Registers;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

use crate::clock::{MAIN_THREAD, QPC_OFFSET, TICK_QPC, VIRTUAL_QPC, real_qpc};
use crate::draw::SKIP_DRAW;
use crate::gamepad::set_gamepad;

/// Machine code where the game reads the clock once per tick. The tick barrier hooks in here to
/// hold the game loop until we allow the next tick. Once we allow it, the clock advances by exactly
/// N ticks.
#[rustfmt::skip]
pub(crate) const BARRIER_PATTERN: &[Option<u8>] = &[
    Some(0x48), Some(0x8B), Some(0x43), Some(0x28), // mov rax, [rbx+28h]
    Some(0x48), Some(0x89), Some(0x43), Some(0x20), // mov [rbx+20h], rax
    Some(0x48), Some(0x8D), Some(0x4D), Some(0x67), // lea rcx, [rbp+67h]
    Some(0xFF), Some(0x15), None, None, None, None, // call [QueryPerformanceCounter]
    Some(0x48), Some(0x8B), Some(0x45), Some(0x67), // mov rax, [rbp+67h]
    Some(0x48), Some(0x89), Some(0x43), Some(0x28), // mov [rbx+28h], rax
];

/// State of the game loop. Shared by the control server and the main thread.
enum GameLoop {
    /// Step mode is off, and the game runs freely.
    Running,
    /// The game runs `ticks` more ticks. With `render`, it draws the last one.
    Stepping { ticks: u32, render: bool },
    /// The game is paused at the tick barrier.
    Held,
    /// The paused game runs a game function with four arguments.
    Calling(usize, [u64; 4]),
    /// The paused game finished a call with this return value.
    Returned(u64),
}

// The tick barrier is called from game code, so a static is the simplest way to share these.
static GAME_LOOP: Mutex<GameLoop> = Mutex::new(GameLoop::Running);
static STEP_CV: Condvar = Condvar::new();

// Lock-free copy of step mode, for the QPC hook.
pub(crate) static STEP_MODE: AtomicBool = AtomicBool::new(false);

// Ticks that passed the barrier since the DLL loaded.
pub(crate) static TICKS: AtomicU64 = AtomicU64::new(0);

/// Tick barrier on the game's main thread, run once per tick.
///
/// We have two modes: running and stepping. In running mode, the barrier doesn't wait. In step
/// mode, it stops the main thread until the client grants a tick. Once a tick is granted, the
/// barrier advances the game loop by exactly one tick.
///
/// Game function calls requested by the client run while the barrier blocks the main thread.
///
/// # Safety
///
/// Only ilhook may call this as a `JmpBack` hook of the tick barrier on the game's main thread.
pub(crate) unsafe extern "win64" fn tick_barrier(_registers: *mut Registers, _user_data: usize) {
    // We generally want to skip drawing, because it is expensive. However, completely skipping it
    // leads to memory piling up. To free it, we draw at least every `MAX_UNDRAWN_TICKS + 1` ticks.
    const MAX_UNDRAWN_TICKS: u32 = 59;
    // Ticks in a row that skipped drawing.
    static UNDRAWN: AtomicU32 = AtomicU32::new(0);
    // We need to register the main thread so that our virtual clock hook can check if it is on the
    // correct thread and should return a fake clock.
    // SAFETY: GetCurrentThreadId has no preconditions.
    MAIN_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    let mut state = GAME_LOOP.lock().unwrap();
    // Wait here while the client has no ticks for us, and run its calls in the meantime.
    loop {
        match *state {
            GameLoop::Running | GameLoop::Stepping { ticks: 1.., .. } => break,
            GameLoop::Stepping { ticks: 0, .. } => {
                *state = GameLoop::Held;
                STEP_CV.notify_all();
            }
            GameLoop::Calling(function, args) => {
                // SAFETY: `call`'s caller guarantees that `function` is a game function taking up
                // to four integer arguments.
                let function: unsafe extern "win64" fn(u64, u64, u64, u64) -> u64 =
                    unsafe { core::mem::transmute(function) };
                // SAFETY: We are on the main thread between two ticks, where `function` may run.
                *state =
                    GameLoop::Returned(unsafe { function(args[0], args[1], args[2], args[3]) });
                STEP_CV.notify_all();
            }
            GameLoop::Held | GameLoop::Returned(_) => {}
        }
        // Non-busy waiting until the client grants a tick or issues a call.
        state = STEP_CV
            .wait_while(state, |s| {
                matches!(s, GameLoop::Held | GameLoop::Returned(_))
            })
            .unwrap();
    }
    // Only the last tick of a rendered step draws, and at least every `MAX_UNDRAWN_TICKS + 1`th.
    let undrawn = UNDRAWN.load(Ordering::Relaxed);
    let skip = match &mut *state {
        GameLoop::Stepping { ticks, render } => {
            *ticks -= 1;
            VIRTUAL_QPC.fetch_add(TICK_QPC.load(Ordering::Relaxed), Ordering::Relaxed);
            !(*render && *ticks == 0) && undrawn < MAX_UNDRAWN_TICKS
        }
        _ => false,
    };
    UNDRAWN.store(if skip { undrawn + 1 } else { 0 }, Ordering::Relaxed);
    SKIP_DRAW.store(skip, Ordering::Relaxed);
    TICKS.fetch_add(1, Ordering::Relaxed);
}

/// Enter or leave step mode. Entering returns once the game is paused.
pub(crate) fn set_step_mode(on: bool) {
    let mut state = GAME_LOOP.lock().unwrap();
    let running = matches!(*state, GameLoop::Running);
    if on && running {
        // We start the virtual clock one tick ahead of the game's clock. This lets the frame
        // limiter skip its sleep, since the time budget for this frame is already "exceeded".
        let now = real_qpc() + QPC_OFFSET.load(Ordering::Relaxed);
        VIRTUAL_QPC.store(now + TICK_QPC.load(Ordering::Relaxed), Ordering::Relaxed);
        *state = GameLoop::Stepping {
            ticks: 0,
            render: false, // Gets overwritten by the first `step` call.
        };
    }
    if !on && !running {
        set_gamepad([0; 12]); // Release all buttons when leaving step mode.
        // Continue the real clock from the virtual clock if that ran ahead.
        let behind = VIRTUAL_QPC.load(Ordering::Relaxed) - real_qpc();
        // If we are behind, we don't want to jump back since other game threads are running on the
        // real clock.
        QPC_OFFSET.fetch_max(behind, Ordering::Relaxed);
        *state = GameLoop::Running;
    }
    STEP_MODE.store(on, Ordering::Release);
    STEP_CV.notify_all();
    if on {
        // Wait until the main thread arrives at the barrier. We don't need the Guard afterwards, so
        // we immediately drop it
        drop(
            STEP_CV
                .wait_while(state, |s| !matches!(s, GameLoop::Held))
                .unwrap(),
        );
    }
}

/// Run `ticks` ticks in step mode, drawing only the last one if `render`. Returns once they ran
/// and the game is paused again.
pub(crate) fn step(ticks: u32, render: bool) {
    assert!(ticks > 0, "step requires at least one tick");
    let mut state = GAME_LOOP.lock().unwrap();
    assert!(matches!(*state, GameLoop::Held), "step requires step mode");
    *state = GameLoop::Stepping { ticks, render };
    STEP_CV.notify_all();
    drop(
        STEP_CV
            .wait_while(state, |s| !matches!(s, GameLoop::Held))
            .unwrap(),
    );
}

/// Run a game function while the game is paused between ticks and return its result.
///
/// # Safety
///
/// `function` must be the address of a game function that takes up to four integer arguments and
/// may run on the main thread between two ticks.
pub(crate) unsafe fn call(function: usize, args: [u64; 4]) -> u64 {
    let mut state = GAME_LOOP.lock().unwrap();
    assert!(
        matches!(*state, GameLoop::Held),
        "call requires the game held in step mode"
    );
    *state = GameLoop::Calling(function, args);
    STEP_CV.notify_all();
    state = STEP_CV
        .wait_while(state, |s| matches!(s, GameLoop::Calling(..)))
        .unwrap();
    let GameLoop::Returned(result) = *state else {
        unreachable!("the main thread answers a call with its result");
    };
    *state = GameLoop::Held;
    result
}
