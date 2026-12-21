//! Drawing is the most expensive part of a tick, and most steps don't need an image. The game draws
//! on every tick, though. This module skips drawing on ticks that are not rendered.
//!
//! The game splits each tick into tasks and runs them through a single function. We hook that
//! function and drop the draw tasks.

use ilhook::x64::Registers;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// Machine code of the game function that runs a single task. In the engine, each tick splits its
/// work into smaller tasks, and executes them with this function. This includes the draw tasks,
/// and hence we can intercept them in this function.
#[rustfmt::skip]
pub(crate) const TASK_EXECUTE_PATTERN: &[Option<u8>] = &[
    Some(0x40), Some(0x57),                                      // push rdi
    Some(0x48), Some(0x83), Some(0xEC), Some(0x40),              // sub rsp, 40h
    Some(0x48), Some(0xC7), Some(0x44), Some(0x24), Some(0x20),
    Some(0xFE), Some(0xFF), Some(0xFF), Some(0xFF),              // mov qword [rsp+20h], -2
    Some(0x48), Some(0x89), Some(0x5C), Some(0x24), Some(0x50),  // mov [rsp+50h], rbx
    Some(0x49), Some(0x63), Some(0xF9),                          // movsxd rdi, r9d
    Some(0x48), Some(0x8B), Some(0x1D),                          // mov rbx, [rip+...]
];

/// Draw task groups of each game. They are DrawStep, DrawBegin, GameSceneDraw, AdhocDraw, DrawEnd
/// and Flip. Elden Ring also has Draw_Post.
pub(crate) const DRAW_GROUPS: [(&str, &[u16]); 2] = [
    ("DarkSoulsIII.exe", &[0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D]),
    // Elden Ring runs under the name of the anti-cheat launcher.
    (
        "start_protected_game.exe",
        &[0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E, 0xA4],
    ),
];

// True while the current tick skips drawing. Public so that other submodules can control rendering.
pub(crate) static SKIP_DRAW: AtomicBool = AtomicBool::new(false);

// Draw task groups of the running game. We detect the game by its name and then set this once.
pub(crate) static GAME_DRAW_GROUPS: OnceLock<&'static [u16]> = OnceLock::new();

/// Task execute replacement. Skips draw tasks on ticks that are not rendered.
///
/// # Safety
///
/// Only ilhook may call this, as the `Retn` hook of the task execute function, so `registers` holds
/// the hooked call's registers and `original` leads to the original function.
pub(crate) unsafe extern "win64" fn execute_task(
    registers: *mut Registers,
    original: usize,
    _user_data: usize,
) -> usize {
    // SAFETY: ilhook passes the registers of the hooked call.
    let r = unsafe { &*registers };
    // The arguments are lane, entry, group handle and lane index. The low 16 bits of the handle
    // are the group.
    let group = r.r8 as u16;
    if SKIP_DRAW.load(Ordering::Relaxed) && GAME_DRAW_GROUPS.get().unwrap().contains(&group) {
        // Dropping the task is safe. The game still clears the queue and finishes the lane.
        return 0;
    }
    // SAFETY: `original` leads to the original task execute, which takes four integer arguments.
    let original: unsafe extern "win64" fn(u64, u64, u64, u64) =
        unsafe { core::mem::transmute(original) };
    // SAFETY: We forward the game's own arguments unchanged.
    unsafe { original(r.rcx, r.rdx, r.r8, r.r9) };
    0
}
