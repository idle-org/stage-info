//! The one setting Stage Info changes: make an output send its desktop's own
//! size, so the graphics driver no longer scales the picture to a bigger or
//! smaller signal ("Match signal to desktop").
//!
//! Windows only. Two ways are tried, each for the session only and each
//! checked against what the driver really sends:
//!
//! 1. the output's own mode set again with "no driver scaling"
//!    (`ChangeDisplaySettingsEx`, `DMDFO_DEFAULT`, tested with `CDS_TEST`):
//!    the way the Windows and driver control panels do it;
//! 2. the display configuration with identity scaling and the target mode
//!    left to Windows, validated with `SDC_VALIDATE`.
//!
//! The change is then kept (saved by Windows) or restored after a
//! confirmation countdown. The desktop size never changes.
use crate::model::{Display, Pixels, Rotation};

/// Whether this build can change output signals at all.
pub const SUPPORTED: bool = cfg!(windows);

/// `DISPLAYCONFIG_PATH_MODE_IDX_INVALID`: a path without that mode.
pub const MODE_IDX_INVALID: u32 = u32::MAX;

/// Signal size that equals the display's desktop, in the signal's own
/// orientation (portrait outputs swap the axes). `None` when nothing differs
/// or either size is unknown.
pub fn signal_for_desktop(display: &Display) -> Option<Pixels> {
    if !display.differs() {
        return None;
    }
    let desktop = display.desktop?;
    Some(if display.rotation.is_some_and(Rotation::swaps_axes) {
        Pixels(desktop.1, desktop.0)
    } else {
        desktop
    })
}

/// Desktop size (in the signal's orientation) of an output that already
/// sends it, for "Let the driver scale" (the reverse change). `None` when the
/// signal differs or either size is unknown.
pub fn scaling_offer(display: &Display) -> Option<Pixels> {
    if !display.matches() {
        return None;
    }
    display.signal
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

/// Plain-language meaning of a `SetDisplayConfig` result code.
pub fn set_config_result(code: i32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        5 => {
            Err("Windows refused access to the display settings (locked or remote session)".into())
        }
        31 => Err("The graphics driver could not switch the output".into()),
        50 => Err("This graphics driver does not support changing the output this way".into()),
        87 => Err("The screen or graphics driver does not offer this signal size".into()),
        1610 => Err("Windows could not build a working display layout with this signal".into()),
        other => Err(format!("Windows refused the change (code {other})")),
    }
}

/// Windows' GDI device name for a display's `source` as Stage Info shows it
/// (`DISPLAY2` becomes `\\.\DISPLAY2`; a full name stays as it is).
pub fn gdi_device_name(source: &str) -> String {
    let short = source.trim_start_matches(r"\\.\");
    format!(r"\\.\{short}")
}

/// Whether two GDI device names, short or full, name the same desktop.
pub fn same_source(a: &str, b: &str) -> bool {
    gdi_device_name(a).eq_ignore_ascii_case(&gdi_device_name(b))
}

/// Plain-language meaning of a `ChangeDisplaySettingsEx` result code.
pub fn change_settings_result(code: i32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        1 => Err("Windows would need a restart for this signal".into()),
        -2 => Err("The screen or graphics driver does not offer this signal size".into()),
        -3 | -1 => Err("The graphics driver could not switch the output".into()),
        -4 | -5 => Err("Windows rejected the request".into()),
        -6 => Err("This output is part of a spanned (dual view) desktop".into()),
        other => Err(format!("Windows refused the change (code {other})")),
    }
}

/// A mode index after the mode at `removed` is taken out of the mode list:
/// that mode becomes "none", later modes move down by one.
pub fn reindex(index: u32, removed: u32) -> u32 {
    if index == MODE_IDX_INVALID || index < removed {
        index
    } else if index == removed {
        MODE_IDX_INVALID
    } else {
        index - 1
    }
}

/// A change in effect for this session, waiting to be kept or restored.
pub struct Applied {
    /// GDI device name, e.g. `\\.\DISPLAY2`.
    pub source: String,
    /// The signal now sent.
    pub size: Pixels,
    #[cfg(windows)]
    previous: super::windows::Config,
    #[cfg(windows)]
    applied: super::windows::Config,
    /// The output's mode before and after, when the change was made by
    /// turning driver scaling off: kept and restored the same way.
    #[cfg(windows)]
    modes: Option<native::Modes>,
}

