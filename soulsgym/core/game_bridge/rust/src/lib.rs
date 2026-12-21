//! SoulsGym game bridge for Dark Souls III and Elden Ring. Works on native Windows and under
//! Proton/Wine. Both games share the engine code we hook, so only their draw tasks are specialized.
//!
//! The bridge is a DLL that we inject into the game. It allows us to use a virtual gamepad to
//! control the game, to step through the game one tick at a time, and to call game functions. We
//! communicate with the bridge via TCP sockets.
//!
//! Stepping tick by tick is enabled by a barrier hooked into the frame pacing code. It holds the
//! game's main thread between ticks until we allow it to proceed. In this step mode, the main
//! thread sees a fake clock that advances by exactly one tick per pass of the game loop. This
//! allows us to step at maximum speed without triggering the frame limiter.
//!
//! We can also skip rendering for ticks by bypassing the game's draw task groups. Avoiding
//! unnecessary rendering increases the speed at which we can step through the game. We also disable
//! vsync to not get limited by the display's refresh rate.
//!
//! Loading: as a dinput8.dll proxy at game launch. Wine needs a DLL override for it. Real dinput8
//! exports are forwarded to a copy of the original DLL named dinput8_hook.dll. Loading has to
//! happen before the game's entry point. First, we must disable the anti-tamper software before it
//! can start, and second we must load our virtual gamepad.
//!
//! In general, this whole hack is highly unsafe. This is expected, we are patching a live process's
//! memory after all.

mod clock;
mod dinput;
mod draw;
mod dxgi;
mod focus;
mod gamepad;
mod patch;
mod server;
mod stepper;

use anyhow::{Context, Result, ensure};
use core::ffi::c_void;
use ilhook::x64::HookType;
use std::sync::atomic::Ordering;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Performance::QueryPerformanceFrequency;

use clock::{ORIG_QPC, TICK_QPC, TICK_RATE, query_performance_counter};
use dinput::{ORIG_DIRECT_INPUT8_CREATE, direct_input8_create};
use draw::{DRAW_GROUPS, GAME_DRAW_GROUPS, TASK_EXECUTE_PATTERN, execute_task};
use dxgi::{ORIG_CREATE_FACTORY, ORIG_CREATE_FACTORY1, create_factory, create_factory1};
use focus::{get_active_window, get_foreground_window};
use gamepad::xinput_get_state;
use patch::{ImportId, hook_code, patch_iat};
use server::control_server;
use stepper::{BARRIER_PATTERN, tick_barrier};

/// Install all hooks.
///
/// # Safety
///
/// Must run once, in the game's process, before the game's entry point.
unsafe fn install() -> Result<()> {
    // Calling with null gets the base of the current process's main module, which is the game
    // SAFETY: A null name is valid.
    let base = unsafe { GetModuleHandleW(core::ptr::null()) } as usize;
    // Set the clock tick rate in QPC counts
    let mut freq: i64 = 0;
    // SAFETY: `freq` is a valid output.
    unsafe { QueryPerformanceFrequency(&mut freq) }; // Check what the tick rate per second is
    // Round up how many QPC counts we need per game tick. We cannot use div_ceil because it doesn't
    // yet support signed ints.
    TICK_QPC.store((freq + TICK_RATE - 1) / TICK_RATE, Ordering::Relaxed);
    // Find out the game name and use it to configure the hooks we install.
    let exe = std::env::current_exe()?;
    let exe = exe
        .file_name()
        .context("game path has no file name")?
        .to_string_lossy();
    let (_, groups) = DRAW_GROUPS
        .iter()
        .find(|(name, _)| exe.eq_ignore_ascii_case(name))
        .with_context(|| format!("unknown game {exe}"))?;
    ensure!(
        GAME_DRAW_GROUPS.set(groups).is_ok(),
        "draw groups are already set"
    );
    // SAFETY: `base` is the loaded game, each replacement has the signature of what it replaces,
    // and the patterns match the code the hook callbacks are written for. We run once before the
    // game's entry point, so no game thread uses the patched code yet.
    unsafe {
        let orig = patch_iat(
            base,
            "KERNEL32.dll",
            ImportId::Name("QueryPerformanceCounter"),
            query_performance_counter as *const () as usize,
        )?;
        ORIG_QPC.store(orig, Ordering::Relaxed); // Save the original for later use
        // Dark Souls uses 1.3, Elden Ring uses 1.4.
        let xinput_get_state = xinput_get_state as *const () as usize;
        // XInputGetState is imported by ordinal
        patch_iat(
            base,
            "XINPUT1_3.dll",
            ImportId::Ordinal(2),
            xinput_get_state,
        )
        .or_else(|_| {
            patch_iat(
                base,
                "XINPUT1_4.dll",
                ImportId::Ordinal(2),
                xinput_get_state,
            )
        })?;
        // Report the game's window as focused in step mode.
        patch_iat(
            base,
            "USER32.dll",
            ImportId::Name("GetForegroundWindow"),
            get_foreground_window as *const () as usize,
        )?;
        patch_iat(
            base,
            "USER32.dll",
            ImportId::Name("GetActiveWindow"),
            get_active_window as *const () as usize,
        )?;
        // Silence the mouse and keyboard in step mode.
        let orig = patch_iat(
            base,
            "DINPUT8.dll",
            ImportId::Name("DirectInput8Create"),
            direct_input8_create as *const () as usize,
        )?;
        ORIG_DIRECT_INPUT8_CREATE.store(orig, Ordering::Relaxed);
        // Present the frame without vertical sync in step mode. Present is not imported, its
        // swapchain is created by a factory. So we hook the imported factory constructors and
        // patch each created object down to Present. There are two possible factories.
        let factory = patch_iat(
            base,
            "dxgi.dll",
            ImportId::Name("CreateDXGIFactory"),
            create_factory as *const () as usize,
        )
        .map(|orig| ORIG_CREATE_FACTORY.store(orig, Ordering::Relaxed));
        let factory1 = patch_iat(
            base,
            "dxgi.dll",
            ImportId::Name("CreateDXGIFactory1"),
            create_factory1 as *const () as usize,
        )
        .map(|orig| ORIG_CREATE_FACTORY1.store(orig, Ordering::Relaxed));
        factory.or(factory1)?;
        // Barrier and task execute are the game's own functions, not imports, so we hook their
        // machine code directly.
        hook_code(base, BARRIER_PATTERN, HookType::JmpBack(tick_barrier))
            .context("tick barrier")?;
        hook_code(base, TASK_EXECUTE_PATTERN, HookType::Retn(execute_task))
            .context("task execute")?;
    }
    Ok(())
}

// SAFETY: No other symbol in the DLL is named DllMain.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_hinst: isize, reason: u32, _reserved: *mut c_void) -> i32 {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        // Disabling Arxan hooks the game's entry point. The callback that installs our hooks runs
        // once Arxan is disabled. The control server then reports the outcome.
        // SAFETY: Process attach happens once, and dearxan calls back before the game's entry
        // point runs, as `install` requires.
        unsafe {
            dearxan::disabler::neuter_arxan(|result| {
                let result = result.context("disabling Arxan").and_then(|_| install());
                std::thread::spawn(move || control_server(result));
            });
        }
    }
    1
}
