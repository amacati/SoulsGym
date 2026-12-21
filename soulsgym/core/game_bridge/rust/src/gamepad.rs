//! We want to control the game with the client's input without pressing any buttons or requiring
//! any physical devices. Therefore, we replace the controllers with a virtual gamepad that we can
//! set from the client.
//!
//! Since the game reads input from real devices, we replace its controller query, XInputGetState,
//! with our own, which reports the virtual gamepad.

use std::sync::Mutex;

/// Controller state that XInputGetState reports. We keep the gamepad as raw bytes.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct XInputState {
    packet: u32,
    gamepad: [u8; 12],
}

// The virtual gamepad. XInput signals new input by a new packet number.
static VIRTUAL_PAD: Mutex<XInputState> = Mutex::new(XInputState {
    packet: 0,
    gamepad: [0; 12],
});

/// XInputGetState replacement. Reports the virtual gamepad as the only connected controller.
/// Outside step mode the virtual gamepad is neutral.
///
/// # Safety
///
/// `state` must be valid for writes, as for XInputGetState.
pub(crate) unsafe extern "system" fn xinput_get_state(
    user_index: u32,
    state: *mut XInputState,
) -> u32 {
    // XInputGetState's return code for a controller that is not connected.
    const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
    // The virtual gamepad sits in the first controller slot.
    if user_index != 0 {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    // SAFETY: `state` is valid for writes, guaranteed by the caller.
    unsafe { *state = *VIRTUAL_PAD.lock().unwrap() };
    0
}

/// Set the virtual gamepad's state.
pub(crate) fn set_gamepad(gamepad: [u8; 12]) {
    let mut pad = VIRTUAL_PAD.lock().unwrap();
    // Only new input gets a new packet number.
    if pad.gamepad != gamepad {
        pad.gamepad = gamepad;
        pad.packet = pad.packet.wrapping_add(1);
    }
}