/// How long the driver may take to switch before the signal is judged
/// unchanged: some switch (and report it) a second or two after the call.
pub const SETTLE: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(windows)]
mod native {
    use super::{
        Applied, MODE_IDX_INVALID, change_settings_result, gdi_device_name, reindex, same_source,
        set_config_result,
    };
    use crate::{
        model::Pixels,
        platform::windows::{Config, query_display_config, source_name},
    };
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_RATIONAL,
        DISPLAYCONFIG_SCALING_IDENTITY, SDC_ALLOW_CHANGES, SDC_APPLY, SDC_SAVE_TO_DATABASE,
        SDC_USE_DATABASE_CURRENT, SDC_USE_SUPPLIED_DISPLAY_CONFIG, SDC_VALIDATE,
        SET_DISPLAY_CONFIG_FLAGS, SetDisplayConfig,
    };
    use windows::Win32::Graphics::Gdi::{
        CDS_RESET, CDS_TEST, CDS_TYPE, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW,
        DM_DISPLAYFIXEDOUTPUT, DMDFO_DEFAULT, DMDFO_STRETCH, ENUM_CURRENT_SETTINGS,
        EnumDisplaySettingsW,
    };
    use windows::core::PCWSTR;

    /// Way 1: set the output's current mode again, asking the driver not to
    /// scale (`DMDFO_DEFAULT`), so it sends the desktop size itself.
    /// An output's mode before and after "driver scaling off".
    #[derive(Clone, Copy)]
    pub struct Modes {
        before: DEVMODEW,
        after: DEVMODEW,
    }

    fn device_name(source: &str) -> Vec<u16> {
        gdi_device_name(source)
            .encode_utf16()
            .chain(Some(0))
            .collect()
    }

    /// Set `mode` (or, with `None`, the mode Windows has saved) on `source`.
    fn change_mode(source: &str, mode: Option<&DEVMODEW>, flags: CDS_TYPE) -> Result<(), String> {
        let name = device_name(source);
        // SAFETY: `name` is NUL-terminated and outlives the call; `mode`, when
        // given, is a DEVMODEW read from Windows; no window or parameter.
        let code = unsafe {
            ChangeDisplaySettingsExW(
                PCWSTR(name.as_ptr()),
                mode.map(std::ptr::from_ref),
                None,
                flags,
                None,
            )
        };
        change_settings_result(code.0)
    }

    fn fixed_output_mode(source: &str, scaled: bool) -> Result<Modes, String> {
        let name = device_name(source);
        let device = PCWSTR(name.as_ptr());
        let mut mode = DEVMODEW {
            dmSize: u16::try_from(std::mem::size_of::<DEVMODEW>()).unwrap_or(u16::MAX),
            ..Default::default()
        };
        // SAFETY: `name` is NUL-terminated and outlives the call; `mode` is a
        // writable DEVMODEW whose dmSize is set.
        if !unsafe { EnumDisplaySettingsW(device, ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool() {
            return Err(format!("Windows did not report the mode of {source}"));
        }
        let before = mode;
        // Only the scaling choice changes: size, rate, position stay.
        mode.dmFields |= DM_DISPLAYFIXEDOUTPUT;
        // Display devices use the display (second) variant of the union.
        mode.Anonymous1.Anonymous2.dmDisplayFixedOutput =
            if scaled { DMDFO_STRETCH } else { DMDFO_DEFAULT };
        // Without CDS_UPDATEREGISTRY the change lasts for this session only.
        for flags in [CDS_TEST, CDS_TYPE(0) | CDS_RESET] {
            change_mode(source, Some(&mode), flags)?;
        }
        Ok(Modes {
            before,
            after: mode,
        })
    }

    fn set(config: &Config, flags: SET_DISPLAY_CONFIG_FLAGS) -> Result<(), String> {
        // SAFETY: both slices come from QueryDisplayConfig (possibly edited
        // consistently) and outlive the call.
        let code = unsafe {
            SetDisplayConfig(
                Some(&config.0),
                Some(&config.1),
                flags | SDC_USE_SUPPLIED_DISPLAY_CONFIG,
            )
        };
        set_config_result(code)
    }

    /// The only active path showing the desktop `source`.
    fn path_of(config: &Config, source: &str) -> Result<usize, String> {
        let found: Vec<usize> = config
            .0
            .iter()
            .enumerate()
            .filter(|(_, path)| {
                source_name(path.sourceInfo.adapterId, path.sourceInfo.id)
                    .is_some_and(|name| same_source(&name, source))
            })
            .map(|(index, _)| index)
            .collect();
        match found.as_slice() {
            [one] => Ok(*one),
            [] => Err(format!("{source} is no longer an active output")),
            _ => Err("This desktop is duplicated on several outputs".into()),
        }
    }

    /// Active pixels the path's target mode sends.
    fn signal_of(config: &Config, index: usize) -> Option<Pixels> {
        let path = config.0.get(index)?;
        // SAFETY: without QDC_VIRTUAL_MODE_AWARE the union holds a plain index.
        let target = unsafe { path.targetInfo.Anonymous.modeInfoIdx };
        let mode = config.1.get(usize::try_from(target).ok()?)?;
        if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_TARGET {
            return None;
        }
        // SAFETY: the info type says this is a target mode.
        let size = unsafe { mode.Anonymous.targetMode }
            .targetVideoSignalInfo
            .activeSize;
        Some(Pixels(size.cx, size.cy))
    }

    /// The same configuration with identity scaling on one path and its
    /// target mode removed, so Windows picks a signal of the desktop's size.
    fn identity_config(config: &Config, index: usize, keep_rate: bool) -> Config {
        let (mut paths, mut modes) = config.clone();
        // SAFETY: plain indices, as in `signal_of`.
        let target = unsafe { paths[index].targetInfo.Anonymous.modeInfoIdx };
        if target != MODE_IDX_INVALID && (target as usize) < modes.len() {
            modes.remove(target as usize);
            for path in &mut paths {
                // SAFETY: reading the plain-index view written by Windows.
                let (source, old) = unsafe {
                    (
                        path.sourceInfo.Anonymous.modeInfoIdx,
                        path.targetInfo.Anonymous.modeInfoIdx,
                    )
                };
                path.sourceInfo.Anonymous.modeInfoIdx = reindex(source, target);
                path.targetInfo.Anonymous.modeInfoIdx = reindex(old, target);
            }
        }
        paths[index].targetInfo.scaling = DISPLAYCONFIG_SCALING_IDENTITY;
        if !keep_rate {
            paths[index].targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL::default();
        }
        (paths, modes)
    }

    /// Way 2: identity scaling with the target mode left to Windows.
    fn identity_path(previous: &Config, index: usize) -> Result<(), String> {
        // Keep the refresh rate when Windows accepts it; otherwise let it choose.
        let mut refusal = String::new();
        for keep_rate in [true, false] {
            let candidate = identity_config(previous, index, keep_rate);
            match set(&candidate, SDC_VALIDATE | SDC_ALLOW_CHANGES) {
                // Session only: nothing is saved until the user keeps it.
                Ok(()) => return set(&candidate, SDC_APPLY | SDC_ALLOW_CHANGES),
                Err(error) => refusal = error,
            }
        }
        Err(refusal)
    }

    /// The configuration now in effect, if `source` sends `size`; otherwise
    /// what it sends.
    /// Waits up to [`super::SETTLE`] for the driver to finish switching.
    fn sends(source: &str, size: Pixels) -> Result<Config, Option<Pixels>> {
        sends_where(source, |sent| sent == Some(size)).map(|(config, _)| config)
    }

    /// Like [`sends`], for any wanted signal; returns the layout and signal.
    fn sends_where(
        source: &str,
        wanted: impl Fn(Option<Pixels>) -> bool,
    ) -> Result<(Config, Pixels), Option<Pixels>> {
        let started = std::time::Instant::now();
        loop {
            let now = query_display_config().ok();
            let sent = now.as_ref().and_then(|config| {
                path_of(config, source)
                    .ok()
                    .and_then(|index| signal_of(config, index))
            });
            match (now, sent) {
                (Some(now), Some(sent)) if wanted(Some(sent)) => return Ok((now, sent)),
                _ if started.elapsed() >= super::SETTLE => return Err(sent),
                _ => std::thread::sleep(std::time::Duration::from_millis(250)),
            }
        }
    }

    /// Put the previous mode and layout back. The mode first: re-applying
    /// the layout alone does not undo "driver scaling off".
    fn put_back(source: &str, previous: &Config, modes: Option<&Modes>) -> Result<(), String> {
        let mode = modes.map(|modes| {
            change_mode(source, Some(&modes.before), CDS_TYPE(0) | CDS_RESET)
                // Nothing was saved, so Windows' saved mode is the previous one.
                .or_else(|_| change_mode(source, None, CDS_TYPE(0)))
        });
        let layout = restore_config(previous);
        match (mode, layout) {
            (Some(Ok(())), _) | (None, Ok(())) => Ok(()),
            (Some(Err(error)), _) | (None, Err(error)) => Err(error),
        }
    }

    /// The reverse change: driver scaling on (`DMDFO_STRETCH`), so the
    /// driver sends the screen's own mode and scales the desktop to it.
    pub fn scale(source: &str, desktop: Pixels) -> Result<Applied, String> {
        let previous = query_display_config()?;
        path_of(&previous, source)?;
        let modes = fixed_output_mode(source, true)?;
        match sends_where(source, |sent| sent.is_some_and(|s| s != desktop)) {
            Ok((applied, size)) => Ok(Applied {
                source: source.to_string(),
                size,
                previous,
                applied,
                modes: Some(modes),
            }),
            Err(_) => {
                let put = put_back(source, &previous, Some(&modes));
                Err(format!(
                    "the graphics driver still sends {desktop}: this screen's own mode is \
                     probably that size, so there is nothing to scale{}",
                    if put.is_ok() {
                        ""
                    } else {
                        "; check Windows display settings"
                    }
                ))
            }
        }
    }

    pub fn apply(source: &str, size: Pixels) -> Result<Applied, String> {
        let previous = query_display_config()?;
        let index = path_of(&previous, source)?;
        let mut outcomes = Vec::new();
        for way in ["driver scaling off", "identity path"] {
            let attempt = if way == "driver scaling off" {
                fixed_output_mode(source, false).map(Some)
            } else {
                identity_path(&previous, index).map(|()| None)
            };
            let outcome = match attempt {
                Err(error) => error,
                Ok(modes) => match sends(source, size) {
                    Ok(applied) => {
                        return Ok(Applied {
                            source: source.to_string(),
                            size,
                            previous,
                            applied,
                            modes,
                        });
                    }
                    Err(sent) => {
                        // Put the previous signal back before the next way.
                        let _ = put_back(source, &previous, modes.as_ref());
                        let what = sent.map_or_else(|| "an unknown size".into(), |s| s.to_string());
                        format!("the graphics driver still sends {what}")
                    }
                },
            };
            outcomes.push(format!("{way}: {outcome}"));
        }
        let put_back = match sends(source, signal_of(&previous, index).unwrap_or(size)) {
            Ok(_) => "the previous signal is in place",
            Err(_) => "check Windows display settings",
        };
        Err(format!(
            "could not make the output send {size} ({}); {put_back}",
            outcomes.join("; ")
        ))
    }

    fn restore_config(previous: &Config) -> Result<(), String> {
        set(previous, SDC_APPLY | SDC_ALLOW_CHANGES).or_else(|error| {
            // Nothing was saved, so Windows' own stored layout is the previous one.
            // SAFETY: no arrays are passed with SDC_USE_DATABASE_CURRENT.
            let code =
                unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_USE_DATABASE_CURRENT) };
            set_config_result(code).map_err(|_| error)
        })
    }

    pub fn keep(applied: &Applied) -> Result<(), String> {
        match &applied.modes {
            // Saved the way it was made: the mode with driver scaling off.
            Some(modes) => change_mode(&applied.source, Some(&modes.after), CDS_UPDATEREGISTRY),
            None => set(&applied.applied, SDC_APPLY | SDC_SAVE_TO_DATABASE),
        }
    }

    pub fn restore(applied: &Applied) -> Result<(), String> {
        put_back(&applied.source, &applied.previous, applied.modes.as_ref())
    }
}

