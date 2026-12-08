//! The one setting Stage Info changes: resize a desktop to the size of the signal
//! it already sends, so the graphics driver no longer scales the picture.
//!
//! Windows only. The change is tested with `CDS_TEST`, applied for the session
//! only, and either kept (saved by Windows) or restored after a confirmation
//! countdown. The output signal itself is never changed.
use crate::model::{Display, Pixels, Rotation};

/// Whether this build can change desktop sizes at all.
pub const SUPPORTED: bool = cfg!(windows);

/// Desktop size that equals the display's active signal, in the desktop's own
/// orientation (portrait outputs swap the axes). `None` when nothing differs
/// or either size is unknown.
pub fn desktop_for_signal(display: &Display) -> Option<Pixels> {
    if !display.differs() {
        return None;
    }
    let signal = display.signal?;
    Some(if display.rotation.is_some_and(Rotation::swaps_axes) {
        Pixels(signal.1, signal.0)
    } else {
        signal
    })
}

/// Why the change cannot be offered for this display, if it cannot.
pub fn unavailable_reason(display: &Display, duplicated: bool) -> Option<&'static str> {
    if display.source.is_none() {
        Some("Windows did not name this output's desktop")
    } else if duplicated {
        Some("This desktop is duplicated on several outputs; change it in Windows display settings")
    } else if display.kind == Some(crate::model::DisplayKind::Virtual) {
        Some("Virtual, remote or wireless outputs are not changed from here")
    } else {
        None
    }
}

/// Plain-language meaning of a `ChangeDisplaySettingsEx` result code.
pub fn change_result(code: i32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        1 => Err("Windows needs a restart to apply this size".into()),
        -2 => Err("The graphics driver does not offer this desktop size for this output".into()),
        -3 => Err("Windows could not save the setting".into()),
        -6 => Err("The output is part of a spanned or dual-view group".into()),
        -1 => Err("The graphics driver refused the change".into()),
        other => Err(format!("Windows refused the change (code {other})")),
    }
}

/// A change in effect for this session, waiting to be kept or restored.
pub struct Applied {
    /// GDI device name, e.g. `\\.\DISPLAY2`.
    pub source: String,
    pub size: Pixels,
    #[cfg(windows)]
    previous: windows::Win32::Graphics::Gdi::DEVMODEW,
    #[cfg(windows)]
    applied: windows::Win32::Graphics::Gdi::DEVMODEW,
}

#[cfg(windows)]
mod native {
    use super::{Applied, change_result};
    use crate::model::Pixels;
    use windows::{
        Win32::Graphics::Gdi::{
            CDS_TEST, CDS_TYPE, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW,
            DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS,
            ENUM_DISPLAY_SETTINGS_FLAGS, EnumDisplaySettingsExW,
        },
        core::PCWSTR,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn change(source: &[u16], mode: &DEVMODEW, flags: CDS_TYPE) -> Result<(), String> {
        // SAFETY: `source` is NUL-terminated and `mode` is a fully initialised
        // DEVMODEW with dmSize set; both outlive the call.
        let code = unsafe {
            ChangeDisplaySettingsExW(PCWSTR(source.as_ptr()), Some(mode), None, flags, None)
        };
        change_result(code.0)
    }

    pub fn apply(source: &str, size: Pixels) -> Result<Applied, String> {
        let name = wide(source);
        let mut current = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: valid NUL-terminated name and a writable DEVMODEW with dmSize.
        let ok = unsafe {
            EnumDisplaySettingsExW(
                PCWSTR(name.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut current,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
        };
        if !ok.as_bool() {
            return Err(format!(
                "Windows did not report the current mode of {source}"
            ));
        }
        let mut wanted = current;
        wanted.dmPelsWidth = size.0;
        wanted.dmPelsHeight = size.1;
        // Keep the refresh rate when the driver accepts it; otherwise let it choose.
        wanted.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        if change(&name, &wanted, CDS_TEST).is_err() {
            wanted.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;
            change(&name, &wanted, CDS_TEST)?;
        }
        // Session only: nothing is saved until the user keeps it.
        change(&name, &wanted, CDS_TYPE(0))?;
        Ok(Applied {
            source: source.to_string(),
            size,
            previous: current,
            applied: wanted,
        })
    }

    pub fn keep(applied: &Applied) -> Result<(), String> {
        change(&wide(&applied.source), &applied.applied, CDS_UPDATEREGISTRY)
    }

    pub fn restore(applied: &Applied) -> Result<(), String> {
        let mut previous = applied.previous;
        previous.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        change(&wide(&applied.source), &previous, CDS_TYPE(0))
    }
}

/// Resize the desktop `source` to `size` for this session. Blocking: the
/// screen may go dark for a moment while the driver switches.
pub fn apply(source: &str, size: Pixels) -> Result<Applied, String> {
    #[cfg(windows)]
    return native::apply(source, size);
    #[cfg(not(windows))]
    {
        let _ = (source, size);
        Err("Changing the desktop size is only available on Windows".into())
    }
}

/// Make the applied size permanent (saved by Windows).
pub fn keep(applied: &Applied) -> Result<(), String> {
    #[cfg(windows)]
    return native::keep(applied);
    #[cfg(not(windows))]
    {
        let _ = applied;
        Err("Changing the desktop size is only available on Windows".into())
    }
}

/// Put back the size that was in effect before [`apply`].
pub fn restore(applied: &Applied) -> Result<(), String> {
    #[cfg(windows)]
    return native::restore(applied);
    #[cfg(not(windows))]
    {
        let _ = applied;
        Err("Changing the desktop size is only available on Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DisplayKind, demo};

    #[test]
    fn target_size_is_the_signal_in_desktop_orientation() {
        let displays = demo().displays.unwrap();
        let mut scaled = displays[0].clone();
        assert!(scaled.differs());
        assert_eq!(desktop_for_signal(&scaled), Some(Pixels(3840, 2160)));
        scaled.rotation = Some(Rotation::Cw90);
        scaled.desktop = Some(Pixels(1080, 1920));
        assert_eq!(desktop_for_signal(&scaled), Some(Pixels(2160, 3840)));
        // Matching outputs need nothing.
        assert_eq!(desktop_for_signal(&displays[1]), None);
    }

    #[test]
    fn unavailable_reasons_and_result_codes_are_readable() {
        let mut display = demo().displays.unwrap()[0].clone();
        assert_eq!(unavailable_reason(&display, false), None);
        assert!(
            unavailable_reason(&display, true)
                .unwrap()
                .contains("duplicated")
        );
        display.kind = Some(DisplayKind::Virtual);
        assert!(
            unavailable_reason(&display, false)
                .unwrap()
                .contains("remote")
        );
        display.source = None;
        assert!(unavailable_reason(&display, false).is_some());
        assert!(change_result(0).is_ok());
        for code in [1, -1, -2, -3, -4, -5, -6] {
            assert!(!change_result(code).unwrap_err().is_empty());
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_refuse_without_touching_anything() {
        const { assert!(!SUPPORTED) };
        let Err(error) = apply("x", Pixels(1, 1)) else {
            panic!("must refuse")
        };
        assert!(error.contains("only available on Windows"));
    }
}
