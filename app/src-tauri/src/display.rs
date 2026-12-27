//! Native pixel size of the built-in display, via CoreGraphics.

use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation_sys::base::{kCFAllocatorDefault, CFRelease, CFTypeRef};
use core_foundation_sys::dictionary::{
    kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks, CFDictionaryCreate, CFDictionaryRef,
};
use core_foundation_sys::number::kCFBooleanTrue;
use core_foundation_sys::string::CFStringRef;
use std::ffi::c_void;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayIsBuiltin(display: u32) -> u32;
    fn CGDisplayCopyAllDisplayModes(display: u32, options: CFDictionaryRef) -> CFArrayRef;
    fn CGDisplayModeGetPixelWidth(mode: *const c_void) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: *const c_void) -> usize;
    fn CGDisplayModeGetIOFlags(mode: *const c_void) -> u32;
    static kCGDisplayShowDuplicateLowResolutionModes: CFStringRef;
}

/// IOGraphicsTypes.h kDisplayModeNativeFlag: the panel's own pixel grid.
const NATIVE_FLAG: u32 = 0x0200_0000;

/// The mode macOS flags as native; failing that, the largest one (scaled HiDPI modes can
/// be larger than the panel, so the flag comes first).
/// None with the lid closed or on a Mac without a built-in screen.
pub fn builtin_native_px() -> Option<(u32, u32)> {
    // SAFETY: CoreGraphics C API; every object we create or copy is released.
    unsafe {
        let mut ids = [0u32; 16];
        let mut n = 0u32;
        if CGGetOnlineDisplayList(16, ids.as_mut_ptr(), &mut n) != 0 {
            return None;
        }
        let id = *ids[..n as usize].iter().find(|&&d| CGDisplayIsBuiltin(d) != 0)?;
        let keys = [kCGDisplayShowDuplicateLowResolutionModes as *const c_void];
        let vals = [kCFBooleanTrue as *const c_void];
        let opts = CFDictionaryCreate(
            kCFAllocatorDefault, keys.as_ptr(), vals.as_ptr(), 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks,
        );
        let modes = CGDisplayCopyAllDisplayModes(id, opts);
        CFRelease(opts as CFTypeRef);
        if modes.is_null() {
            return None;
        }
        let all: Vec<_> = (0..CFArrayGetCount(modes))
            .map(|i| {
                let m = CFArrayGetValueAtIndex(modes, i);
                (CGDisplayModeGetIOFlags(m) & NATIVE_FLAG != 0, CGDisplayModeGetPixelWidth(m) as u32, CGDisplayModeGetPixelHeight(m) as u32)
            })
            .collect();
        let largest = |native_only: bool| {
            all.iter().filter(|m| m.0 || !native_only).map(|&(_, w, h)| (w, h)).max_by_key(|&(w, h)| w as u64 * h as u64)
        };
        let best = largest(true).or_else(|| largest(false));
        CFRelease(modes as CFTypeRef);
        best
    }
}
