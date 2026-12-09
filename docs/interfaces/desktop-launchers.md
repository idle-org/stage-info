# Desktop launcher output

`scripts/create-desktop-launcher.py` emits standard operating-system launcher
files for Stage Info (tool name `stage-info`), shipped in the portable
archives under `scripts/`. It does not save application data or
import user projects. There is no custom schema version or round-trip importer;
compatibility follows Desktop Entry and macOS bundle conventions.

Linux/BSD output under `--output`:

- `applications/<tool>.desktop`: UTF-8 `[Desktop Entry]`, `Type=Application`,
  human-readable `Name`, quoted absolute `Exec` with desktop field-code escaping,
  absolute `Icon`, `Terminal=false`, `Categories=AudioVideo;Utility;`, and
  `StartupWMClass=<tool>`. The filename matches the egui Wayland app ID.
- `icons/hicolor/256x256/apps/<tool>.png`: 256 × 256 RGBA application artwork.

macOS output is `<display name>.app/Contents/`:

- `Info.plist`: XML plist, `CFBundleName` and `CFBundleDisplayName` contain the
  display name; `CFBundleIdentifier=com.beffroi.<tool>`;
  `CFBundlePackageType=APPL`; `CFBundleExecutable=<tool>`;
  `CFBundleIconFile=app-icon.icns`; `CFBundleVersion=1` identifies the launcher;
  `NSHighResolutionCapable=true`.
- `MacOS/<tool>`: copied executable with mode 0755.
- `Resources/LICENSES`: copied adjacent notices, when present. Symlinks in the
  notices tree are refused.
- `Resources/app-icon.icns`: PNG-backed `ic07`, `ic08`, `ic09`, `ic10` entries,
  at 128, 256, 512 and 1024 pixels respectively.

The binary must resolve to an existing executable regular file. Existing
launcher/icon destinations are refused, including symlinks. Linux/BSD paths are absolute and require the original installation to stay in
place. macOS copies are independent of their source location; recreate the bundle
to update its executable. Fonts stay embedded in the Rust binary. The helper does not bypass macOS
Gatekeeper, sign bundles, register file associations, or make a binary for
another CPU/OS runnable. No timing values, numeric precision or user-data
migration applies to this format.

## Sign-in startup entry

**Start Stage Info when I sign in** (Computer tab, `src/platform/autostart.rs`)
writes one per-user entry when ticked and removes it when unticked. It needs no
administrator rights and changes nothing else.

| System | Entry | Content |
| --- | --- | --- |
| Windows | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `Stage Info` (`REG_SZ`) | the quoted executable path, e.g. `"C:\Show\stage-info.exe"` |
| Linux, BSD | `$XDG_CONFIG_HOME/autostart/stage-info.desktop` (`~/.config/autostart` when unset or relative) | Desktop Entry: `Type=Application`, `Name=Stage Info`, `Comment`, quoted `Exec` (Desktop Entry escaping, `%` doubled), `Terminal=false`, `X-GNOME-Autostart-enabled=true` |
| macOS | `~/Library/LaunchAgents/com.beffroi.stage-info.plist` | XML plist: `Label`, `ProgramArguments` (the executable only), `RunAtLoad=true`, `ProcessType=Interactive` |

Reading: the entry is **on** when it starts this executable (Windows compares
case-insensitively), **off** when absent, **switched off** when Task Manager
disabled it (first byte of the `StartupApproved\Run` value is odd), the desktop
file has `Hidden=true` or `X-GNOME-Autostart-enabled=false`, or the plist has
`Disabled=true`, and **another copy** when it starts a different path (a
portable folder that moved). Turning it on rewrites the whole entry for this
executable and, on Windows, deletes the `StartupApproved` value so Task Manager
shows it enabled again. Files are written to a `.tmp` sibling and renamed.
There are no arguments, so the preferences file beside the executable is used;
`--config` is not carried over. There is no version field: the entry follows
each system's convention, and a later Stage Info recognises an entry by the
executable it starts. Never written with example data.
