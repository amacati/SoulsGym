//! Pattern search, IAT, vtable and code patching.

use anyhow::{Context, Result, bail, ensure};
use core::ffi::c_void;
use ilhook::x64::{CallbackOption, HookFlags, HookType, Hooker};
use pelite::pe64::imports::Import;
use pelite::pe64::{Pe, PeView, Va};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};

/// Replace slot `index` of a COM object's vtable with `new_fn`, keeping the original in `orig`.
/// Objects of one class share their vtable, so this hooks the method for all of them.
///
/// # Safety
///
/// `object` must point to a live COM object whose vtable has slot `index`, and `new_fn` must have
/// the signature of the method in that slot.
pub(crate) unsafe fn patch_vtable(
    object: *mut c_void,
    index: usize,
    new_fn: usize,
    orig: &AtomicUsize,
) {
    // SAFETY: A COM object starts with its vtable pointer, and the caller guarantees slot `index`.
    let slot = unsafe { (*(object as *const *mut usize)).add(index) };
    // SAFETY: `slot` points into the vtable.
    if unsafe { *slot } == new_fn {
        return; // Prevent double patching, which would overwrite the original function pointer.
    }
    // Change the vtable to writable, store the original, overwrite it with the new one, and restore
    // the protection.
    let mut protect = 0;
    // SAFETY: Not guaranteed. The write could race, but we have no lock for the vtable, so we
    // cannot prevent it. We patch before the game sees the object though, so nothing calls it yet.
    unsafe {
        VirtualProtect(slot as _, 8, PAGE_EXECUTE_READWRITE, &mut protect);
        orig.store(*slot, Ordering::Relaxed);
        *slot = new_fn;
        VirtualProtect(slot as _, 8, protect, &mut protect);
    }
}

/// Return the address of the only match of `pattern` in the module at `base`, `None` matches any
/// byte. Fails if the pattern matches zero or multiple times.
///
/// # Safety
///
/// `base` must be the base address of a loaded module whose whole image is readable.
unsafe fn find_unique(base: usize, pattern: &[Option<u8>]) -> Result<usize> {
    // SAFETY: `base` is a loaded module, guaranteed by the caller.
    let view = unsafe { PeView::module(base as *const u8) };
    let size = view.optional_header().SizeOfImage as usize;
    // SAFETY: The loaded image spans `SizeOfImage` readable bytes from `base`.
    let image = unsafe { std::slice::from_raw_parts(base as *const u8, size) };
    // Find the offsets of all matches of `pattern` in the image
    let mut hits = image
        .windows(pattern.len())
        .enumerate()
        .filter(|(_, w)| {
            w.iter()
                .zip(pattern)
                .all(|(b, p)| p.is_none_or(|p| *b == p))
        })
        .map(|(i, _)| base + i);
    let first = hits.next().context("pattern not found")?;
    let rest = hits.count();
    ensure!(rest == 0, "pattern matched {} times", rest + 1);
    Ok(first)
}

/// Identifier of an imported function, either its name or its ordinal number.
#[derive(Debug)]
pub(crate) enum ImportId {
    Name(&'static str),
    Ordinal(u16),
}

/// Rewrite the IAT slot of `import_id` from `dll_name` in module `base` to `new_fn` and return the
/// original.
///
/// # Safety
///
/// `base` must be the base address of a loaded module, and `new_fn` must have the signature of the
/// imported function.
pub(crate) unsafe fn patch_iat(
    base: usize,
    dll_name: &str,
    import_id: ImportId,
    new_fn: usize,
) -> Result<usize> {
    // SAFETY: `base` is a loaded module, guaranteed by the caller.
    let view = unsafe { PeView::module(base as *const u8) };
    for desc in view.imports()? {
        let dll: &[u8] = desc.dll_name()?;
        if !dll.eq_ignore_ascii_case(dll_name.as_bytes()) {
            continue;
        }
        // Zip Import Name Table and Import Address Table, check for the ID, and replace the old
        // function pointer with the new one if we found it.
        for (import, slot) in desc.int()?.zip(desc.iat()?) {
            let found = match (import, &import_id) {
                (Ok(Import::ByName { name, .. }), ImportId::Name(id_name)) => {
                    &**name == id_name.as_bytes()
                }
                (Ok(Import::ByOrdinal { ord }), ImportId::Ordinal(id_ordinal)) => {
                    ord == *id_ordinal
                }
                _ => false,
            };
            if !found {
                continue;
            }
            // pelite gives us a read-only reference to the slot. We take its address and create
            // a new pointer from it, which allows writing.
            let slot: *mut u64 = core::ptr::with_exposed_provenance_mut(slot as *const Va as usize);
            // SAFETY: `slot` is an IAT entry of the loaded module.
            let orig = unsafe { *slot } as usize;
            let mut old: u32 = 0;
            // SAFETY: We patch before the game's entry point runs, so no game thread calls through
            // the IAT yet.
            unsafe {
                VirtualProtect(slot as *const c_void, 8, PAGE_EXECUTE_READWRITE, &mut old);
                *slot = new_fn as u64;
                VirtualProtect(slot as *const c_void, 8, old, &mut old);
            }
            return Ok(orig);
        }
    }
    bail!("{dll_name} has no import {import_id:?}")
}

/// Install an ilhook code hook at the only match of `pattern`.
///
/// # Safety
///
/// `base` must be the base address of a loaded module, and `hook_type`'s callback must be valid at
/// the code `pattern` matches.
pub(crate) unsafe fn hook_code(
    base: usize,
    pattern: &[Option<u8>],
    hook_type: HookType,
) -> Result<()> {
    // SAFETY: `base` is a loaded module, guaranteed by the caller.
    let addr = unsafe { find_unique(base, pattern) }?;
    // SAFETY: `addr` is the matched code, for which the caller guarantees the callback.
    let hook = unsafe {
        Hooker::new(addr, hook_type, CallbackOption::None, 0, HookFlags::empty()).hook()
    }?;
    std::mem::forget(hook); // The hook stays installed for the lifetime of the process.
    Ok(())
}
