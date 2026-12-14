use super::*;
use model::Button as Btn;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Select(u64),
    Move(usize, u64, bool, u64),
    Table(usize, f32),
}

fn Describe(step: &Step, relative: bool) -> (&'static str, String) {
    match step.action {
        Act::Key { vk, scan, ext } => ("Keys", native::KeyName(scan, ext, vk)),
        Act::Click(button) => (
            "Mouse",
            match button {
                Btn::Left => "Left",
                Btn::Right => "Right",
                Btn::Middle => "Middle",
                Btn::Side1 => "Side 1",
                Btn::Side2 => "Side 2",
            }
            .into(),
        ),
        Act::Delta(x, y) => ("Camera", format!("{x:+},  {y:+}")),
        Act::Move(x, y) => (
            if relative { "Offset" } else { "Moves" },
            format!("{x},  {y}"),
        ),
        Act::Wheel { delta, horizontal } => (
            "Wheel",
            format!(
                "{}  {delta}",
                if horizontal { "Horizontal" } else { "Vertical" }
            ),
        ),
    }
}

impl Studio {
    pub(super) fn Span(&self) -> u64 {
        let Duration = self.Current().duration;
        if Duration == 0 {
            return 10 * SECOND;
        }
        ((Duration as f64 / self.zoom).ceil() as u64).max(1)
    }
    fn Cursor(&self, x: Pixels) -> u64 {
        let B = self.plot.get();
        let F = (f32::from(x - B.origin.x) / f32::from(B.size.width)).clamp(0., 1.);
        (self.origin + (F as f64 * self.Span() as f64) as u64).min(self.Current().duration)
    }
    fn MouseDown(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.run.current != State::Idle || self.Current().steps.is_empty() {
            return;
        }
        let T = self.Cursor(event.position.x);
        let B = self.plot.get();
        let Lane = (f32::from(event.position.y - B.origin.y) / 25.) as usize;
        let Edge = (self.Span() as f64 * 5. / f32::from(B.size.width) as f64) as u64;
        self.range = None;
        self.selected.clear();
        if !event.modifiers.shift
            && let Some((i, s)) = self
                .Current()
                .steps
                .iter()
                .enumerate()
                .rev()
                .find(|(_, s)| s.action.Lane() == Lane && s.at <= T + Edge && s.End() + Edge >= T)
        {
            let Resize = s.action.Hold()
                && T.abs_diff(s.End()) <= Edge
                && T.abs_diff(s.at) > T.abs_diff(s.End());
            self.drag = Some(Drag::Move(i, T, Resize, T));
            self.selected.insert(i);
            self.anchor = Some(i);
            if let Ok(row) = self.visible.binary_search(&i) {
                self.scroll.scroll_to_item(row, ScrollStrategy::Center);
            }
        } else {
            self.drag = Some(Drag::Select(T));
        }
        cx.notify();
    }
    fn MouseMove(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        let T = self.Cursor(event.position.x);
        match self.drag {
            Some(Drag::Select(start)) => {
                self.range = if start == T {
                    None
                } else {
                    Some((start.min(T), start.max(T)))
                }
            }
            Some(Drag::Move(i, t, r, _)) => self.drag = Some(Drag::Move(i, t, r, T)),
            _ => return,
        }
        cx.notify();
    }
    fn MouseUp(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(Drag::Move(i, start, resize, _)) = self.drag.take() else {
            return;
        };
        if self.run.current != State::Idle {
            return;
        }
        let T = self.Cursor(event.position.x);
        if T != start {
            let mut M = self.Current().clone();
            let S = &mut M.steps[i];
            if resize {
                S.len = T.saturating_sub(S.at).max(1);
                S.repeats.retain(|r| *r < S.len);
            } else {
                S.at = S.at.saturating_add_signed(T as i64 - start as i64);
            }
            if let Err(error) = self.Edit(M) {
                self.Error(error);
            }
        }
        cx.notify();
    }
    pub(super) fn Timeline(&self, cx: &Context<Self>) -> Div {
        let Origin = self.origin;
        let Span = self.Span();
        let Range = self.range;
        let Play = self.run.time;
        let Plot = self.plot.clone();
        let Dragging = self.drag;
        let mut Blocks = Vec::new();
        let mut Last = [None; 4];
        for (i, s) in self.Current().steps.iter().enumerate() {
            if s.at > Origin + Span {
                break;
            }
            if s.End() < Origin {
                continue;
            }
            let Lane = s.action.Lane();
            let Marked = self.selected.contains(&i);
            let (mut Start, mut End) = (s.at, s.End());
            if let Some(Drag::Move(index, start, resize, t)) = Dragging
                && index == i
            {
                if resize {
                    End = t.max(Start + 1);
                } else {
                    Start = Start.saturating_add_signed(t as i64 - start as i64);
                    End = Start + s.len;
                }
            }
            let X = (Start.saturating_sub(Origin) as f64 / Span as f64).min(1.) as f32;
            let Right = (End.saturating_sub(Origin) as f64 / Span as f64).min(1.) as f32;
            let Bin = (X * 3000.) as u32;
            if !Marked && s.len == 0 && Last[Lane] == Some(Bin) {
                continue;
            }
            Last[Lane] = Some(Bin);
            Blocks.push((Lane, X, Right, Marked));
        }
        let PlotArea = canvas(
            move |b, _, _| Plot.set(b),
            move |b, _, w, _| {
                let W = f32::from(b.size.width);
                let Bar = |x: f32, y: f32, width: f32, h: f32| {
                    Bounds::new(b.origin + point(px(x), px(y)), size(px(width), px(h)))
                };
                for n in 0..=20 {
                    w.paint_quad(fill(
                        Bar(n as f32 * W / 20., 0., 1., 100.),
                        rgb(if n % 5 == 0 { 0x414141 } else { 0x303030 }),
                    ));
                }
                for n in 0..=4 {
                    w.paint_quad(fill(Bar(0., n as f32 * 25., W, 1.), rgb(LINE)));
                }
                if let Some((start, end)) = Range {
                    let Left = (start.saturating_sub(Origin) as f32 / Span as f32).min(1.) * W;
                    let Right = (end.saturating_sub(Origin) as f32 / Span as f32).min(1.) * W;
                    w.paint_quad(fill(Bar(Left, 0., Right - Left, 100.), rgba(0x49ccff35)));
                    for x in [Left, Right] {
                        w.paint_quad(fill(Bar(x, 0., 1., 100.), rgb(ACCENT)));
                    }
                }
                for (lane, x, right, marked) in Blocks {
                    let Color = if marked { TEXT } else { COLORS[lane] };
                    w.paint_quad(
                        fill(
                            Bar(
                                x * W,
                                lane as f32 * 25. + 6.,
                                ((right - x) * W).max(3.),
                                14.,
                            ),
                            rgb(Color),
                        )
                        .corner_radii(px(2.)),
                    );
                }
                if (Origin..=Origin + Span).contains(&Play) {
                    w.paint_quad(fill(
                        Bar((Play - Origin) as f32 / Span as f32 * W, 0., 1.5, 100.),
                        rgb(RED),
                    ));
                }
            },
        )
        .size_full();
        let Tracks = div()
            .id("plot")
            .h(px(100.))
            .flex_1()
            .cursor_crosshair()
            .overflow_hidden()
            .child(PlotArea)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e, w, cx| {
                    let _ = w;
                    s.MouseDown(e, cx)
                }),
            )
            .on_mouse_move(cx.listener(|s, e, _, cx| s.MouseMove(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e, _, cx| s.MouseUp(e, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, e, _, cx| s.MouseUp(e, cx)),
            );
        let mut Labels = Col().w(px(72.)).h(px(100.));
        for (i, label) in ["Keys", "Buttons", "Moves", "Wheel"]
            .into_iter()
            .enumerate()
        {
            Labels = Labels.child(
                Row()
                    .gap(px(7.))
                    .h(px(25.))
                    .child(div().size(px(6.)).rounded_full().bg(rgb(COLORS[i])))
                    .child(Label(label, SUB)),
            );
        }
        let Heading = Row()
            .gap(px(4.))
            .h(px(31.))
            .child(Label("Timeline", TEXT).text_size(px(14.)))
            .when_some(Range, |s, (a, b)| {
                s.child(self.Button(
                    "clearrange",
                    "x",
                    format!("Range {} – {}", Time(a), Time(b)),
                    Cmd::ClearRange,
                    cx,
                ))
            })
            .when(Range.is_none(), |s| {
                s.child(
                    div()
                        .flex_1()
                        .truncate()
                        .pl(px(7.))
                        .text_size(px(11.))
                        .text_color(rgb(SUB))
                        .child("Shift + drag to select a range · Drag blocks to move or resize"),
                )
            })
            .child(div().flex_1())
            .child(self.IconButton("panl", "chevron-left", Cmd::Pan(-0.5), SUB, cx))
            .child(self.IconButton("panr", "chevron-right", Cmd::Pan(0.5), SUB, cx))
            .child(self.IconButton("out", "zoom-out", Cmd::Zoom(0.5), TEXT, cx))
            .child(self.Button("reset", "", format!("{}×", self.zoom), Cmd::Reset, cx))
            .child(self.IconButton("in", "zoom-in", Cmd::Zoom(2.), TEXT, cx));
        let Ticks = Row()
            .ml(px(72.))
            .h(px(24.))
            .justify_between()
            .font_family("Roboto Flex")
            .text_size(px(11.))
            .children((0..=4).map(|i| Label(Time(Origin + Span * i / 4), SUB)));
        Col()
            .flex_none()
            .rounded(px(7.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .px(px(12.))
            .pt(px(6.))
            .pb(px(10.))
            .child(Heading)
            .child(Ticks)
            .child(Row().child(Labels).child(Tracks))
    }

    fn SelectRow(&mut self, i: usize, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.run.current != State::Idle {
            return;
        }
        if event.modifiers.shift
            && let Some(a) = self.anchor
        {
            self.selected = self
                .visible
                .iter()
                .copied()
                .filter(|k| *k >= a.min(i) && *k <= a.max(i))
                .collect();
        } else {
            if !event.modifiers.control {
                self.selected.clear();
            }
            if !self.selected.insert(i) {
                self.selected.remove(&i);
            }
            self.anchor = Some(i);
        }
        self.drag = Some(Drag::Table(i, f32::from(event.position.y)));
        cx.notify();
    }
    fn DropRow(&mut self, i: usize, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(Drag::Table(from, y)) = self.drag.take() else {
            return;
        };
        if from == i
            || (f32::from(event.position.y) - y).abs() < 8.
            || self.run.current != State::Idle
        {
            return;
        }
        let mut M = self.Current().clone();
        let T = M.steps[i].at;
        let mut Item = M.steps.remove(from);
        Item.at = T;
        M.steps.insert(i, Item);
        if let Err(error) = self.Edit(M) {
            self.Error(error);
        }
        cx.notify();
    }
    fn StepRow(&self, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        let M = self.Current();
        let S = &M.steps[i];
        let (Kind, Details) = Describe(S, M.relative);
        let Delay = S.at - if i > 0 { M.steps[i - 1].at } else { 0 };
        let Editable = |id: &'static str, v: String, f: Form| {
            Label(v, TEXT)
                .id((id, i))
                .w(px(100.))
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(ACCENT)))
                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                    if e.click_count() == 2 {
                        s.Do(Cmd::Form(f), w, cx);
                    }
                }))
        };
        Row()
            .id(("row", i))
            .h(px(29.))
            .px(px(12.))
            .gap(px(8.))
            .cursor_pointer()
            .when(self.selected.contains(&i), |s| s.bg(rgb(0x2a4755)))
            .hover(|s| s.bg(rgb(0x363b3e)))
            .child(Label(format!("{:03}", i + 1), MUTE).w(px(55.)))
            .child(Label(Kind, COLORS[S.action.Lane()]).w(px(60.)))
            .child(
                Label(Details, TEXT)
                    .id(("detail", i))
                    .truncate()
                    .flex_1()
                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                        if e.click_count() == 2
                            && matches!(
                                s.Current().steps[i].action,
                                Act::Move(..) | Act::Delta(..) | Act::Wheel { .. }
                            )
                        {
                            s.Do(Cmd::Form(Form::Point(i)), w, cx);
                        }
                    })),
            )
            .child(Editable("time", Time(S.at), Form::Time(i)))
            .child(Editable(
                "delay",
                format!("{} ms", Delay as f64 / 1000.),
                Form::Delay(i),
            ))
            .when_else(
                S.action.Hold(),
                |s| {
                    s.child(Editable(
                        "length",
                        format!("{} ms", S.len as f64 / 1000.),
                        Form::Length(i),
                    ))
                },
                |s| s.child(Label("—", MUTE).w(px(100.))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e, _, cx| s.SelectRow(i, e, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |s, e, _, cx| s.DropRow(i, e, cx)),
            )
    }
    pub(super) fn Table(&self, window: &Window, cx: &Context<Self>) -> Div {
        let N = self.visible.len();
        let Header = Row()
            .h(px(39.))
            .flex_none()
            .gap(px(5.))
            .px(px(10.))
            .child(Label(format!("Actions  {N}"), TEXT).text_size(px(14.)))
            .when(window.viewport_size().width > px(960.), |s| {
                s.child(
                    Label("Double-click values to edit · Drag rows to move", SUB)
                        .text_size(px(11.))
                        .ml(px(7.)),
                )
            })
            .child(div().flex_1())
            .child(self.Button(
                "moves",
                if self.show_moves { "eye" } else { "eye-off" },
                "Moves",
                Cmd::ToggleMoves,
                cx,
            ))
            .child(self.IconButton(
                "undo",
                "undo-2",
                Cmd::Undo,
                if self.undo.is_some() { TEXT } else { MUTE },
                cx,
            ))
            .child(self.IconButton("copy", "copy", Cmd::Copy, SUB, cx))
            .child(self.IconButton("delete", "trash", Cmd::Delete, SUB, cx))
            .child(self.Button(
                "duration",
                "timer",
                Time(self.Current().duration),
                Cmd::Form(Form::Duration),
                cx,
            ));
        let Head = Row()
            .h(px(28.))
            .flex_none()
            .px(px(12.))
            .gap(px(8.))
            .text_size(px(11.))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(Label("No.", SUB).w(px(55.)))
            .child(Label("Type", SUB).w(px(60.)))
            .child(Label("Action", SUB).flex_1())
            .children(["Start", "Delay", "Hold"].map(|n| Label(n, SUB).w(px(100.))));
        Col()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .child(Header)
            .child(Head)
            .when_else(
                N == 0,
                |s| {
                    s.child(
                        Col()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .gap(px(9.))
                            .child(Icon("audio-lines", MUTE, 28.))
                            .child(Label(
                                if self.Current().steps.is_empty() {
                                    format!(
                                        "Press {} to record your keyboard and mouse",
                                        Key(self.data.global[0])
                                    )
                                } else {
                                    "Mouse moves hidden".into()
                                },
                                SUB,
                            )),
                    )
                },
                |s| {
                    s.child(
                        uniform_list(
                            "steps",
                            N,
                            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                                range.map(|row| s.StepRow(s.visible[row], cx)).collect()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .flex_1()
                        .w_full(),
                    )
                },
            )
    }
}
