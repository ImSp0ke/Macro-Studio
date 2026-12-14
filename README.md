<img src="assets/MacroStudio.svg" width="78" height="78" alt="Macro Studio icon">

# Macro Studio

Macro Studio is a Windows macro recorder and timeline editor built with Rust and GPUI. Switch between the compact controls and the full timeline with **Open editor** and **Mini mode**. Settings shows the author and the version built from `Cargo.toml`.

## Download

**[Install Macro Studio for Windows x64](https://github.com/ImSp0ke/Macro-Studio/releases/latest/download/MacroStudio-Setup-x64.msi)** · [Standalone EXE](https://github.com/ImSp0ke/Macro-Studio/releases/latest/download/MacroStudio.exe) · [All downloads and checksums](https://github.com/ImSp0ke/Macro-Studio/releases/latest)

The MSI installs for the current user, adds a Start menu shortcut and supports upgrades, repair and uninstall. Close Macro Studio before upgrading. Uninstalling leaves your local library in place.

For portable use, run `MacroStudio.exe` directly or extract the ZIP. When redistributing the standalone executable, include [LICENSES.txt](https://github.com/ImSp0ke/Macro-Studio/releases/latest/download/LICENSES.txt). The installer and EXE for v0.1.0 are unsigned.

If Windows reports a missing `VCRUNTIME140.dll`, install the [Microsoft Visual C++ v14 runtime for x64](https://aka.ms/vc14/vc_redist.x64.exe).

## Build and run

Use the Rust MSVC toolchain with support for edition 2024, the Visual Studio C++ build tools and the Windows SDK, including `fxc.exe` and `rc.exe`. From a developer PowerShell session, run

```powershell
cargo build --release --locked
.\target\release\macro-studio.exe
```

The build renders [the app icon](assets/MacroStudio.svg) at ten sizes for Windows and uses the same artwork in the title bar and Settings. The application embeds Roboto Flex and the icon assets. Keep [the font license](assets/OFL.txt) and [the icon license](assets/LICENSE-LUCIDE) with redistributed builds.

## Build a Windows release

Use PowerShell 7 on Windows x64 with the build tools above, WiX 5.0.2 and its matching UI extension. With `wix` on your PATH, run these commands from the repository root.

```powershell
wix extension add WixToolset.UI.wixext/5.0.2
.\packaging\Build-Release.ps1
```

The script builds the locked Rust project and writes the MSI, standalone EXE, ZIP, ICO, license notices and SHA-256 manifest to `dist\v<version>\`. Use `-wix` and `-uiExtension` to provide explicit paths to the WiX executable and UI extension DLL. The script creates local files only. The installer uses a stable upgrade code to detect older installations.

## Recording and playback

1. Choose a recording mode with the **Rec** button. The setting applies to the next recording. It never converts a saved macro.
2. Focus the target application. Press **F8** to start recording, then **F8** again to finish. Keep passwords and private information out of recordings.
3. Return to the same starting position and camera orientation. Press **F9** to play. Use **F10** to pause or resume and **F11** to stop. You can change these keys in **Shortcuts**.

Playback pauses and releases held keys when the target window loses focus. Return to that window before resuming. Use 1× speed for the original timing. A new recording made while a populated macro is selected is saved separately, at 1× for one pass.

| Recording mode | Use it for | Saved movement |
| --- | --- | --- |
| Game (startup selection) | Right-drag camera control and ordinary pointer interactions | Raw relative motion while the right button is held, desktop coordinates otherwise |
| Relative | A continuously locked camera | Raw relative motion throughout |
| Desktop | Ordinary desktop work | Screen coordinates throughout |

Game recordings use macro format 2. Format 1 desktop and relative recordings remain playable. Older desktop files only contain cursor positions. When the pointer was locked, those positions cannot recover the physical mouse movement. Record that action again in Game or Relative mode.

The timeline stores microsecond event offsets. Real playback also depends on Windows scheduling and the target application's handling of input. Keep camera sensitivity, window position, resolution and initial game state consistent when comparing runs.

## Sharing macros

Select a macro and click **Export macro** to save its actions, timing, speed and repeat settings as a JSON file. Use **Import macro** to add one of these files to the library. Name conflicts are resolved with a numbered suffix. Imported macros stay stopped and have no assigned shortcut. Review the timeline before playing a file from someone else.

The local library lives at `%LOCALAPPDATA%\MacroStudio\library.json`. Export accepts a separate destination to keep that library intact. Recording and playback shortcuts are inactive while the file dialog is open.

## Tests

Run `cargo test --release --locked` for the regular tests. To include desktop integration checks, supply an existing local library file. The checks read that file without modifying it, exercise Windows file dialogs in a temporary directory and route simulated playback to a memory buffer.

```powershell
$env:MACRO_TEST_LIBRARY = "$env:LOCALAPPDATA\MacroStudio\library.json"
cargo test --release --locked -- --include-ignored --nocapture --test-threads=1
```
