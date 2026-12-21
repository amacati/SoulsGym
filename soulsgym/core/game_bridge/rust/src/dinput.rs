//! We want the virtual gamepad to be the only input in step mode. However, the game also reads the
//! mouse and keyboard. This module silences both in step mode.
//!
//! The game reads them through DirectInput devices. We hook the constructor it imports, the device
//! creation, and the methods that acquire and read a device.

use core::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::patch::patch_vtable;
use crate::stepper::STEP_MODE;

// Original DirectInput functions behind our hooks.
pub(crate) static ORIG_DIRECT_INPUT8_CREATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_DEVICE: AtomicUsize = AtomicUsize::new(0);
static ORIG_ACQUIRE: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_DEVICE_STATE: AtomicUsize = AtomicUsize::new(0);

/// IDirectInputDevice8::Acquire replacement. Always succeeds in step mode. Otherwise, the games
/// endlessly recreate devices they cannot acquire. Dark Souls III never frees the old ones.
///
/// # Safety
///
/// Only the game may call this, through the device vtable, with Acquire's arguments.
unsafe extern "system" fn acquire(this: *mut c_void) -> i32 {
    if STEP_MODE.load(Ordering::Relaxed) {
        return 0;
    }
    // SAFETY: `create_device` stores the original Acquire before it patches the slot.
    let orig: unsafe extern "system" fn(*mut c_void) -> i32 =
        unsafe { core::mem::transmute(ORIG_ACQUIRE.load(Ordering::Relaxed)) };
    // SAFETY: We forward the game's arguments.
    unsafe { orig(this) }
}

/// IDirectInputDevice8::GetDeviceState replacement. Reports no input in step mode.
///
/// # Safety
///
/// Only the game may call this, through the device vtable, with GetDeviceState's arguments.
unsafe extern "system" fn get_device_state(this: *mut c_void, size: u32, state: *mut u8) -> i32 {
    if STEP_MODE.load(Ordering::Relaxed) {
        // SAFETY: The game passes a buffer of `size` bytes.
        unsafe { state.write_bytes(0, size as usize) };
        return 0;
    }
    // SAFETY: `create_device` stores the original GetDeviceState before it patches the slot.
    let orig: unsafe extern "system" fn(*mut c_void, u32, *mut u8) -> i32 =
        unsafe { core::mem::transmute(ORIG_GET_DEVICE_STATE.load(Ordering::Relaxed)) };
    // SAFETY: We forward the game's arguments.
    unsafe { orig(this, size, state) }
}

/// IDirectInput8::CreateDevice replacement. Hooks the new device.
///
/// # Safety
///
/// Only the game may call this, through the DirectInput vtable, with CreateDevice's arguments.
unsafe extern "system" fn create_device(
    this: *mut c_void,
    guid: *const c_void,
    device: *mut *mut c_void,
    outer: *mut c_void,
) -> i32 {
    // Vtable slots of IDirectInputDevice8::Acquire and GetDeviceState.
    const SLOT_ACQUIRE: usize = 7;
    const SLOT_GET_DEVICE_STATE: usize = 9;
    // SAFETY: `direct_input8_create` stores the original CreateDevice before it patches the slot.
    let orig: unsafe extern "system" fn(
        *mut c_void,
        *const c_void,
        *mut *mut c_void,
        *mut c_void,
    ) -> i32 = unsafe { core::mem::transmute(ORIG_CREATE_DEVICE.load(Ordering::Relaxed)) };
    // SAFETY: We forward the game's arguments, and `device` holds the new device on success.
    unsafe {
        let result = orig(this, guid, device, outer);
        if result >= 0 {
            patch_vtable(
                *device,
                SLOT_ACQUIRE,
                acquire as *const () as usize,
                &ORIG_ACQUIRE,
            );
            patch_vtable(
                *device,
                SLOT_GET_DEVICE_STATE,
                get_device_state as *const () as usize,
                &ORIG_GET_DEVICE_STATE,
            );
        }
        result
    }
}

/// DirectInput8Create replacement. Hooks the device creation of the new DirectInput object.
///
/// # Safety
///
/// Only the game may call this, through its import table, with DirectInput8Create's arguments.
pub(crate) unsafe extern "system" fn direct_input8_create(
    instance: *mut c_void,
    version: u32,
    riid: *const c_void,
    direct_input: *mut *mut c_void,
    outer: *mut c_void,
) -> i32 {
    // Vtable slot of IDirectInput8::CreateDevice.
    const SLOT_CREATE_DEVICE: usize = 3;
    // SAFETY: `install` stores the original before the game's entry point runs.
    let orig: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const c_void,
        *mut *mut c_void,
        *mut c_void,
    ) -> i32 = unsafe { core::mem::transmute(ORIG_DIRECT_INPUT8_CREATE.load(Ordering::Relaxed)) };
    // SAFETY: We forward the game's arguments, and `direct_input` holds the new object on success.
    unsafe {
        let result = orig(instance, version, riid, direct_input, outer);
        if result >= 0 {
            patch_vtable(
                *direct_input,
                SLOT_CREATE_DEVICE,
                create_device as *const () as usize,
                &ORIG_CREATE_DEVICE,
            );
        }
        result
    }
}
