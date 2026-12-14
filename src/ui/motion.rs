use super::*;

const HOVER: SpringConfig = SpringConfig::new(1600., 80., 1.);

pub(super) fn Enter(view: Div, key: impl Into<ElementId>) -> impl IntoElement {
    view.relative().with_animation(
        key,
        Animation::new(Duration::from_millis(170)).with_easing(ease_out_quint()),
        |view, t| view.opacity(0.55 + 0.45 * t).top(px(5. * (1. - t))),
    )
}

impl Studio {
    pub(super) fn InteractiveRow(
        &self,
        id: impl Into<ElementId>,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ID = id.into();
        let Hot = self.hovered.as_ref() == Some(&ID);

        Row().id(ID.clone()).relative().when(enabled, |row| {
            row.cursor_pointer()
                .on_hover(cx.listener(move |s, hover: &bool, _, cx| {
                    if *hover {
                        s.hovered = Some(ID.clone());
                    } else if s.hovered.as_ref() == Some(&ID) {
                        s.hovered = None;
                    } else {
                        return;
                    }
                    cx.notify();
                }))
                .active(|s| s.opacity(0.76))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(4.))
                        .bg(rgba(0xffffff14))
                        .with_spring(
                            "highlight",
                            SpringAnimation::new(HOVER).to(if Hot { 1f32 } else { 0f32 }),
                            |layer, t| layer.opacity(t.clamp(0., 1.)),
                        ),
                )
        })
    }

    pub(super) fn StatusDot(&self, color: u32) -> AnyElement {
        let Dot = div().size(px(6.)).rounded_full().bg(rgb(color));
        if self.run.current != State::Recording && !self.file_busy {
            return Dot.into_any_element();
        }
        Dot.with_animation(
            "activity",
            Animation::new(Duration::from_millis(1450))
                .repeat()
                .with_max_fps(30.),
            |dot, t| dot.opacity(0.72 + 0.28 * (std::f32::consts::TAU * t).cos()),
        )
        .into_any_element()
    }
}
