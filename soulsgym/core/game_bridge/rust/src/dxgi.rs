//! In step mode, we want the game to run as fast as it can simulate and draw. Vertical sync
//! prevents that, because every frame waits for the display's next refresh. This module turns
//! vertical sync off in step mode.
//!
//! The game presents its frames through a swapchain, which it creates with a DXGI factory. We
//! redirect the factory constructors it imports, hook the swapchain creation of each factory, and
//! hook Present of each swapchain.

use core::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::focus::GAME_WINDOW;
use crate::patch::patch_vtable;
use crate::stepper::STEP_MODE;

// Original DXGI functions behind our hooks.
pub(crate) static ORIG_CREATE_FACTORY: AtomicUsize = AtomicUsize::new(0);
pub(crate) static ORIG_CREATE_FACTORY1: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_SWAPCHAIN: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_SWAPCHAIN_FOR_HWND: AtomicUsize = AtomicUsize::new(0);
static ORIG_PRESENT: AtomicUsize = AtomicUsize::new(0);
static ORIG_PRESENT1: AtomicUsize = AtomicUsize::new(0);

/// DXGI_SWAP_CHAIN_DESC up to its window.
#[repr(C)]
struct SwapChainDesc {
    fields: [u32; 11], // Ignore the fields before the window.
    output_window: usize,
}

/// Return the sync interval for Present. sync is the number of display refreshes to wait before
/// showing the frame. Step mode waits for none. Otherwise, we keep the game's sync interval.
fn sync_interval(sync: u32) -> u32 {
    if STEP_MODE.load(Ordering::Relaxed) {
        0
    } else {
        sync
    }
}

/// IDXGISwapChain::Present replacement.
///
/// # Safety
///
/// Only the game may call this, through the swapchain vtable, with Present's arguments.
unsafe extern "system" fn present(this: *mut c_void, sync: u32, flags: u32) -> i32 {
    // SAFETY: `hook_swapchain` stores the original Present before it patches the slot.
    let orig: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32 =
        unsafe { core::mem::transmute(ORIG_PRESENT.load(Ordering::Relaxed)) };
    // SAFETY: We forward the game's arguments and only change the sync interval.
    unsafe { orig(this, sync_interval(sync), flags) }
}

/// IDXGISwapChain1::Present1 replacement.
///
/// # Safety
///
/// Only the game may call this, through the swapchain vtable, with Present1's arguments.
unsafe extern "system" fn present1(
    this: *mut c_void,
    sync: u32,
    flags: u32,
    params: *const c_void,
) -> i32 {
    // SAFETY: `hook_swapchain` stores the original Present1 before it patches the slot.
    let orig: unsafe extern "system" fn(*mut c_void, u32, u32, *const c_void) -> i32 =
        unsafe { core::mem::transmute(ORIG_PRESENT1.load(Ordering::Relaxed)) };
    // SAFETY: We forward the game's arguments and only change the sync interval.
    unsafe { orig(this, sync_interval(sync), flags, params) }
}

/// Hook Present and Present1 of a newly created swapchain. Returns `result` unchanged.
///
/// # Safety
///
/// `swapchain` must hold a live swapchain if `result` reports success.
unsafe fn hook_swapchain(result: i32, swapchain: *mut *mut c_void) -> i32 {
    // Vtable slots of IDXGISwapChain::Present and IDXGISwapChain1::Present1.
    const SLOT_PRESENT: usize = 8;
    const SLOT_PRESENT1: usize = 22;
    // A negative result means the creation failed.
    if result >= 0 {
        // SAFETY: The swapchain is live. DXGI on Windows 10 and DXVK implement every swapchain as
        // IDXGISwapChain1 or later, so the Present1 slot exists too.
        unsafe {
            patch_vtable(
                *swapchain,
                SLOT_PRESENT,
                present as *const () as usize,
                &ORIG_PRESENT,
            );
            patch_vtable(
                *swapchain,
                SLOT_PRESENT1,
                present1 as *const () as usize,
                &ORIG_PRESENT1,
            );
        }
    }
    result
}

