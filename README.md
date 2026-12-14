# Macro Studio

Macro Studio is a Windows macro recorder and timeline editor built with Rust and GPUI. Switch between the compact controls and the full timeline with **Open editor** and **Mini mode**. Settings shows the author and the version built from `Cargo.toml`.

## Build and run

Use the Rust MSVC toolchain with support for edition 2024, the Visual Studio C++ build tools and the Windows SDK, including `fxc.exe`. From a developer PowerShell session, run

```powershell
cargo build --release --locked
.\target\release\macro-studio.exe
```

The application embeds Roboto Flex and the icon assets. Keep [the font license](assets/OFL.txt) and [the icon license](assets/LICENSE-LUCIDE) with redistributed builds.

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
