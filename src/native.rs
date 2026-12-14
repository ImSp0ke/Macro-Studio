use crate::model::{Action, Button, RecordMode, Recorder, Step};
use anyhow::{Context, Result, bail, ensure};
use std::{
    cell::RefCell, ffi::OsString, io, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut,
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::Dialogs::*,
        Input::{KeyboardAndMouse::*, *},
        WindowsAndMessaging::*,
    },
};
use windows_sys::w;

const TAG: usize = 0x4D735431;

pub fn Warn(message: &str) {
    eprintln!("WARN {message}");
    let Msg: Vec<u16> = message.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(
            null_mut(),
            Msg.as_ptr(),
            w!("Macro Studio"),
            MB_ICONWARNING | MB_OK,
        );
    }
}
//----------< File dialogs >--------------------------------------------------
#[cfg(test)]
pub(crate) mod file_probe;

pub fn ChooseFile(owner: isize, suggestion: Option<&str>) -> Result<Option<PathBuf>> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };

    let Owner = owner as HWND;
    ensure!(
        !Owner.is_null() && Own(Owner),
        "The file dialog owner has closed"
    );
    let mut Path = [0u16; 32768];
    if let Some(name) = suggestion {
        let Name: Vec<_> = name.encode_utf16().collect();
        ensure!(
            Name.len() < Path.len(),
            "The proposed macro file name is too long"
        );
        Path[..Name.len()].copy_from_slice(&Name);
    }

    let Save = suggestion.is_some();
    let mut Dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: Owner,
        lpstrTitle: if Save {
            w!("Export macro")
        } else {
            w!("Import macro")
        },
        lpstrFilter: w!("Macro Studio (*.json)\0*.json\0\0"),
        lpstrDefExt: w!("json"),
        lpstrFile: Path.as_mut_ptr(),
        nMaxFile: Path.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY
            | if Save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    #[cfg(test)]
    let (Expected, _TestDirectory) = file_probe::Configure(&mut Dialog, &mut Path)?;

    let Code = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    ensure!(
        Code >= 0,
        "Initialize Windows file dialog · HRESULT 0x{Code:08X}"
    );
    let (Accepted, Error) = unsafe {
        let Accepted = if Save {
            GetSaveFileNameW(&mut Dialog)
        } else {
            GetOpenFileNameW(&mut Dialog)
        };
        let Error = if Accepted == 0 {
            CommDlgExtendedError()
        } else {
            0
        };
        CoUninitialize();
        (Accepted, Error)
    };

    ensure!(Error == 0, "File dialog failed · Windows error {Error}");
    if Accepted == 0 {
        return Ok(None);
    }

    let N = Path.iter().position(|v| *v == 0).context("Path too long")?;
    let Selected = PathBuf::from(OsString::from_wide(&Path[..N]));
    #[cfg(test)]
    ensure!(
        Selected.file_name() == Expected.file_name()
            && same_file::is_same_file(
                Selected.parent().context("No dialog folder")?,
                Expected.parent().context("No fixture folder")?
            )?,
        "Test dialog selected {} instead of {}",
        Selected.display(),
        Expected.display()
    );
    Ok(Some(Selected))
}

