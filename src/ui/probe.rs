use super::*;

#[::core::prelude::v1::test]
#[ignore = "Runs an isolated GPUI window with native Windows file dialogs"]
fn WindowAndFileDialogs() {
    use gpui_kit::component::{Theme, ThemeMode};
    let Directory = tempfile::tempdir().unwrap();
    let Path = Directory.path().join("library.json");
    let Output = Directory.path().join("demo 测试.json");
    let Broken = Directory.path().join("invalid.json");
    std::fs::write(&Broken, b"{").unwrap();

    let Result = Rc::new(Cell::new(false));
    let Passed = Result.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            cx.text_system()
                .add_fonts(vec![std::borrow::Cow::Borrowed(
                    include_bytes!("../../assets/RobotoFlex.ttf").as_slice(),
                )])
                .unwrap();
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            Theme::global_mut(cx).font_family = "Roboto Flex".into();
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let Options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(520.), px(184.)), cx)),
                window_min_size: Some(size(px(510.), px(180.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Macro Studio UI probe".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                ..Default::default()
            };
            let Task = gpui_kit::open_window(Options, cx, move |window, cx| {
                let mut Data = Library::New();
                let M = &mut Data.macros[0];
                M.version = 2;
                M.shortcut = Some(0x71);
                M.duration = 500_000;
                let mut R = model::Recorder::New();
                R.Capture(0, Act::Click(model::Button::Right), true);
                for i in 1..=725 {
                    R.Capture(i * 500, Act::Delta(1, -2), true);
                }
                M.steps = R.Finish(M.duration);
                Data.Validate().unwrap();
                cx.new(|cx| Studio::New(Data, Path, Engine::New().unwrap(), window, cx))
            });
            cx.spawn(async move |cx| {
                let (Handle, View) = Task.await.unwrap();
                cx.background_executor()
                    .timer(Duration::from_millis(320))
                    .await;
                let mut OkAll = true;
                for i in 0..6 {
                    Handle
                        .update(cx, |_, w, cx| {
                            View.update(cx, |s, cx| s.Do(Cmd::Expand, w, cx))
                        })
                        .unwrap();
                    cx.background_executor()
                        .timer(Duration::from_millis(240))
                        .await;
                    let (W, H) = if i % 2 == 0 {
                        (1100., 720.)
                    } else {
                        (520., 184.)
                    };
                    let (Actual, Status) = Handle
                        .update(cx, |_, w, cx| {
                            (w.viewport_size(), View.read(cx).run.notice.clone())
                        })
                        .unwrap();
                    println!("transition {i} expected {W}x{H} actual {Actual:?} notice={Status}");
                    OkAll &= (f32::from(Actual.width) - W).abs() < 1.1
                        && (f32::from(Actual.height) - H).abs() < 1.1;
                    OkAll &= Handle
                        .update(cx, |_, w, cx| {
                            FullMode(w) == (i % 2 == 0)
                                && View.read(cx).Current().steps.len() == 726
                        })
                        .unwrap();
                }
                Handle
                    .update(cx, |_, w, cx| {
                        View.update(cx, |s, cx| s.Do(Cmd::Expand, w, cx))
                    })
                    .unwrap();
                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;

                for (cmd, path, accept, count, error) in [
                    (Cmd::Export, &Output, false, 1, false),
                    (Cmd::Export, &Output, true, 1, false),
                    (Cmd::Import, &Output, false, 1, false),
                    (Cmd::Import, &Broken, true, 1, true),
                    (Cmd::Import, &Output, true, 2, false),
                ] {
                    native::file_probe::Prepare(path, accept);
                    Handle
                        .update(cx, |_, w, cx| {
                            View.update(cx, |s, cx| {
                                if matches!(cmd, Cmd::Import) {
                                    s.search.update(cx, |field, cx| {
                                        field.set_value("unrelated filter", w, cx)
                                    });
                                }
                                s.Do(cmd, w, cx);
                                assert!(
                                    s.file_busy,
                                    "File picker should return control immediately"
                                );
                                s.Handle(Reply::Hot(1)).unwrap();
                                assert!(s.run.current == State::Idle);
                            })
                        })
                        .unwrap();
                    let mut Ticks = 0;
                    while Handle
                        .update(cx, |_, _, cx| View.read(cx).file_busy)
                        .unwrap()
                        && Ticks < 400
                    {
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                        Ticks += 1;
                    }
                    let Passed = Handle
                        .update(cx, |_, _, cx| {
                            let S = View.read(cx);
                            let Export = matches!(cmd, Cmd::Export);
                            println!(
                                "{} accept={accept} · {Ticks} UI ticks · {} macros · {}",
                                if Export { "Export" } else { "Import" },
                                S.data.macros.len(),
                                S.run.notice
                            );
                            if Ticks < 3
                                || S.file_busy
                                || S.run.error != error
                                || S.data.macros.len() != count
                            {
                                return false;
                            }
                            if Export {
                                if !accept {
                                    return !path.exists();
                                }
                                let Saved: Macro =
                                    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                                return Saved == *S.Current();
                            }
                            if count == 1 {
                                return !S.path.exists();
                            }
                            let Persisted = Library::Load(&S.path).unwrap();
                            let mut Expected = S.data.macros[0].clone();
                            Expected.name.push_str(" (2)");
                            Expected.shortcut = None;
                            S.data.selected == 1
                                && S.Current() == &Expected
                                && Persisted.macros == S.data.macros
                                && S.search.read(cx).value().is_empty()
                        })
                        .unwrap();
                    OkAll &= Passed;
                    if !Passed {
                        break;
                    }
                }
                for cmd in [
                    Cmd::Page(Page::Settings),
                    Cmd::Page(Page::Keys),
                    Cmd::Page(Page::Edit),
                    Cmd::Form(Form::Rename),
                    Cmd::Cancel,
                ] {
                    Handle
                        .update(cx, |_, w, cx| View.update(cx, |s, cx| s.Do(cmd, w, cx)))
                        .unwrap();
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    OkAll &= Handle
                        .update(cx, |_, _, cx| {
                            let S = View.read(cx);
                            !S.run.error
                                && match cmd {
                                    Cmd::Page(page) => S.page == page,
                                    Cmd::Form(form) => S.form == Some(form),
                                    Cmd::Cancel => S.form.is_none(),
                                    _ => unreachable!(),
                                }
                        })
                        .unwrap();
                }
                println!(
                    "Settings · Author {} · Version v{} · page and dialog checks {OkAll}",
                    env!("CARGO_PKG_AUTHORS"),
                    env!("CARGO_PKG_VERSION")
                );

                Handle
                    .update(cx, |_, _, cx| {
                        View.update(cx, |s, cx| {
                            s.Handle(Reply::Playing(0, 1, std::time::Instant::now()))
                                .unwrap();
                            cx.notify();
                        })
                    })
                    .unwrap();
                let mut Samples = Vec::new();
                for _ in 0..7 {
                    cx.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                    Samples.push(
                        Handle
                            .update(cx, |_, _, cx| View.read(cx).run.time)
                            .unwrap(),
                    );
                }
                println!("Playhead with a single engine report · {Samples:?}");
                if !cx.update(|cx| cx.reduce_motion()) {
                    OkAll &= Samples.is_sorted() && Samples[6] > Samples[0];
                }

                Passed.set(OkAll);
                Handle
                    .update(cx, |_, w, cx| {
                        View.update(cx, |s, cx| s.Do(Cmd::Close, w, cx))
                    })
                    .unwrap();
            })
            .detach();
        });
    assert!(Result.get(), "Window or file dialog regression");
}
