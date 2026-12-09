//! The one setting Stage Info changes: make an output send its desktop's own
//! size, so the graphics driver no longer scales the picture to a bigger or
//! smaller signal ("Match signal to desktop").
//!
//! Windows only. The new path (identity scaling, a target mode chosen by
//! Windows for the desktop size) is validated with `SDC_VALIDATE`, applied for
//! the session only, checked against what the driver really sends, and either
//! kept (saved by Windows) or restored after a confirmation countdown. The
//! desktop size never changes.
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
}

#[cfg(windows)]
mod native {
    use super::{Applied, MODE_IDX_INVALID, reindex, set_config_result};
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
                    .is_some_and(|name| name.eq_ignore_ascii_case(source))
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

    pub fn apply(source: &str, size: Pixels) -> Result<Applied, String> {
        let previous = query_display_config()?;
        let index = path_of(&previous, source)?;
        // Keep the refresh rate when Windows accepts it; otherwise let it choose.
        let mut refusal = String::new();
        let mut chosen = None;
        for keep_rate in [true, false] {
            let candidate = identity_config(&previous, index, keep_rate);
            match set(&candidate, SDC_VALIDATE | SDC_ALLOW_CHANGES) {
                Ok(()) => {
                    chosen = Some(candidate);
                    break;
                }
                Err(error) => refusal = error,
            }
        }
        let candidate = chosen.ok_or(refusal)?;
        // Session only: nothing is saved until the user keeps it.
        set(&candidate, SDC_APPLY | SDC_ALLOW_CHANGES)?;
        let now = query_display_config();
        let sent = now
            .as_ref()
            .ok()
            .and_then(|config| signal_of(config, path_of(config, source).ok()?));
        match (now, sent) {
            (Ok(applied), Some(sent)) if sent == size => Ok(Applied {
                source: source.to_string(),
                size,
                previous,
                applied,
            }),
            (_, sent) => {
                let put_back = restore_config(&previous);
                let what = sent.map_or_else(|| "an unknown size".to_string(), |s| s.to_string());
                Err(format!(
                    "the graphics driver sends {what} instead of {size}; {}",
                    if put_back.is_ok() {
                        "the previous signal was put back"
                    } else {
                        "check Windows display settings"
                    }
                ))
            }
        }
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
        set(&applied.applied, SDC_APPLY | SDC_SAVE_TO_DATABASE)
    }

    pub fn restore(applied: &Applied) -> Result<(), String> {
        restore_config(&applied.previous)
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