#[cfg(not(windows))]
const ONLY_WINDOWS: &str = "Changing the output signal is only available on Windows";

/// Make the output showing desktop `source` send `size` for this session.
/// Blocking: the screen may go dark for a moment while the driver switches.
pub fn apply(source: &str, size: Pixels) -> Result<Applied, String> {
    #[cfg(windows)]
    return native::apply(source, size);
    #[cfg(not(windows))]
    {
        let _ = (source, size);
        Err(ONLY_WINDOWS.into())
    }
}

/// The reverse of [`apply`]: let the graphics driver scale the desktop to the
/// screen's own mode again, for this session. `desktop` is the desktop size
/// in the signal's orientation (the signal it sends now). Blocking.
pub fn scale(source: &str, desktop: Pixels) -> Result<Applied, String> {
    #[cfg(windows)]
    return native::scale(source, desktop);
    #[cfg(not(windows))]
    {
        let _ = (source, desktop);
        Err(ONLY_WINDOWS.into())
    }
}

/// Make the applied signal permanent (saved by Windows).
pub fn keep(applied: &Applied) -> Result<(), String> {
    #[cfg(windows)]
    return native::keep(applied);
    #[cfg(not(windows))]
    {
        let _ = applied;
        Err(ONLY_WINDOWS.into())
    }
}

