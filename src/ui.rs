use crate::{
    engine::{Command, Engine, Reply},
    model::{self, Action as Act, Library, MAX_TIME, Macro, RecordMode, SECOND, Step, Time},
    native,
};
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    component::{
        Sizable,
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder,
    *,
};
use std::{cell::Cell, collections::BTreeSet, path::PathBuf, rc::Rc, time::Duration};
mod files;
mod motion;
mod timeline;
use timeline::Drag;

const BG: u32 = 0x202020;
const PANEL: u32 = 0x272727;
const OVER: u32 = 0x323232;
const LINE: u32 = 0x3b3b3b;
const ACCENT: u32 = 0x49ccff;
const TEXT: u32 = 0xf0f0f0;
const SUB: u32 = 0xa1a8b5;
const MUTE: u32 = 0x727986;
const RED: u32 = 0xff797f;
const COLORS: [u32; 4] = [0xb49afa, 0x49ccff, 0x5ed69c, 0xf1b750];

#[derive(Clone, Copy, PartialEq)]
enum State {
    Idle,
    Armed,
    Recording,
    Playing(std::time::Instant),
    Paused,
}
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Edit,
    Keys,
    Settings,
}
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Rename,
    Delete,
    Speed,
    Loops,
    Time(usize),
    Length(usize),
    Delay(usize),
    Point(usize),
    Key(usize),
    Duration,
}
#[derive(Clone, Copy)]
enum Cmd {
    Pin,
    Expand,
    Min,
    Max,
    Close,
    Select(usize),
    Page(Page),
    New,
    Duplicate,
    Import,
    Export,
    Record,
    Play,
    Pause,
    Stop,
    Form(Form),
    Save,
    Cancel,
    Relative,
    Delete,
    Copy,
    Zoom(f64),
    Pan(f64),
    Reset,
    ClearRange,
    ToggleMoves,
    Undo,
}
struct StudioState {
    current: State,
    time: u64,
    count: usize,
    cycle: u64,
    offset: u64,
    notice: String,
    error: bool,
    bound: bool,
}

pub struct Studio {
    data: Library,
    path: PathBuf,
    file_busy: bool,
    hovered: Option<ElementId>,
    engine: Engine,
    run: StudioState,
    record_mode: RecordMode,
    pinned: bool,
    page: Page,
    form: Option<Form>,
    field: Entity<InputState>,
    search: Entity<InputState>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    range: Option<(u64, u64)>,
    show_moves: bool,
    visible: Vec<usize>,
    scroll: UniformListScrollHandle,
    zoom: f64,
    origin: u64,
    plot: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
    undo: Option<Macro>,
}

