//! We want the game to read its virtual gamepad while its window is in the background. However, the
//! game ignores its controllers while another window has the focus. This module makes the game
//! believe that its own window has the focus in step mode.
//!
//! We replace the game's GetForegroundWindow and GetActiveWindow. In step mode, both report the
//! window of the game's swapchain.

use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::stepper::STEP_MODE;

/// Window of the game. Recorded when the game creates its swapchain.
pub(crate) static GAME_WINDOW: AtomicUsize = AtomicUsize::new(0);

/// GetForegroundWindow replacement. Reports the game's window in step mode.
pub(crate) extern "system" fn get_foreground_window() -> HWND {
    if STEP_MODE.load(Ordering::Relaxed) {
        GAME_WINDOW.load(Ordering::Relaxed) as HWND
    } else {
        // SAFETY: Has no preconditions.
        unsafe { GetForegroundWindow() }
    }
}

/// GetActiveWindow replacement. Reports the game's window in step mode.
pub(crate) extern "system" fn get_active_window() -> HWND {
    if STEP_MODE.load(Ordering::Relaxed) {
        GAME_WINDOW.load(Ordering::Relaxed) as HWND
    } else {
        // SAFETY: Has no preconditions.
        unsafe { GetActiveWindow() }
    }
}