pub fn KeyName(scan: u16, ext: bool, vk: u16) -> String {
    let mut Text = [0u16; 64];
    let Len = unsafe {
        GetKeyNameTextW(
            ((scan as i32) << 16) | ((ext as i32) << 24),
            Text.as_mut_ptr(),
            64,
        )
    };
    if Len <= 0 {
        return format!("VK {vk:02X}");
    }
    String::from_utf16_lossy(&Text[..Len as usize])
}
pub fn Own(hwnd: HWND) -> bool {
    let mut PID = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut PID);
    }
    PID == std::process::id()
}
pub fn Pin(on: bool) -> Result<()> {
    unsafe {
        let Window = GetForegroundWindow();
        ensure!(
            !Window.is_null() && Own(Window),
            "Cannot find the active window"
        );
        if SetWindowPos(
            Window,
            if on { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
    }
    Ok(())
}

//----------< Recording hooks >--------------------------------------------------
struct Session {
    start: Instant,
    mode: RecordMode,
    exclude: Vec<u32>,
    recorder: Recorder,
}
thread_local! {static RECORDING: RefCell<Option<Session>>=const{RefCell::new(None)};}

unsafe extern "system" fn Keyboard(code: i32, w: usize, l: isize) -> isize {
    if code == HC_ACTION as i32 {
        let K = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
        if K.dwExtraInfo != TAG && !Own(unsafe { GetForegroundWindow() }) {
            RECORDING.with_borrow_mut(|current| {
                if let Some(s) = current
                    && !s.exclude.contains(&K.vkCode)
                {
                    s.recorder.Capture(
                        s.start.elapsed().as_micros() as u64,
                        Action::Key {
                            vk: K.vkCode as u16,
                            scan: K.scanCode as u16,
                            ext: K.flags & LLKHF_EXTENDED != 0,
                        },
                        K.flags & LLKHF_UP == 0,
                    );
                }
            })
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}
unsafe extern "system" fn Mouse(code: i32, w: usize, l: isize) -> isize {
    if code == HC_ACTION as i32 {
        let M = unsafe { &*(l as *const MSLLHOOKSTRUCT) };
        if M.dwExtraInfo != TAG && !Own(unsafe { WindowFromPoint(M.pt) }) {
            RECORDING.with_borrow_mut(|current| {
                let Some(S) = current else { return };
                let T = S.start.elapsed().as_micros() as u64;
                let Data = (M.mouseData >> 16) as i16 as i32;
                let Msg = w as u32;
                let Anchor = matches!(
                    Msg,
                    WM_LBUTTONDOWN
                        | WM_RBUTTONDOWN
                        | WM_MBUTTONDOWN
                        | WM_XBUTTONDOWN
                        | WM_MOUSEWHEEL
                        | WM_MOUSEHWHEEL
                );
                if Msg == WM_MOUSEMOVE
                    || Anchor
                        && !S
                            .recorder
                            .steps
                            .last()
                            .is_some_and(|s| s.action == Action::Move(M.pt.x, M.pt.y))
                {
                    S.recorder.Capture(T, Action::Move(M.pt.x, M.pt.y), true);
                }
                let A = match Msg {
                    WM_LBUTTONDOWN | WM_LBUTTONUP => Action::Click(Button::Left),
                    WM_RBUTTONDOWN | WM_RBUTTONUP => Action::Click(Button::Right),
                    WM_MBUTTONDOWN | WM_MBUTTONUP => Action::Click(Button::Middle),
                    WM_XBUTTONDOWN | WM_XBUTTONUP => Action::Click(if Data == 1 {
                        Button::Side1
                    } else {
                        Button::Side2
                    }),
                    WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Action::Wheel {
                        delta: Data,
                        horizontal: Msg == WM_MOUSEHWHEEL,
                    },
                    _ => return,
                };
                S.recorder.Capture(
                    T,
                    A,
                    !matches!(
                        Msg,
                        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP
                    ),
                );
            })
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}

//----------< Raw packet ordering >--------------------------------------------------
const BUTTONS: [(Button, u32, u32); 5] = [
    (
        Button::Left,
        RI_MOUSE_LEFT_BUTTON_DOWN,
        RI_MOUSE_LEFT_BUTTON_UP,
    ),
    (
        Button::Right,
        RI_MOUSE_RIGHT_BUTTON_DOWN,
        RI_MOUSE_RIGHT_BUTTON_UP,
    ),
    (
        Button::Middle,
        RI_MOUSE_MIDDLE_BUTTON_DOWN,
        RI_MOUSE_MIDDLE_BUTTON_UP,
    ),
    (Button::Side1, RI_MOUSE_BUTTON_4_DOWN, RI_MOUSE_BUTTON_4_UP),
    (Button::Side2, RI_MOUSE_BUTTON_5_DOWN, RI_MOUSE_BUTTON_5_UP),
];

pub(crate) fn RecordMousePacket(
    recorder: &mut Recorder,
    mode: RecordMode,
    at: u64,
    mouse: &RAWMOUSE,
    point: POINT,
) {
    let Buttons = unsafe { mouse.Anonymous.Anonymous };
    let Flags = Buttons.usButtonFlags as u32;
    let Motion = mouse.lLastX != 0 || mouse.lLastY != 0;
    let Camera = recorder.RightHeld() || Flags & RI_MOUSE_RIGHT_BUTTON_DOWN != 0;
    if mode == RecordMode::Game && !Camera {
        let Anchor = Flags
            & (RI_MOUSE_LEFT_BUTTON_DOWN
                | RI_MOUSE_MIDDLE_BUTTON_DOWN
                | RI_MOUSE_BUTTON_4_DOWN
                | RI_MOUSE_BUTTON_5_DOWN
                | RI_MOUSE_WHEEL
                | RI_MOUSE_HWHEEL)
            != 0;
        if Motion || Anchor {
            recorder.Capture(at, Action::Move(point.x, point.y), true);
        }
    }
    for (button, press, _) in BUTTONS {
        if Flags & press != 0 {
            recorder.Capture(at, Action::Click(button), true);
        }
    }
    if Motion {
        if mode == RecordMode::Relative {
            recorder.Capture(at, Action::Move(mouse.lLastX, mouse.lLastY), true);
        } else if Camera {
            recorder.Capture(at, Action::Delta(mouse.lLastX, mouse.lLastY), true);
        }
    }
    if Flags & (RI_MOUSE_WHEEL | RI_MOUSE_HWHEEL) != 0 {
        recorder.Capture(
            at,
            Action::Wheel {
                delta: Buttons.usButtonData as i16 as i32,
                horizontal: Flags & RI_MOUSE_HWHEEL != 0,
            },
            true,
        );
    }
    for (button, _, release) in BUTTONS {
        if Flags & release != 0 {
            recorder.Capture(at, Action::Click(button), false);
        }
    }
}

pub struct Capture {
    mouse: HHOOK,
    keyboard: HHOOK,
    sink: HWND,
}
impl Capture {
    pub fn Begin(mode: RecordMode, exclude: Vec<u32>) -> Result<Self> {
        unsafe {
            let Instance = GetModuleHandleW(std::ptr::null());
            let mut Hooks = Self {
                mouse: null_mut(),
                keyboard: null_mut(),
                sink: null_mut(),
            };
            if mode != RecordMode::Desktop {
                Hooks.sink = CreateWindowExW(
                    0,
                    w!("STATIC"),
                    w!("MacroStudioRaw"),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    Instance,
                    std::ptr::null(),
                );
                if Hooks.sink.is_null() {
                    return Err(io::Error::last_os_error())
                        .context("Cannot create the raw input window");
                }
                let Device = RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: 2,
                    dwFlags: RIDEV_INPUTSINK,
                    hwndTarget: Hooks.sink,
                };
                if RegisterRawInputDevices(&Device, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
                    return Err(io::Error::last_os_error()).context("Unable to register Raw Input");
                }
            }
            Hooks.keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(Keyboard), Instance, 0);
            if Hooks.keyboard.is_null() {
                return Err(io::Error::last_os_error()).context("Cannot start keyboard capture");
            }
            if mode == RecordMode::Desktop {
                Hooks.mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(Mouse), Instance, 0);
                if Hooks.mouse.is_null() {
                    return Err(io::Error::last_os_error()).context("Cannot start mouse capture");
                }
            }
            RECORDING.set(Some(Session {
                start: Instant::now(),
                mode,
                exclude,
                recorder: Recorder::New(),
            }));
            Ok(Hooks)
        }
    }
    pub fn ReadRaw(&self, msg: &MSG) -> Result<()> {
        if msg.hwnd != self.sink || self.sink.is_null() {
            return Ok(());
        }
        let mut Input = RAWINPUT::default();
        let mut Size = size_of::<RAWINPUT>() as u32;
        let Count = unsafe {
            GetRawInputData(
                msg.lParam as HRAWINPUT,
                RID_INPUT,
                (&raw mut Input).cast(),
                &mut Size,
                size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if Count == u32::MAX {
            return Err(io::Error::last_os_error()).context("Cannot read raw mouse input");
        }
        if Input.header.dwType != RIM_TYPEMOUSE || Own(unsafe { GetForegroundWindow() }) {
            return Ok(());
        }
        let M = unsafe { Input.data.mouse };
        ensure!(
            M.usFlags & MOUSE_MOVE_ABSOLUTE == 0,
            "This device reports absolute coordinates. Use Desktop mode."
        );
        let Buttons = unsafe { M.Anonymous.Anonymous };
        RECORDING.with_borrow_mut(|current| -> Result<()> {
            let S = current
                .as_mut()
                .context("Raw mouse packet outside recording")?;
            let T = S.start.elapsed().as_micros() as u64;
            let mut Point = POINT::default();
            if S.mode == RecordMode::Game
                && !S.recorder.RightHeld()
                && Buttons.usButtonFlags as u32 & RI_MOUSE_RIGHT_BUTTON_DOWN == 0
            {
                if unsafe { GetCursorPos(&mut Point) } == 0 {
                    return Err(io::Error::last_os_error()).context("Get cursor position");
                }
                if Own(unsafe { WindowFromPoint(Point) }) {
                    return Ok(());
                }
            }
            RecordMousePacket(&mut S.recorder, S.mode, T, &M, Point);
            Ok(())
        })
    }
    pub fn Progress(&self) -> (u64, usize) {
        RECORDING.with_borrow(|current| {
            let S = current.as_ref().expect("active capture");
            (S.start.elapsed().as_micros() as u64, S.recorder.steps.len())
        })
    }
    pub fn Finish(self) -> (u64, Vec<Step>) {
        let S = RECORDING.take().expect("active capture");
        let End = S.start.elapsed().as_micros() as u64;
        (End, S.recorder.Finish(End))
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        RECORDING.set(None);
        unsafe {
            for hook in [self.mouse, self.keyboard] {
                if !hook.is_null() && UnhookWindowsHookEx(hook) == 0 {
                    Warn(&format!(
                        "Input hook removal failed · {}",
                        io::Error::last_os_error()
                    ));
                }
            }
            if !self.sink.is_null() {
                let Device = RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: 2,
                    dwFlags: RIDEV_REMOVE,
                    hwndTarget: null_mut(),
                };
                if RegisterRawInputDevices(&Device, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
                    Warn(&format!(
                        "Raw Input removal failed · {}",
                        io::Error::last_os_error()
                    ));
                }
                DestroyWindow(self.sink);
            }
        }
    }
}

//----------< Input playback >--------------------------------------------------
pub(crate) fn BuildInput(action: Action, down: bool, relative: bool) -> Result<INPUT> {
    let mut Input = INPUT::default();
    if let Action::Key { vk, scan, ext } = action {
        Input.r#type = INPUT_KEYBOARD;
        Input.Anonymous.ki = KEYBDINPUT {
            wVk: if scan == 0 { vk } else { 0 },
            wScan: scan,
            dwFlags: (if down { 0 } else { KEYEVENTF_KEYUP })
                | (if ext { KEYEVENTF_EXTENDEDKEY } else { 0 })
                | (if scan > 0 { KEYEVENTF_SCANCODE } else { 0 }),
            time: 0,
            dwExtraInfo: TAG,
        };
    } else {
        Input.r#type = INPUT_MOUSE;
        let mut M = MOUSEINPUT {
            dwExtraInfo: TAG,
            ..Default::default()
        };
        match action {
            Action::Delta(x, y) | Action::Move(x, y)
                if relative || matches!(action, Action::Delta(..)) =>
            {
                M.dx = x;
                M.dy = y;
                M.dwFlags = MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE;
            }
            Action::Move(x, y) => unsafe {
                let X = x as i64 - GetSystemMetrics(SM_XVIRTUALSCREEN) as i64;
                let Y = y as i64 - GetSystemMetrics(SM_YVIRTUALSCREEN) as i64;
                let W = GetSystemMetrics(SM_CXVIRTUALSCREEN) as i64;
                let H = GetSystemMetrics(SM_CYVIRTUALSCREEN) as i64;
                ensure!(
                    (0..W).contains(&X) && (0..H).contains(&Y),
                    "Position ({x}, {y}) is outside the current desktop"
                );
                M.dx = ((X * 65536 + 32768) / W) as i32;
                M.dy = ((Y * 65536 + 32768) / H) as i32;
                M.dwFlags = MOUSEEVENTF_MOVE
                    | MOUSEEVENTF_ABSOLUTE
                    | MOUSEEVENTF_VIRTUALDESK
                    | MOUSEEVENTF_MOVE_NOCOALESCE;
            },
            Action::Click(button) => {
                let (Press, Release) = match button {
                    Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                    Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                    Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
                    Button::Side1 | Button::Side2 => {
                        M.mouseData = if button == Button::Side1 { 1 } else { 2 };
                        (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP)
                    }
                };
                M.dwFlags = if down { Press } else { Release };
            }
            Action::Wheel { delta, horizontal } => {
                M.mouseData = delta as u32;
                M.dwFlags = if horizontal {
                    MOUSEEVENTF_HWHEEL
                } else {
                    MOUSEEVENTF_WHEEL
                };
            }
            _ => unreachable!(),
        }
        Input.Anonymous.mi = M;
    }
    Ok(Input)
}

pub fn Inject(action: Action, down: bool, relative: bool) -> Result<()> {
    let Input = BuildInput(action, down, relative)?;
    unsafe {
        SetLastError(0);
        if SendInput(1, &Input, size_of::<INPUT>() as i32) != 1 {
            let Code = GetLastError();
            bail!(
                "SendInput failed (Windows code {Code}). Check target permissions and desktop access."
            );
        }
    }
    Ok(())
}

pub fn CenterResize(hwnd: isize, width: f32, height: f32) -> Result<()> {
    use windows_sys::Win32::{Graphics::Gdi::*, UI::HiDpi::GetDpiForWindow};
    unsafe {
        let Hwnd = hwnd as HWND;
        ensure!(
            !Hwnd.is_null() && Own(Hwnd),
            "Cannot resize a closed window"
        );
        if IsZoomed(Hwnd) != 0 {
            ShowWindow(Hwnd, SW_RESTORE);
        }
        let mut Outer = RECT::default();
        let mut Client = RECT::default();
        if GetWindowRect(Hwnd, &mut Outer) == 0 || GetClientRect(Hwnd, &mut Client) == 0 {
            return Err(io::Error::last_os_error()).context("Read window frame");
        }
        let Monitor = MonitorFromWindow(Hwnd, MONITOR_DEFAULTTONEAREST);
        let mut Info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(Monitor, &mut Info) == 0 {
            return Err(io::Error::last_os_error()).context("Read monitor work area");
        }
        let Scale = GetDpiForWindow(Hwnd) as f32 / 96.;
        let Work = Info.rcWork;
        let W = ((width * Scale).round() as i32 + Outer.right - Outer.left - Client.right)
            .min(Work.right - Work.left);
        let H = ((height * Scale).round() as i32 + Outer.bottom - Outer.top - Client.bottom)
            .min(Work.bottom - Work.top);
        if SetWindowPos(
            Hwnd,
            null_mut(),
            (Work.left + Work.right - W) / 2,
            (Work.top + Work.bottom - H) / 2,
            W,
            H,
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) == 0
        {
            return Err(io::Error::last_os_error()).context("Resize window");
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "Check Windows input registration without pumping or saving input"]
fn RawMouseRegistration() {
    fn Registered() -> Vec<RAWINPUTDEVICE> {
        let mut Count = 0;
        let Size = size_of::<RAWINPUTDEVICE>() as u32;

        assert_eq!(
            unsafe { GetRegisteredRawInputDevices(null_mut(), &mut Count, Size) },
            0
        );
        let mut Devices = vec![RAWINPUTDEVICE::default(); Count as usize];
        if Count != 0 {
            let N = unsafe { GetRegisteredRawInputDevices(Devices.as_mut_ptr(), &mut Count, Size) };
            assert_eq!(N, Devices.len() as u32);
        }
        Devices
            .into_iter()
            .filter(|d| d.usUsagePage == 1 && d.usUsage == 2)
            .collect()
    }

    assert!(Registered().is_empty());
    for mode in [RecordMode::Game, RecordMode::Relative, RecordMode::Desktop] {
        let Session = Capture::Begin(mode, (0..=255).collect()).unwrap();
        let Devices = Registered();

        if mode == RecordMode::Desktop {
            assert!(Devices.is_empty());
            assert!(!Session.mouse.is_null());
        } else {
            assert_eq!(Devices.len(), 1);
            assert_eq!(Devices[0].hwndTarget, Session.sink);
            assert_eq!(Devices[0].dwFlags, RIDEV_INPUTSINK);
            assert!(Session.mouse.is_null());
        }

        drop(Session);
        assert!(Registered().is_empty());
        println!("{mode:?} · Windows capture registration and teardown OK");
    }
}