fn Row() -> Div {
    div().flex().flex_row().items_center()
}
fn Col() -> Div {
    div().flex().flex_col()
}
fn Icon(name: &'static str, color: u32, n: f32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(n))
        .text_color(rgb(color))
        .flex_none()
}
fn Label(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .text_color(rgb(color))
        .whitespace_nowrap()
        .child(text.into())
}
fn Key(vk: u32) -> String {
    format!("F{}", vk - 111)
}
fn ListCount(n: u32) -> String {
    if n == 0 {
        "∞".into()
    } else {
        format!("{n}×")
    }
}
impl Studio {
    fn IconButton(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        cmd: Cmd,
        color: u32,
        cx: &Context<Studio>,
    ) -> Stateful<Div> {
        self.InteractiveRow(id, true, cx)
            .justify_center()
            .size(px(29.))
            .rounded(px(4.))
            .child(Icon(icon, color, 15.))
            .on_click(cx.listener(move |s, _, w, cx| s.Do(cmd, w, cx)))
    }
    fn Button(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
        cmd: Cmd,
        cx: &Context<Studio>,
    ) -> Stateful<Div> {
        self.InteractiveRow(id, true, cx)
            .justify_center()
            .flex_none()
            .gap(px(6.))
            .h(px(29.))
            .px(px(9.))
            .bg(rgb(0x303030))
            .border_1()
            .border_color(rgb(0x414141))
            .rounded(px(5.))
            .when(!icon.is_empty(), |s| s.child(Icon(icon, TEXT, 14.)))
            .child(Label(label, TEXT))
            .on_click(cx.listener(move |s, _, w, cx| s.Do(cmd, w, cx)))
    }
    pub fn New(
        data: Library,
        path: PathBuf,
        engine: Engine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Field = cx.new(|cx| InputState::new(window, cx));
        let Search = cx.new(|cx| InputState::new(window, cx).placeholder("Search macros"));
        cx.subscribe(&Search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        cx.subscribe_in(&Field, window, |s, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && s.form.is_some() {
                s.Do(Cmd::Save, w, cx);
            }
        })
        .detach();
        let mut View = Self {
            data,
            path,
            file_busy: false,
            hovered: None,
            engine,
            run: StudioState {
                current: State::Idle,
                time: 0,
                count: 0,
                cycle: 0,
                offset: 0,
                notice: String::new(),
                error: false,
                bound: false,
            },
            record_mode: RecordMode::Game,
            pinned: false,
            page: Page::Edit,
            field: Field,
            search: Search,
            form: None,
            selected: BTreeSet::new(),
            anchor: None,
            range: None,
            visible: vec![],
            show_moves: true,
            scroll: UniformListScrollHandle::new(),
            zoom: 1.,
            origin: 0,
            plot: Rc::new(Cell::new(Bounds::default())),
            drag: None,
            undo: None,
        };
        View.Rebuild();
        #[cfg(not(test))]
        if let Err(error) = View.Bind() {
            View.Error(error);
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if this
                    .update(cx, |s, cx| {
                        while let Ok(reply) = s.engine.events.try_recv() {
                            if let Err(error) = s.Handle(reply) {
                                s.Error(error);
                            }
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        View
    }
    fn Current(&self) -> &Macro {
        &self.data.macros[self.data.selected]
    }
    fn Error(&mut self, error: anyhow::Error) {
        self.run.notice = format!("{error:#}");
        self.run.error = true;
        eprintln!("WARN {}", self.run.notice);
    }
    fn Bind(&mut self) -> Result<()> {
        self.run.bound = false;
        let mut Keys: Vec<_> = self
            .data
            .global
            .iter()
            .enumerate()
            .rev()
            .map(|(i, k)| (i as i32 + 1, *k))
            .collect();
        Keys.extend(
            self.data
                .macros
                .iter()
                .enumerate()
                .filter_map(|(i, m)| m.shortcut.map(|v| (10 + i as i32, v))),
        );
        self.engine.Send(Command::Bind(Keys))
    }
    fn Rebuild(&mut self) {
        self.visible = self
            .Current()
            .steps
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                if self.show_moves || !matches!(s.action, Act::Move(..) | Act::Delta(..)) {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        self.selected.clear();
        self.anchor = None;
        self.drag = None;
        self.range = None;
        self.run.time = 0;
        self.run.cycle = 0;
        self.scroll = UniformListScrollHandle::new();
    }
    fn Commit(&mut self, data: Library, bind: bool) -> Result<()> {
        data.Validate()?;
        model::Save(&self.path, &data).with_context(|| format!("Save {}", self.path.display()))?;
        self.data = data;
        if bind {
            self.Bind()?;
        }
        Ok(())
    }
    fn Edit(&mut self, mut m: Macro) -> Result<()> {
        m.Normalize();
        let Old = self.Current().clone();
        let mut Data = self.data.clone();
        Data.macros[Data.selected] = m;
        self.Commit(Data, false)?;
        self.undo = Some(Old);
        self.Rebuild();
        self.origin = self
            .origin
            .min(self.Current().duration.saturating_sub(self.Span()));
        Ok(())
    }
    fn Choose(&mut self, mut data: Library, index: usize, bind: bool) -> Result<()> {
        data.selected = index;
        self.Commit(data, bind)?;
        self.undo = None;
        self.zoom = 1.;
        self.origin = 0;
        self.page = Page::Edit;
        self.Rebuild();
        Ok(())
    }
    fn Add(&mut self, mut m: Macro) -> Result<()> {
        m.name = self.data.Unique(&m.name);
        m.shortcut = None;
        let mut Data = self.data.clone();
        let I = Data.macros.len();
        Data.macros.push(m);
        self.Choose(Data, I, false)
    }
    fn Begin(&mut self, record: bool) -> Result<()> {
        ensure!(self.run.bound, "Hotkeys unavailable. Check Shortcuts.");
        ensure!(self.form.is_none(), "Close the edit dialog first");
        let Command = if record {
            Command::Record(self.record_mode)
        } else {
            let Track = self.Current().Compile(self.range)?;
            ensure!(!Track.events.iter().any(|e|matches!(e.action,Act::Key{vk,..} if self.data.global.contains(&(vk as u32)) || self.data.macros.iter().any(|m|m.shortcut==Some(vk as u32)))),"A recorded key conflicts with a hotkey. Reassign it in Shortcuts.");
            self.run.offset = self.range.map_or(0, |r| r.0);
            Command::Play(Track)
        };
        self.engine.Send(Command)?;
        self.run.current = State::Armed;
        self.run.time = 0;
        self.run.error = false;
        self.run.notice.clear();
        Ok(())
    }
    fn Handle(&mut self, reply: Reply) -> Result<()> {
        match reply {
            Reply::Bound => self.run.bound = true,
            Reply::Hot(id)
                if !self.file_busy && self.run.current == State::Idle && self.form.is_none() =>
            {
                if id >= 10 {
                    let I = (id - 10) as usize;
                    ensure!(I < self.data.macros.len(), "Invalid macro shortcut index");
                    self.Choose(self.data.clone(), I, false)?;
                }
                self.Begin(id == 1)?;
            }
            Reply::Hot(_) => {}
            Reply::Armed => self.run.current = State::Armed,
            Reply::Recording(t, n) => {
                self.run.current = State::Recording;
                self.run.time = t;
                self.run.count = n;
            }
            Reply::Playing(t, n, start) => {
                self.run.current = State::Playing(start);
                self.run.time = self.run.offset + t;
                self.run.cycle = n;
                self.run.notice.clear();
            }
            Reply::Paused(msg) => {
                self.run.current = State::Paused;
                self.run.notice = msg;
            }
            Reply::Idle | Reply::Finished(..) | Reply::Error(_) => {
                self.run.current = State::Idle;
                self.run.notice.clear();
                self.run.time = 0;
                if let Reply::Error(msg) = reply {
                    self.Error(anyhow::anyhow!(msg));
                } else if let Reply::Finished(duration, steps) = reply {
                    ensure!(
                        !steps.is_empty(),
                        "No actions captured. Start recording in another window."
                    );
                    let New = !self.Current().steps.is_empty();
                    let mut M = if New {
                        Macro::New(format!("Recording {:02}", self.data.macros.len() + 1))
                    } else {
                        self.Current().clone()
                    };
                    M.version = if self.record_mode == RecordMode::Game {
                        2
                    } else {
                        1
                    };
                    M.relative = self.record_mode == RecordMode::Relative;
                    M.duration = duration;
                    M.steps = steps;
                    M.Normalize();
                    if New {
                        self.Add(M)?;
                    } else {
                        self.Edit(M)?;
                    }
                    self.run.notice = format!("Saved {} actions", self.Current().steps.len());
                }
            }
        }
        Ok(())
    }

    //----------< Edit fields >--------------------------------------------------
    fn Field(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let M = self.Current();
        let Value = match form {
            Form::Rename => M.name.clone(),
            Form::Speed => M.speed.to_string(),
            Form::Loops => M.loops.to_string(),
            Form::Time(i) => (M.steps[i].at as f64 / 1000.).to_string(),
            Form::Duration => (M.duration as f64 / 1000.).to_string(),
            Form::Length(i) => (M.steps[i].len as f64 / 1000.).to_string(),
            Form::Delay(i) => ((M.steps[i].at - if i == 0 { 0 } else { M.steps[i - 1].at }) as f64
                / 1000.)
                .to_string(),
            Form::Point(i) => match M.steps[i].action {
                Act::Move(x, y) | Act::Delta(x, y) => format!("{x}, {y}"),
                Act::Wheel { delta, .. } => delta.to_string(),
                _ => unreachable!(),
            },
            Form::Key(i) => {
                if i < 4 {
                    Key(self.data.global[i])
                } else {
                    match M.shortcut {
                        Some(k) => Key(k),
                        None => String::new(),
                    }
                }
            }
            Form::Delete => String::new(),
        };
        self.form = Some(form);
        self.field.update(cx, |s, cx| {
            s.set_value(Value, window, cx);
            if form != Form::Delete {
                s.focus(window, cx);
            }
        });
        Ok(())
    }
    fn Apply(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let Text = self.field.read(cx).value();
        let V = Text.trim();
        let Ms = || -> Result<u64> {
            let T = V.parse::<f64>().context("Enter a time in milliseconds")?;
            ensure!(
                (0.0..=MAX_TIME as f64 / 1000.).contains(&T),
                "Time must be between 0 and 24 hours"
            );
            Ok((T * 1000.).round() as u64)
        };
        let I = self.data.selected;
        let mut M = self.Current().clone();
        match self.form.context("No field is open")? {
            Form::Rename => M.name = V.to_owned(),
            Form::Speed => M.speed = V.parse().context("Enter a speed between 0.1 and 10")?,
            Form::Loops => M.loops = V.parse().context("Enter a non-negative repeat count")?,
            Form::Duration => {
                let T = Ms()?;
                ensure!(
                    M.steps.iter().all(|s| s.End() <= T),
                    "Duration cannot end before the last action"
                );
                M.duration = T;
            }
            Form::Time(i) => M.steps[i].at = Ms()?,
            Form::Length(i) => {
                let T = Ms()?;
                ensure!(T > 0, "Hold duration must be positive");
                M.steps[i].len = T;
                M.steps[i].repeats.retain(|r| *r < T);
            }
            Form::Delay(i) => {
                let Prev = if i == 0 { 0 } else { M.steps[i - 1].at };
                let Delta = Ms()? as i64 - (M.steps[i].at - Prev) as i64;
                for s in &mut M.steps[i..] {
                    s.at = (s.at as i64 + Delta) as u64;
                }
                M.duration = (M.duration as i64 + Delta) as u64;
            }
            Form::Point(i) => match &mut M.steps[i].action {
                Act::Move(x, y) | Act::Delta(x, y) => {
                    let (X, Y) = V.split_once(',').context("Separate X and Y with a comma")?;
                    *x = X.trim().parse()?;
                    *y = Y.trim().parse()?;
                }
                Act::Wheel { delta, .. } => *delta = V.parse()?,
                _ => unreachable!(),
            },
            Form::Key(i) => {
                let K = if V.is_empty() && i == 4 {
                    0
                } else {
                    let N = V
                        .trim_start_matches(['f', 'F'])
                        .parse::<u32>()
                        .context("Enter F1 through F11")?;
                    ensure!((1..=11).contains(&N), "Choose a key from F1 through F11");
                    N + 111
                };
                let mut Data = self.data.clone();
                if i == 4 {
                    Data.macros[I].shortcut = (K > 0).then_some(K);
                } else {
                    Data.global[i] = K;
                }
                return self.Commit(Data, true);
            }
            Form::Delete => {
                let mut Data = self.data.clone();
                Data.macros.remove(I);
                if Data.macros.is_empty() {
                    Data.macros.push(Macro::New("Macro 01".into()));
                }
                return self.Choose(Data, I.saturating_sub(1), true);
            }
        }
        if matches!(self.form, Some(Form::Speed | Form::Loops | Form::Rename)) {
            let mut Data = self.data.clone();
            Data.macros[I] = M;
            self.Commit(Data, false)
        } else {
            self.Edit(M)
        }
    }

    //----------< Commands >--------------------------------------------------
    fn Do(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        self.run.error = false;
        if self.run.current == State::Idle {
            self.run.notice.clear();
        }
        if let Err(error) = self.Dispatch(cmd, window, cx) {
            self.Error(error);
        }
        cx.notify();
    }
    fn Dispatch(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        ensure!(!self.file_busy, "Close the file dialog first");
        match cmd {
            Cmd::Close => window.remove_window(),
            Cmd::Min => window.minimize_window(),
            Cmd::Max => window.zoom_window(),
            Cmd::Pin => {
                native::Pin(!self.pinned)?;
                self.pinned = !self.pinned;
            }
            Cmd::Expand => {
                let Hwnd = WindowID(window)?;
                let (W, H) = if FullMode(window) {
                    (520., 184.)
                } else {
                    (1100., 720.)
                };
                // Let the current GPUI update return before Win32 sends WM_SIZE.
                cx.spawn(async move |this, cx| {
                    if let Err(error) = native::CenterResize(Hwnd, W, H) {
                        if let Err(closed) = this.update(cx, |s, cx| {
                            s.Error(error);
                            cx.notify();
                        }) {
                            eprintln!("WARN Resize result · {closed}");
                        }
                    }
                })
                .detach();
            }
            Cmd::Page(p) => self.page = p,
            Cmd::Stop => self.engine.Send(Command::Stop)?,
            Cmd::Pause => self.engine.Send(Command::Pause)?,
            Cmd::Record if self.run.current == State::Recording => {
                self.engine.Send(Command::Stop)?
            }
            Cmd::Play if matches!(self.run.current, State::Playing(_)) => {
                self.engine.Send(Command::Stop)?
            }
            Cmd::Zoom(factor) => {
                let Center = self.origin + self.Span() / 2;
                self.zoom = (self.zoom * factor).clamp(1., 256.);
                self.origin = Center
                    .saturating_sub(self.Span() / 2)
                    .min(self.Current().duration.saturating_sub(self.Span()));
            }
            Cmd::Pan(factor) => {
                self.origin = (self.origin as f64 + self.Span() as f64 * factor).clamp(
                    0.,
                    self.Current().duration.saturating_sub(self.Span()) as f64,
                ) as u64
            }
            Cmd::Reset => {
                self.origin = 0;
                self.zoom = 1.;
            }
            _ if self.run.current != State::Idle => {
                anyhow::bail!("Stop recording or playback first")
            }
            Cmd::Record => self.Begin(true)?,
            Cmd::Play => self.Begin(false)?,
            Cmd::Select(i) => self.Choose(self.data.clone(), i, false)?,
            Cmd::New => {
                let mut M = Macro::New(format!("Macro {:02}", self.data.macros.len() + 1));
                M.relative = self.record_mode == RecordMode::Relative;
                self.Add(M)?;
                self.search.update(cx, |s, cx| s.set_value("", window, cx));
            }
            Cmd::Duplicate => self.Add(self.Current().clone())?,
            Cmd::Form(form) => self.Field(form, window, cx)?,
            Cmd::Cancel => self.form = None,
            Cmd::Save => {
                self.Apply(cx)?;
                self.form = None;
            }
            Cmd::Import | Cmd::Export => self.PickFile(matches!(cmd, Cmd::Export), window, cx)?,
            Cmd::Relative => {
                self.record_mode = match self.record_mode {
                    RecordMode::Game => RecordMode::Relative,
                    RecordMode::Relative => RecordMode::Desktop,
                    RecordMode::Desktop => RecordMode::Game,
                };
                self.run.notice = match self.record_mode {
                    RecordMode::Game => "Next recording · Raw camera while right-dragging",
                    RecordMode::Relative => "Next recording · Raw motion for locked cameras",
                    RecordMode::Desktop => "Next recording · Absolute desktop coordinates",
                }
                .into();
            }
            Cmd::ToggleMoves => {
                self.show_moves = !self.show_moves;
                self.Rebuild();
            }
            Cmd::ClearRange => self.range = None,
            Cmd::Undo => {
                let Prev = self.undo.clone().context("Nothing to undo")?;
                self.Edit(Prev)?;
                self.undo = None;
            }
            Cmd::Copy | Cmd::Delete => {
                ensure!(!self.selected.is_empty(), "Select an action first");
                let mut M = self.Current().clone();
                if matches!(cmd, Cmd::Copy) {
                    let Start = M.steps[*self.selected.first().unwrap()].at;
                    let End = self
                        .selected
                        .iter()
                        .map(|&i| M.steps[i].End())
                        .max()
                        .unwrap();
                    let Delta = End - Start + 10_000;
                    let mut Copies = vec![];
                    for &i in &self.selected {
                        let mut S = M.steps[i].clone();
                        S.at += Delta;
                        Copies.push(S);
                    }
                    M.steps.extend(Copies);
                } else {
                    for &i in self.selected.iter().rev() {
                        M.steps.remove(i);
                    }
                }
                self.Edit(M)?;
            }
        }
        Ok(())
    }

    //----------< Window >--------------------------------------------------
    fn Title(&self, full: bool, cx: &Context<Self>) -> Div {
        Row()
            .h(px(38.))
            .w_full()
            .flex_none()
            .pl(px(13.))
            .pr(px(4.))
            .gap(px(5.))
            .child(
                Row()
                    .flex_1()
                    .h_full()
                    .gap(px(9.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        Row()
                            .size(px(22.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(0x315361))
                            .bg(rgb(0x23353c))
                            .justify_center()
                            .child(Icon("audio-lines", ACCENT, 16.)),
                    )
                    .child(
                        Label("Macro Studio", TEXT)
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .when(full, |s| {
                s.child(
                    div()
                        .w(relative(0.32))
                        .child(Input::new(&self.search).small().cleanable(true)),
                )
                .child(
                    div()
                        .h_full()
                        .flex_1()
                        .window_control_area(WindowControlArea::Drag),
                )
            })
            .child(self.IconButton(
                "pin",
                if self.pinned { "pin-off" } else { "pin" },
                Cmd::Pin,
                if self.pinned { ACCENT } else { SUB },
                cx,
            ))
            .child(
                self.IconButton("min", "minus", Cmd::Min, TEXT, cx)
                    .w(px(34.)),
            )
            .child(
                self.IconButton("max", "square", Cmd::Max, TEXT, cx)
                    .w(px(34.)),
            )
            .child(
                self.IconButton("close", "x", Cmd::Close, TEXT, cx)
                    .w(px(34.))
                    .hover(|s| s.bg(rgb(0xb13a41))),
            )
    }
    fn Controls(&self, cx: &Context<Self>) -> Div {
        let Keys = self.data.global;
        let Run = self.run.current;
        let mut Line = Row().w_full().flex_none().gap(px(7.)).h(px(38.));
        for (i, (label, icon, cmd, color)) in [
            (
                if Run == State::Recording {
                    "Finish"
                } else {
                    "Record"
                },
                "circle-dot",
                Cmd::Record,
                RED,
            ),
            (
                if matches!(Run, State::Playing(_)) {
                    "Finish"
                } else {
                    "Play"
                },
                "play",
                Cmd::Play,
                ACCENT,
            ),
            (
                if Run == State::Paused {
                    "Resume"
                } else {
                    "Pause"
                },
                "pause",
                Cmd::Pause,
                TEXT,
            ),
            ("Stop", "square", Cmd::Stop, TEXT),
        ]
        .into_iter()
        .enumerate()
        {
            let Active = match i {
                0 => Run == State::Recording,
                1 => matches!(Run, State::Playing(_)),
                2 => Run == State::Paused,
                _ => false,
            };
            let Enabled = match i {
                0 | 1 => Run == State::Idle || Active,
                2 => matches!(Run, State::Playing(_) | State::Paused),
                _ => Run != State::Idle,
            };
            let Border = if Active { color } else { 0x414141 };
            let B = self
                .InteractiveRow(("control", i), Enabled, cx)
                .h_full()
                .flex_1()
                .justify_center()
                .gap(px(7.))
                .rounded(px(5.))
                .bg(rgb(if Active { 0x2d4048 } else { 0x303030 }))
                .border_1()
                .border_color(rgb(Border))
                .child(Icon(icon, if Enabled { color } else { MUTE }, 16.))
                .child(
                    Label(label, if Enabled { TEXT } else { SUB })
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(Label(Key(Keys[i]), if Enabled { SUB } else { MUTE }).text_size(px(11.)))
                .when(Enabled, |b| {
                    b.on_click(cx.listener(move |s, _, w, cx| s.Do(cmd, w, cx)))
                });
            Line = Line.child(B);
        }
        Line
    }
    fn Options(&self, cx: &Context<Self>) -> Div {
        let M = self.Current();
        Row()
            .gap(px(6.))
            .flex_none()
            .h(px(30.))
            .child(self.Button(
                "mode",
                if self.record_mode == RecordMode::Desktop {
                    "mouse"
                } else {
                    "scan"
                },
                match self.record_mode {
                    RecordMode::Game => "Rec: Game",
                    RecordMode::Desktop => "Rec: Desktop",
                    RecordMode::Relative => "Rec: Relative",
                },
                Cmd::Relative,
                cx,
            ))
            .child(self.Button(
                "speed",
                "gauge",
                format!("{}×", M.speed),
                Cmd::Form(Form::Speed),
                cx,
            ))
            .child(self.Button(
                "loops",
                "repeat",
                ListCount(M.loops),
                Cmd::Form(Form::Loops),
                cx,
            ))
    }
    fn Info(&self) -> (String, u32) {
        let R = &self.run;
        if !R.notice.is_empty() {
            return (R.notice.clone(), if R.error { RED } else { ACCENT });
        }
        match R.current {
            State::Idle if !R.bound => ("Registering shortcuts".into(), SUB),
            State::Idle
                if self.Current().version == 1
                    && !self.Current().relative
                    && self
                        .Current()
                        .steps
                        .iter()
                        .any(|s| s.action == Act::Click(model::Button::Right)) =>
            {
                (
                    "Desktop capture · Re-record camera motion in Game mode".into(),
                    0xf2c36d,
                )
            }
            State::Idle => ("Ready".into(), 0x67d69b),
            State::Armed => (
                "Switch to your target window within 2 seconds".into(),
                0xf2c36d,
            ),
            State::Recording => (format!("Recording · {} actions", R.count), RED),
            State::Playing(_) => (format!("Playing · Pass {}", R.cycle), ACCENT),
            State::Paused => ("Pause".into(), 0xf2c36d),
        }
    }
    fn Mini(&self, cx: &Context<Self>) -> Div {
        let M = self.Current();
        let (Status, Color) = self.Info();
        let Next = (self.data.selected + 1) % self.data.macros.len();
        let T = if self.run.current == State::Idle {
            M.duration
        } else {
            self.run.time
        };
        Col()
            .px(px(14.))
            .pb(px(10.))
            .flex_1()
            .justify_center()
            .gap(px(9.))
            .child(
                Row()
                    .gap(px(7.))
                    .h(px(28.))
                    .child(
                        self.InteractiveRow("switch", true, cx)
                            .gap(px(8.))
                            .max_w(px(178.))
                            .overflow_hidden()
                            .cursor_pointer()
                            .child(Icon("library", SUB, 15.))
                            .child(
                                Label(M.name.clone(), TEXT)
                                    .text_size(px(14.))
                                    .truncate()
                                    .flex_shrink(1.),
                            )
                            .child(Icon("chevron-down", SUB, 13.))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.Do(
                                    if s.data.macros.len() == 1 {
                                        Cmd::Expand
                                    } else {
                                        Cmd::Select(Next)
                                    },
                                    w,
                                    cx,
                                )
                            })),
                    )
                    .child(self.IconButton("add", "plus", Cmd::New, SUB, cx))
                    .child(div().flex_1())
                    .child(
                        Label(
                            Time(T),
                            if self.run.current == State::Recording {
                                RED
                            } else {
                                TEXT
                            },
                        )
                        .font_family("Roboto Flex")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(20.)),
                    ),
            )
            .child(self.Controls(cx))
            .child(
                Row()
                    .w_full()
                    .justify_between()
                    .child(self.Options(cx))
                    .child(self.Button("expand", "panel-top-open", "Open editor", Cmd::Expand, cx)),
            )
            .child(
                Row()
                    .gap(px(6.))
                    .h(px(16.))
                    .child(self.StatusDot(Color))
                    .child(Label(Status, Color).text_size(px(11.)).truncate().flex_1())
                    .child(Label(format!("{} actions", M.steps.len()), SUB).text_size(px(11.))),
            )
    }

    fn Sidebar(&self, cx: &Context<Self>) -> Div {
        let Search = self.search.read(cx).value().trim().to_lowercase();
        let mut List = Col()
            .id("library")
            .gap(px(3.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll();
        let mut Shown = 0;
        for (i, m) in self.data.macros.iter().enumerate() {
            if !m.name.to_lowercase().contains(&Search) {
                continue;
            }
            Shown += 1;
            let Active = i == self.data.selected && self.page == Page::Edit;
            List = List.child(
                self.InteractiveRow(("macro", i), true, cx)
                    .h(px(37.))
                    .rounded(px(5.))
                    .flex_none()
                    .gap(px(9.))
                    .pr(px(8.))
                    .cursor_pointer()
                    .when(Active, |s| s.bg(rgb(OVER)))
                    .child(div().w(px(3.)).rounded_full().bg(rgb(ACCENT)).with_spring(
                        "selection",
                        SpringAnimation::new(SpringConfig::new(1050., 62., 1.)).to(if Active {
                            1f32
                        } else {
                            0f32
                        }),
                        |bar, t| bar.h(px(17. * t)).opacity(t.clamp(0., 1.)),
                    ))
                    .child(Icon("audio-lines", if Active { ACCENT } else { SUB }, 15.))
                    .child(Label(m.name.clone(), TEXT).flex_1().truncate())
                    .when_some(m.shortcut, |s, k| {
                        s.child(Label(Key(k), SUB).text_size(px(11.)))
                    })
                    .on_click(cx.listener(move |s, _, w, cx| s.Do(Cmd::Select(i), w, cx))),
            );
        }
        if Shown == 0 {
            List = List.child(Label("No macros found", SUB).p(px(10.)));
        }
        let mut Nav = Col()
            .w(px(182.))
            .pl(px(5.))
            .pr(px(10.))
            .h_full()
            .gap(px(4.))
            .pb(px(6.))
            .flex_none()
            .child(
                Row()
                    .h(px(40.))
                    .pl(px(10.))
                    .gap(px(9.))
                    .child(Icon("library", TEXT, 16.))
                    .child(Label("Library", TEXT).text_size(px(14.)))
                    .child(Label(self.data.macros.len().to_string(), SUB))
                    .child(div().flex_1())
                    .child(self.IconButton("add", "plus", Cmd::New, TEXT, cx)),
            )
            .child(List);
        for (id, icon, text, cmd, active) in [
            ("import", "folder-open", "Import macro", Cmd::Import, false),
            ("export", "file-down", "Export macro", Cmd::Export, false),
            (
                "keys",
                "keyboard",
                "Shortcuts",
                Cmd::Page(Page::Keys),
                self.page == Page::Keys,
            ),
            (
                "settings",
                "settings",
                "Settings",
                Cmd::Page(Page::Settings),
                self.page == Page::Settings,
            ),
        ] {
            Nav = Nav.child(
                self.InteractiveRow(id, true, cx)
                    .rounded(px(4.))
                    .h(px(34.))
                    .pl(px(11.))
                    .gap(px(10.))
                    .when(active, |s| s.bg(rgb(OVER)))
                    .child(Icon(icon, if active { ACCENT } else { SUB }, 16.))
                    .child(Label(text, TEXT))
                    .on_click(cx.listener(move |s, _, w, cx| s.Do(cmd, w, cx))),
            );
        }
        Nav
    }

    fn Preferences(&self, cx: &Context<Self>) -> Div {
        let Keys = self.page == Page::Keys;
        let mut Panel = Col()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL));
        if Keys {
            for (i, name) in [
                "Start / stop recording",
                "Play / stop",
                "Pause / resume",
                "Emergency stop",
                "Play this macro",
            ]
            .iter()
            .enumerate()
            {
                let Value = if i < 4 {
                    Key(self.data.global[i])
                } else {
                    match self.Current().shortcut {
                        Some(key) => Key(key),
                        None => "Unassigned".to_string(),
                    }
                };
                Panel = Panel.child(
                    Row()
                        .h(px(54.))
                        .px(px(16.))
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .justify_between()
                        .child(Label(*name, TEXT))
                        .child(
                            self.Button(
                                ("bind", i),
                                "keyboard",
                                Value,
                                Cmd::Form(Form::Key(i)),
                                cx,
                            )
                            .min_w(px(88.)),
                        ),
                );
            }
        } else {
            Panel = Panel.child(
                Row()
                    .h(px(62.))
                    .px(px(16.))
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        Row()
                            .size(px(32.))
                            .justify_center()
                            .bg(rgb(0x23353c))
                            .rounded(px(7.))
                            .child(Icon("audio-lines", ACCENT, 21.)),
                    )
                    .child(
                        Label("Macro Studio", TEXT)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.)),
                    )
                    .child(div().flex_1())
                    .child(Label("Author", SUB))
                    .child(Label(env!("CARGO_PKG_AUTHORS"), TEXT))
                    .child(div().h(px(15.)).w(px(1.)).mx(px(5.)).bg(rgb(LINE)))
                    .child(Label("Version", SUB))
                    .child(Label(concat!("v", env!("CARGO_PKG_VERSION")), ACCENT)),
            );
            Panel = Panel.child(
                Row()
                    .h(px(60.))
                    .px(px(16.))
                    .justify_between()
                    .child(Label("Recording and playback", TEXT))
                    .child(self.Options(cx)),
            );
            for (name, desc) in [
                (
                    "Recording mode",
                    "Game records screen positions and raw right-drag camera motion. Use Relative for a locked camera, Desktop for screen coordinates. Mode changes affect new recordings only.",
                ),
                (
                    "Recording",
                    "If this macro has actions, a new recording is saved separately. Avoid entering passwords or private information while recording.",
                ),
                (
                    "Focus lock",
                    "Switching windows pauses playback and releases held keys. Return to the target and press the pause shortcut to resume.",
                ),
                (
                    "Local storage",
                    "Changes are saved locally. Imported macros are never run or assigned a hotkey automatically.",
                ),
            ] {
                Panel = Panel.child(
                    Col()
                        .p(px(14.))
                        .gap(px(5.))
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .child(Label(name, TEXT))
                        .child(div().text_color(rgb(SUB)).child(desc)),
                );
            }
            Panel = Panel.child(
                div()
                    .p(px(14.))
                    .text_color(rgb(SUB))
                    .child(self.path.display().to_string()),
            );
        }
        Col().gap(px(12.)).child(Row().h(px(41.)).gap(px(10.)).child(self.IconButton("back","arrow-left",Cmd::Page(Page::Edit),TEXT,cx))
            .child(Label(if Keys{"Shortcuts"}else{"Settings"},TEXT).text_size(px(19.))).child(Label(self.Current().name.clone(),SUB)))
            .child(Panel).when(Keys,|s|s.child(Label("Click a shortcut to change it. Use F1 through F11. The per-macro shortcut is optional.",SUB)))
    }
    fn Workspace(&self, window: &Window, cx: &Context<Self>) -> Div {
        let M = self.Current();
        let (Status, Color) = self.Info();
        let Wide = window.viewport_size().width > px(945.);
        let mut Main = Col()
            .flex_1()
            .min_w(px(0.))
            .pr(px(12.))
            .gap(px(9.))
            .h_full();
        if self.page != Page::Edit {
            Main = Main.child(
                div()
                    .flex_1()
                    .id("preferences")
                    .overflow_y_scroll()
                    .child(self.Preferences(cx)),
            );
        } else {
            let Title = Row()
                .h(px(36.))
                .gap(px(5.))
                .flex_none()
                .child(
                    Label(M.name.clone(), TEXT)
                        .text_size(px(19.))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .max_w(relative(0.45)),
                )
                .child(self.IconButton("rename", "pencil", Cmd::Form(Form::Rename), SUB, cx))
                .child(self.IconButton("dup", "copy", Cmd::Duplicate, SUB, cx))
                .child(self.IconButton("remove", "trash", Cmd::Form(Form::Delete), SUB, cx))
                .child(div().flex_1())
                .child(self.Button("shrink", "panel-top-close", "Mini mode", Cmd::Expand, cx));
            let Bar = Row()
                .gap(px(15.))
                .h(px(38.))
                .flex_none()
                .child(div().flex_1().child(self.Controls(cx)))
                .when(Wide, |s| s.child(self.Options(cx)));
            Main = Main
                .child(Title)
                .child(Bar)
                .when(!Wide, |s| s.child(self.Options(cx)))
                .child(self.Timeline(cx))
                .child(self.Table(window, cx));
        }
        let Foot = Row()
            .gap(px(12.))
            .h(px(23.))
            .flex_none()
            .pb(px(4.))
            .text_size(px(11.))
            .child(self.StatusDot(Color))
            .child(Label(Status, Color).flex_1().truncate())
            .child(Label(format!("{} actions", M.steps.len()), SUB))
            .child(
                Label(
                    format!("{} / {}", Time(self.run.time), Time(M.duration)),
                    TEXT,
                )
                .font_family("Roboto Flex"),
            )
            .child(Label(format!("Pass {}", self.run.cycle), SUB));
        Row()
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .child(self.Sidebar(cx))
            .child(motion::Enter(
                Main.child(Foot),
                match self.page {
                    Page::Edit => ("editor", self.data.selected),
                    Page::Settings => ("settings-page", 0),
                    Page::Keys => ("shortcuts-page", 0),
                },
            ))
    }
    fn Dialog(&self, form: Form, cx: &Context<Self>) -> Div {
        let Name = match form {
            Form::Rename => "Rename macro",
            Form::Delete => "Delete this macro? This cannot be undone.",
            Form::Speed => "Playback speed · 0.1 – 10×",
            Form::Loops => "Repeat count · 0 loops forever",
            Form::Time(_) => "Start time (ms)",
            Form::Duration => "Total duration (ms)",
            Form::Length(_) => "Hold duration (ms)",
            Form::Delay(_) => "Delay from previous action (ms) · shifts later actions",
            Form::Key(4) => "Macro hotkey · F1 – F11, leave blank to clear",
            Form::Key(_) => "Global hotkey · F1 – F11",
            Form::Point(i) => match self.Current().steps[i].action {
                Act::Delta(..) => "Camera offset · X, Y",
                Act::Move(..) if self.Current().relative => "Mouse offset · X, Y",
                Act::Move(..) => "Mouse position · X, Y",
                Act::Wheel { .. } => "Wheel delta",
                _ => unreachable!(),
            },
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .bg(rgba(0x00000080))
            .child(motion::Enter(
                Col()
                    .w(px(388.))
                    .bg(rgb(0x2b2b2b))
                    .p(px(13.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(0x505050))
                    .gap(px(9.))
                    .child(Label(Name, TEXT).text_size(px(13.)))
                    .when(form != Form::Delete, |s| {
                        s.child(Input::new(&self.field).small())
                    })
                    .when(self.run.error, |s| {
                        s.child(div().text_color(rgb(RED)).child(self.run.notice.clone()))
                    })
                    .child(
                        Row()
                            .justify_end()
                            .gap(px(8.))
                            .child(self.Button("cancel", "", "Cancel", Cmd::Cancel, cx))
                            .child(
                                self.Button(
                                    "save",
                                    "check",
                                    if form == Form::Delete {
                                        "Delete"
                                    } else {
                                        "Save"
                                    },
                                    Cmd::Save,
                                    cx,
                                )
                                .bg(rgb(0x255065))
                                .border_color(rgb(0x3283a6)),
                            ),
                    ),
                "dialog-enter",
            ))
    }
}
fn WindowID(window: &Window) -> Result<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)
        .map_err(|e| anyhow::anyhow!("Read window handle · {e}"))?
        .as_raw()
    else {
        anyhow::bail!("Expected a Win32 window");
    };
    Ok(handle.hwnd.get())
}

fn FullMode(window: &Window) -> bool {
    let Size = window.viewport_size();
    Size.width >= px(720.) && Size.height >= px(500.)
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keep the playhead on the worker's clock between progress reports.
        if let State::Playing(start) = self.run.current
            && !cx.reduce_motion()
        {
            let End = self.range.map_or(self.Current().duration, |range| range.1);
            let Duration = End - self.run.offset;
            let Elapsed =
                (start.elapsed().as_secs_f64() * self.Current().speed * SECOND as f64) as u64;
            let Position = Elapsed.saturating_sub((self.run.cycle - 1) * Duration);
            self.run.time = self.run.offset + Position.min(Duration);
            window.request_animation_frame();
        }

        let Full = FullMode(window);
        Col()
            .size_full()
            .relative()
            .overflow_hidden()
            .font_family("Roboto Flex")
            .text_size(px(12.))
            .text_color(rgb(TEXT))
            .bg(rgb(BG))
            .child(self.Title(Full, cx))
            .when_else(
                Full,
                |s| s.child(self.Workspace(window, cx)),
                |s| s.child(motion::Enter(self.Mini(cx), "mini-enter")),
            )
            .when_some(self.form, |s, f| {
                s.child(self.Dialog(f, cx).with_animation(
                    "scrim",
                    Animation::new(Duration::from_millis(125)).with_easing(ease_in_out),
                    |layer, t| layer.opacity(t),
                ))
            })
    }
}

#[cfg(test)]
mod probe;
