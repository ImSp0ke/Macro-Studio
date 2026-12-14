use super::*;
use futures_channel::oneshot;
use std::{fs, path::Path};

enum Transfer {
    Imported(Macro),
    Exported(PathBuf),
}

fn TransferFile(owner: isize, library: &Path, export: Option<Macro>) -> Result<Option<Transfer>> {
    let Suggestion = export.as_ref().map(|m| {
        let Name = m
            .name
            .replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_");
        format!("{}.json", Name.trim())
    });

    let Some(Path) = native::ChooseFile(owner, Suggestion.as_deref())? else {
        return Ok(None);
    };

    if let Some(m) = export {
        Export(&Path, library, &m).with_context(|| format!("Export {}", Path.display()))?;
        return Ok(Some(Transfer::Exported(Path)));
    }

    let Data = fs::read(&Path).with_context(|| format!("Read {}", Path.display()))?;
    let M: Macro = serde_json::from_slice(&Data)
        .with_context(|| format!("Invalid macro · {}", Path.display()))?;
    M.Validate()
        .with_context(|| format!("Invalid macro · {}", Path.display()))?;
    Ok(Some(Transfer::Imported(M)))
}

fn Export(path: &Path, library: &Path, m: &Macro) -> Result<()> {
    let SamePath = path.as_os_str().eq_ignore_ascii_case(library.as_os_str());
    ensure!(
        !SamePath
            && !(path.try_exists()?
                && library.try_exists()?
                && same_file::is_same_file(path, library)?),
        "Cannot overwrite the macro library"
    );
    model::Save(path, m)
}

impl Studio {
    pub(super) fn PickFile(
        &mut self,
        export: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Owner = WindowID(window)?;
        let Library = self.path.clone();
        let Selected = export.then(|| self.Current().clone());
        let (Send, Receive) = oneshot::channel();

        // A Win32 modal loop must never run inside GPUI's input dispatch.
        std::thread::Builder::new()
            .name("MacroFileDialog".into())
            .spawn(move || {
                let Result = TransferFile(Owner, &Library, Selected);
                if Send.send(Result).is_err() {
                    eprintln!("WARN File dialog closed after the app exited");
                }
            })
            .context("Start file dialog")?;

        self.file_busy = true;
        self.run.notice = if export {
            "Exporting macro…"
        } else {
            "Importing macro…"
        }
        .into();
        cx.spawn_in(window, async move |this, cx| {
            let Result = Receive
                .await
                .context("File dialog thread stopped")
                .and_then(|result| result);

            if let Err(error) = this.update_in(cx, |s, w, cx| {
                s.file_busy = false;
                s.run.notice.clear();
                match Result {
                    Ok(Some(Transfer::Imported(m))) => {
                        if let Err(error) = s.Add(m) {
                            s.Error(error.context("Add imported macro"));
                        } else {
                            s.search.update(cx, |field, cx| field.set_value("", w, cx));
                            s.run.notice = format!("Imported {}", s.Current().name);
                        }
                    }
                    Ok(Some(Transfer::Exported(path))) => {
                        s.run.notice = format!("Exported {}", path.display())
                    }
                    Ok(None) => {}
                    Err(error) => s.Error(error),
                }
                cx.notify();
            }) {
                eprintln!("WARN File dialog result · {error:#}");
            }
        })
        .detach();
        Ok(())
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn ProtectLibraryAndAliases() {
    let Dir = tempfile::tempdir().unwrap();
    let Library = Dir.path().join("library.json");
    let Alias = Dir.path().join("other.json");
    let Original = b"existing library";
    fs::write(&Library, Original).unwrap();
    fs::hard_link(&Library, &Alias).unwrap();

    let M = Macro::New("Test".into());
    for path in [&Library, &Dir.path().join("LIBRARY.json"), &Alias] {
        let Error = Export(path, &Library, &M).unwrap_err();
        assert!(
            Error
                .to_string()
                .contains("Cannot overwrite the macro library")
        );
        assert_eq!(fs::read(&Library).unwrap(), Original);
    }
}
