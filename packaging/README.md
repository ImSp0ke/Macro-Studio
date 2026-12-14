# Macro Studio

A portable Windows x64 macro recorder by Sp0ke.

## Quick start

1. Run `MacroStudio.exe` and choose a recording mode. **Game** captures raw motion while you hold the right mouse button. Use **Relative** for an always-locked camera or **Desktop** for screen coordinates.
2. Focus the target window. Press **F8** to start recording and **F8** again to finish. Avoid entering passwords or sensitive information while recording.
3. Return to the original starting position. Press **F9** to play, **F10** to pause or resume, and **F11** to stop.

Open the editor to review the timeline, change shortcuts, or import and export individual macros as JSON. Review imported actions before playing them.

## Files

The macro library is stored at `%LOCALAPPDATA%\MacroStudio\library.json`. Back up this file if you want to keep a separate copy of your library.

This build is unsigned. If Windows reports a missing `VCRUNTIME140.dll`, install the [Microsoft Visual C++ runtime for x64](https://aka.ms/vc14/vc_redist.x64.exe).

[Project and source](https://github.com/ImSp0ke/Macro-Studio) · [Releases](https://github.com/ImSp0ke/Macro-Studio/releases)

See [LICENSE](LICENSE), [OFL.txt](OFL.txt) and [LICENSE-LUCIDE](LICENSE-LUCIDE) for the application, typeface and icon licenses.
