#![windows_subsystem = "windows"]
#![allow(non_snake_case)]
mod engine;
mod model;
mod native;
#[cfg(test)]
mod tests;
mod ui;

use gpui_kit::{
    AppContext, TitlebarOptions, WindowBounds, WindowOptions,
    component::{Theme, ThemeMode},
    px, size,
};

fn main() {
    std::panic::set_hook(Box::new(|info| {
        native::Warn(&format!("Macro Studio · {info}"))
    }));
    if let Err(error) = Launch() {
        native::Warn(&format!("Startup failed · {error:#}"));
    }
}

fn Launch() -> anyhow::Result<()> {
    let Path = model::Library::Path()?;
    let Data = model::Library::Load(&Path)
        .map_err(|e| anyhow::anyhow!("Read {} · {e:#}", Path.display()))?;
    let Engine = engine::Engine::New()?;
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            if let Err(error) = cx.text_system().add_fonts(vec![std::borrow::Cow::Borrowed(
                include_bytes!("../assets/RobotoFlex.ttf").as_slice(),
            )]) {
                native::Warn(&format!("Cannot load Roboto Flex · {error:#}"));
                cx.quit();
                return;
            }
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            Theme::global_mut(cx).font_family = "Roboto Flex".into();
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let Options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(520.), px(184.)), cx)),
                window_min_size: Some(size(px(510.), px(180.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Macro Studio".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                ..Default::default()
            };
            let Task = gpui_kit::open_window(Options, cx, move |window, cx| {
                window.set_window_title("Macro Studio");
                cx.new(|cx| ui::Studio::New(Data, Path, Engine, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = Task.await {
                    native::Warn(&format!("Failed to open window · {error:#}"));
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    Ok(())
}
