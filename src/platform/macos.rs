//! macOS displays through public CoreGraphics calls. The values are copied
//! into [`RawMacDisplay`] records; [`display_from_mac`] translates them.
//! macOS does not report the signal sent to a screen, so it stays unknown.
use super::classify::{RawMacDisplay, display_from_mac, sort_displays};
use crate::model::Display;
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

type Mode = *const c_void;

/// `kDisplayModeNativeFlag` from IOGraphicsTypes.h.
const NATIVE_FLAG: u32 = 0x0200_0000;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayCopyDisplayMode(display: u32) -> Mode;
    fn CGDisplayCopyAllDisplayModes(display: u32, options: *const c_void) -> *const c_void;
    fn CGDisplayModeGetWidth(mode: Mode) -> usize;
    fn CGDisplayModeGetHeight(mode: Mode) -> usize;
    fn CGDisplayModeGetPixelWidth(mode: Mode) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: Mode) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: Mode) -> f64;
    fn CGDisplayModeGetIOFlags(mode: Mode) -> u32;
    fn CGDisplayModeRelease(mode: Mode);
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGDisplayIsMain(display: u32) -> u32;
    fn CGDisplayIsBuiltin(display: u32) -> u32;
    fn CGDisplayRotation(display: u32) -> f64;
    fn CGDisplayMirrorsDisplay(display: u32) -> u32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFRelease(object: *const c_void);
}

/// Pixel size of the mode CoreGraphics flags as native, if any.
fn native_pixels(display: u32) -> Option<(usize, usize)> {
    // SAFETY: a null options dictionary is allowed; the array is released below
    // and its modes are only borrowed while it is alive.
    unsafe {
        let modes = CGDisplayCopyAllDisplayModes(display, std::ptr::null());
        if modes.is_null() {
            return None;
        }
        let found = (0..CFArrayGetCount(modes))
            .map(|index| CFArrayGetValueAtIndex(modes, index))
            .find(|mode| !mode.is_null() && CGDisplayModeGetIOFlags(*mode) & NATIVE_FLAG != 0)
            .map(|mode| {
                (
                    CGDisplayModeGetPixelWidth(mode),
                    CGDisplayModeGetPixelHeight(mode),
                )
            });
        CFRelease(modes);
        found
    }
}

fn read(display: u32) -> RawMacDisplay {
    // SAFETY: plain queries on a display id from CGGetActiveDisplayList; the
    // copied mode is released after use.
    unsafe {
        let bounds = CGDisplayBounds(display);
        let mut raw = RawMacDisplay {
            id: display,
            mirrors: CGDisplayMirrorsDisplay(display),
            main: CGDisplayIsMain(display) != 0,
            builtin: CGDisplayIsBuiltin(display) != 0,
            origin: (bounds.origin.x, bounds.origin.y),
            rotation: CGDisplayRotation(display),
            native: native_pixels(display),
            ..RawMacDisplay::default()
        };
        let mode = CGDisplayCopyDisplayMode(display);
        if !mode.is_null() {
            raw.points = (CGDisplayModeGetWidth(mode), CGDisplayModeGetHeight(mode));
            raw.pixels = (
                CGDisplayModeGetPixelWidth(mode),
                CGDisplayModeGetPixelHeight(mode),
            );
            raw.refresh_hz = CGDisplayModeGetRefreshRate(mode);
            CGDisplayModeRelease(mode);
        }
        raw
    }
}

pub fn active_displays() -> Result<Vec<Display>, String> {
    let mut ids = [0u32; 32];
    let mut count = 0u32;
    // SAFETY: `ids` holds 32 entries, as passed.
    let error = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    if error != 0 {
        return Err(format!(
            "CoreGraphics did not list the displays (error {error})"
        ));
    }
    let mut displays: Vec<Display> = ids
        .iter()
        .take(count as usize)
        .enumerate()
        .map(|(index, id)| display_from_mac(index, &read(*id)))
        .collect();
    if displays.is_empty() {
        return Err("macOS reported no active displays".into());
    }
    sort_displays(&mut displays);
    Ok(displays)
}