/// IDXGIFactory::CreateSwapChain replacement. Hooks the new swapchain and records the game's
/// window.
///
/// # Safety
///
/// Only the game may call this, through the factory vtable, with CreateSwapChain's arguments.
unsafe extern "system" fn create_swapchain(
    this: *mut c_void,
    device: *mut c_void,
    desc: *const c_void,
    swapchain: *mut *mut c_void,
) -> i32 {
    // SAFETY: `hook_factory` stores the original CreateSwapChain before it patches the slot.
    let orig: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const c_void,
        *mut *mut c_void,
    ) -> i32 = unsafe { core::mem::transmute(ORIG_CREATE_SWAPCHAIN.load(Ordering::Relaxed)) };
    // SAFETY: The game passes a valid swapchain description.
    let window = unsafe { (*(desc as *const SwapChainDesc)).output_window };
    GAME_WINDOW.store(window, Ordering::Relaxed);
    // SAFETY: We forward the game's arguments, and `swapchain` holds the new swapchain on success.
    unsafe { hook_swapchain(orig(this, device, desc, swapchain), swapchain) }
}

/// IDXGIFactory2::CreateSwapChainForHwnd replacement. Hooks the new swapchain and records the
/// game's window.
///
/// # Safety
///
/// Only the game may call this, through the factory vtable, with CreateSwapChainForHwnd's
/// arguments.
unsafe extern "system" fn create_swapchain_for_hwnd(
    this: *mut c_void,
    device: *mut c_void,
    hwnd: *mut c_void,
    desc: *const c_void,
    fullscreen_desc: *const c_void,
    output: *mut c_void,
    swapchain: *mut *mut c_void,
) -> i32 {
    // SAFETY: `hook_factory` stores the original CreateSwapChainForHwnd before it patches the slot.
    let orig: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *const c_void,
        *const c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32 =
        unsafe { core::mem::transmute(ORIG_CREATE_SWAPCHAIN_FOR_HWND.load(Ordering::Relaxed)) };
    GAME_WINDOW.store(hwnd as usize, Ordering::Relaxed);
    // SAFETY: We forward the game's arguments, and `swapchain` holds the new swapchain on success.
    unsafe {
        hook_swapchain(
            orig(this, device, hwnd, desc, fullscreen_desc, output, swapchain),
            swapchain,
        )
    }
}

/// Hook the swapchain creation of a newly created factory. Returns `result` unchanged.
///
/// # Safety
///
/// `factory` must hold a live factory if `result` reports success.
unsafe fn hook_factory(result: i32, factory: *mut *mut c_void) -> i32 {
    // Vtable slots of IDXGIFactory::CreateSwapChain and IDXGIFactory2::CreateSwapChainForHwnd.
    const SLOT_CREATE_SWAPCHAIN: usize = 10;
    const SLOT_CREATE_SWAPCHAIN_FOR_HWND: usize = 15;
    // A negative result means the creation failed.
    if result >= 0 {
        // SAFETY: The factory is live. DXGI on Windows 10 and DXVK implement every factory as
        // IDXGIFactory2 or later, so the CreateSwapChainForHwnd slot exists too.
        unsafe {
            patch_vtable(
                *factory,
                SLOT_CREATE_SWAPCHAIN,
                create_swapchain as *const () as usize,
                &ORIG_CREATE_SWAPCHAIN,
            );
            patch_vtable(
                *factory,
                SLOT_CREATE_SWAPCHAIN_FOR_HWND,
                create_swapchain_for_hwnd as *const () as usize,
                &ORIG_CREATE_SWAPCHAIN_FOR_HWND,
            );
        }
    }
    result
}

/// CreateDXGIFactory replacement.
///
/// # Safety
///
/// Only the game may call this, through its import table, with CreateDXGIFactory's arguments.
pub(crate) unsafe extern "system" fn create_factory(
    riid: *const c_void,
    factory: *mut *mut c_void,
) -> i32 {
    // SAFETY: `install` stores the original before the game's entry point runs.
    let orig: unsafe extern "system" fn(*const c_void, *mut *mut c_void) -> i32 =
        unsafe { core::mem::transmute(ORIG_CREATE_FACTORY.load(Ordering::Relaxed)) };
    // SAFETY: We forward the game's arguments, and `factory` holds the new factory on success.
    unsafe { hook_factory(orig(riid, factory), factory) }
}

/// CreateDXGIFactory1 replacement.
///
/// # Safety
///
/// Only the game may call this, through its import table, with CreateDXGIFactory1's arguments.
pub(crate) unsafe extern "system" fn create_factory1(
    riid: *const c_void,
    factory: *mut *mut c_void,
) -> i32 {
    // SAFETY: `install` stores the original before the game's entry point runs.
    let orig: unsafe extern "system" fn(*const c_void, *mut *mut c_void) -> i32 =
        unsafe { core::mem::transmute(ORIG_CREATE_FACTORY1.load(Ordering::Relaxed)) };
    // SAFETY: We forward the game's arguments, and `factory` holds the new factory on success.
    unsafe { hook_factory(orig(riid, factory), factory) }
}