/// Put back the layout that was in effect before [`apply`].
pub fn restore(applied: &Applied) -> Result<(), String> {
    #[cfg(windows)]
    return native::restore(applied);
    #[cfg(not(windows))]
    {
        let _ = applied;
        Err(ONLY_WINDOWS.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DisplayKind, demo};

    #[test]
    fn target_signal_is_the_desktop_in_signal_orientation() {
        let displays = demo().displays.unwrap();
        let mut scaled = displays[0].clone();
        assert!(scaled.differs());
        assert_eq!(signal_for_desktop(&scaled), Some(Pixels(1920, 1080)));
        scaled.rotation = Some(Rotation::Cw90);
        scaled.desktop = Some(Pixels(1080, 1920));
        assert_eq!(signal_for_desktop(&scaled), Some(Pixels(1920, 1080)));
        // Matching outputs need nothing.
        assert_eq!(signal_for_desktop(&displays[1]), None);
    }

    #[test]
    fn removing_a_mode_reindexes_the_others() {
        assert_eq!(reindex(3, 5), 3);
        assert_eq!(reindex(5, 5), MODE_IDX_INVALID);
        assert_eq!(reindex(6, 5), 5);
        assert_eq!(reindex(MODE_IDX_INVALID, 5), MODE_IDX_INVALID);
    }

    #[test]
    fn shown_source_names_find_windows_device_names() {
        assert_eq!(gdi_device_name("DISPLAY2"), r"\\.\DISPLAY2");
        assert_eq!(gdi_device_name(r"\\.\DISPLAY2"), r"\\.\DISPLAY2");
        assert!(same_source(r"\\.\DISPLAY2", "display2"));
        assert!(!same_source(r"\\.\DISPLAY12", "DISPLAY1"));
        // What the Displays tab shows is what Match signal is given.
        let raw = crate::platform::classify::RawPath {
            source_name: Some(r"\\.\DISPLAY3".into()),
            ..Default::default()
        };
        let shown = crate::platform::classify::display_from_path(0, &raw)
            .source
            .unwrap();
        assert!(same_source(r"\\.\DISPLAY3", &shown));
    }

    #[test]
    fn change_settings_codes_are_readable() {
        assert!(change_settings_result(0).is_ok());
        assert!(change_settings_result(1).unwrap_err().contains("restart"));
        assert!(
            change_settings_result(-2)
                .unwrap_err()
                .contains("does not offer")
        );
        assert!(
            change_settings_result(-6)
                .unwrap_err()
                .contains("dual view")
        );
        assert!(change_settings_result(-42).unwrap_err().contains("-42"));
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
        assert!(set_config_result(0).is_ok());
        for code in [5, 31, 50, 87, 1610, 1] {
            assert!(!set_config_result(code).unwrap_err().is_empty());
        }
    }

    #[test]
    fn scaling_is_offered_only_where_the_signal_matches() {
        let displays = demo().displays.unwrap();
        // Display 1 is scaled already; display 2 sends its desktop size.
        assert_eq!(scaling_offer(&displays[0]), None);
        assert_eq!(scaling_offer(&displays[1]), displays[1].signal);
        // Unknown signal: nothing to compare.
        assert_eq!(scaling_offer(&displays[2]), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_refuse_without_touching_anything() {
        const { assert!(!SUPPORTED) };
        let Err(error) = apply("x", Pixels(1, 1)) else {
            panic!("must refuse")
        };
        assert!(error.contains("only available on Windows"));
        assert!(scale("x", Pixels(1, 1)).is_err());
    }
}
