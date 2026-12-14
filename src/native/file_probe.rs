use super::*;
use std::{os::windows::ffi::OsStrExt, path::Path, sync::Mutex};

thread_local! { static TARGET: RefCell<Vec<u16>> =const {RefCell::new(Vec::new())}; }

static NEXT: Mutex<Option<(PathBuf, bool)>> = Mutex::new(None);

pub(crate) fn Prepare(path: &Path, accept: bool) {
    let mut Next = NEXT.lock().unwrap();
    assert!(Next.is_none());
    *Next = Some((path.to_owned(), accept));
}

// Drive only the dialog created by this test. Leave it open across UI polling ticks.
unsafe extern "system" fn Respond(hwnd: HWND, msg: u32, id: usize, param: isize) -> usize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                let Command = (*(param as *const OPENFILENAMEW)).lCustData as usize;
                if SetTimer(hwnd, Command, 340, None) == 0 {
                    eprintln!(
                        "WARN Test dialog timer failed · {}",
                        io::Error::last_os_error()
                    );
                    PostMessageW(GetParent(hwnd), WM_COMMAND, IDCANCEL as usize, 0);
                }
            }
            WM_TIMER if id == IDOK as usize || id == IDCANCEL as usize => {
                KillTimer(hwnd, id);
                TARGET.with_borrow(|path| {
                    SendMessageW(
                        GetParent(hwnd),
                        CDM_SETCONTROLTEXT,
                        0x480,
                        path.as_ptr() as isize,
                    );
                });
                if PostMessageW(GetParent(hwnd), WM_COMMAND, id, 0) == 0 {
                    eprintln!(
                        "WARN Test dialog command failed · {}",
                        io::Error::last_os_error()
                    );
                }
            }
            _ => {}
        }
    }
    0
}

pub(super) fn Configure(
    dialog: &mut OPENFILENAMEW,
    buffer: &mut [u16],
) -> Result<(PathBuf, Vec<u16>)> {
    let (Path, Accept) = NEXT
        .lock()
        .unwrap()
        .take()
        .context("Missing native dialog test case")?;
    TARGET.set(Path.as_os_str().encode_wide().chain([0]).collect());
    let Directory: Vec<_> = Path
        .parent()
        .context("Fixture directory")?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    dialog.lpstrInitialDir = Directory.as_ptr();
    let Name: Vec<_> = Path
        .file_name()
        .context("Fixture name")?
        .encode_wide()
        .chain([0])
        .collect();
    ensure!(Name.len() <= buffer.len(), "Fixture path too long");
    buffer[..Name.len()].copy_from_slice(&Name);
    dialog.Flags |= OFN_ENABLEHOOK | OFN_DONTADDTORECENT;
    dialog.lCustData = if Accept { IDOK } else { IDCANCEL } as isize;
    dialog.lpfnHook = Some(Respond);
    Ok((Path, Directory))
}
