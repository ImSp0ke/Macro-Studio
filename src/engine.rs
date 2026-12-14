use crate::{
    model::{Action, MAX_TIME, RecordMode, Step, Track},
    native::{self, Capture, Inject},
};
use anyhow::{Context, Result, bail, ensure};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{
    io,
    ptr::null_mut,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer,
    TIMER_ALL_ACCESS,
};
use windows_sys::Win32::{
    Foundation::*,
    Media::{timeBeginPeriod, timeEndPeriod},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub enum Command {
    Bind(Vec<(i32, u32)>),
    Record(RecordMode),
    Play(Track),
    Pause,
    Stop,
    Quit,
}
pub enum Reply {
    Hot(i32),
    Armed,
    Recording(u64, usize),
    Playing(u64, u64, Instant),
    Paused(String),
    Finished(u64, Vec<Step>),
    Idle,
    Error(String),
    Bound,
}

pub struct Engine {
    sender: Sender<Command>,
    pub events: Receiver<Reply>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Engine {
    pub fn New() -> Result<Self> {
        let (Sender, Commands) = mpsc::channel();
        let (Reports, Events) = mpsc::channel();
        let Handle = thread::Builder::new()
            .name("MacroInput".into())
            .spawn(move || {
                let mut Worker = Worker {
                    reports: Reports,
                    commands: Commands,
                    keys: vec![],
                    mode: Mode::Idle,
                    report: Instant::now(),
                };
                if let Err(error) = Worker.Run() {
                    Worker.Fail(error);
                }
                if let Err(error) = Worker.Unbind() {
                    native::Warn(&format!("Unregister hotkeys · {error:#}"));
                }
            })?;
        Ok(Self {
            sender: Sender,
            events: Events,
            worker: Some(Handle),
        })
    }
    pub fn Send(&self, command: Command) -> Result<()> {
        self.sender
            .send(command)
            .map_err(|_| anyhow::anyhow!("Input worker stopped"))
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        if self.sender.send(Command::Quit).is_err() {
            eprintln!("WARN Input worker already stopped");
        }
        if let Some(handle) = self.worker.take()
            && handle.join().is_err()
        {
            native::Warn("Input worker crashed");
        }
    }
}

//----------< Playback clock >--------------------------------------------------
struct DeadlineTimer(OwnedHandle);
impl DeadlineTimer {
    fn New() -> Result<Self> {
        let Handle = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if Handle.is_null() {
            return Err(io::Error::last_os_error())
                .context("Create high-resolution playback timer");
        }
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(Handle) }))
    }
    fn Wait(&self, deadline: Instant) -> Result<()> {
        // Sleep against an absolute playback origin, keeping the message queue responsive.
        const EDGE: Duration = Duration::from_micros(400);
        let Left = deadline.saturating_duration_since(Instant::now());
        if Left > EDGE {
            let Due = -(((Left - EDGE).as_nanos() / 100).max(1) as i64);
            let Handle = self.0.as_raw_handle();
            if unsafe { SetWaitableTimer(Handle, &Due, 0, None, std::ptr::null(), 0) } == 0 {
                return Err(io::Error::last_os_error()).context("Schedule next event");
            }
            match unsafe {
                MsgWaitForMultipleObjectsEx(1, &Handle, 8, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
            } {
                WAIT_FAILED => {
                    return Err(io::Error::last_os_error()).context("Wait for playback event");
                }
                WAIT_OBJECT_0 => {}
                _ => return Ok(()),
            }
        }
        while Instant::now() < deadline {
            std::hint::spin_loop();
        }
        Ok(())
    }
}

struct Player {
    timer: DeadlineTimer,
    track: Track,
    target: HWND,
    start: Instant,
    paused: Option<Instant>,
    index: usize,
    cycle: u64,
    pressed: Vec<Action>,
    restore: Vec<Action>,
}
impl Player {
    fn New(track: Track) -> Result<Self> {
        let Target = unsafe { GetForegroundWindow() };
        ensure!(
            !Target.is_null() && !native::Own(Target),
            "Focus the target window and press the play shortcut"
        );
        Self::ForTarget(track, Target)
    }
    fn ForTarget(track: Track, target: HWND) -> Result<Self> {
        let Timer = DeadlineTimer::New()?;
        ensure!(
            unsafe { timeBeginPeriod(1) } == 0,
            "Cannot start high-resolution timer"
        );
        Ok(Self {
            timer: Timer,
            track,
            target,
            start: Instant::now(),
            paused: None,
            index: 0,
            cycle: 0,
            pressed: vec![],
            restore: vec![],
        })
    }
    fn Release(&mut self) -> Result<()> {
        let mut Errors = vec![];
        for action in self.pressed.drain(..).rev() {
            if let Err(error) = Inject(action, false, self.track.relative) {
                Errors.push(error.to_string());
            }
        }
        ensure!(
            Errors.is_empty(),
            "Could not release keys · {}",
            Errors.join(" / ")
        );
        Ok(())
    }
    fn Pause(&mut self) -> Result<()> {
        if self.paused.is_none() {
            self.paused = Some(Instant::now());
            self.restore.clone_from(&self.pressed);
            self.Release()?;
        }
        Ok(())
    }
    fn Resume(&mut self) -> Result<()> {
        let Paused = self.paused.context("Playback is not paused")?;
        ensure!(
            self.target == unsafe { GetForegroundWindow() },
            "The target window is not focused"
        );
        for key in self.restore.drain(..) {
            Inject(key, true, self.track.relative)?;
            self.pressed.push(key);
        }
        self.start += Paused.elapsed();
        self.paused = None;
        Ok(())
    }
    fn WaitNext(&self) -> Result<()> {
        let T = match self.track.events.get(self.index) {
            Some(event) => event.time,
            None => self.track.duration,
        };
        let Target = (self.cycle * self.track.duration + T) as f64 / self.track.speed;
        self.timer
            .Wait(self.start + Duration::from_secs_f64(Target / 1e6))
    }
    fn Tick(
        &mut self,
        focused: impl Fn(HWND) -> bool,
        mut send: impl FnMut(Action, bool, bool) -> Result<()>,
    ) -> Result<(bool, u64)> {
        let Elapsed = self.start.elapsed().as_secs_f64() * self.track.speed * 1e6;
        for _ in 0..256 {
            let Pos = (Elapsed as u64).saturating_sub(self.cycle * self.track.duration);
            if self.index == self.track.events.len() {
                if Pos < self.track.duration {
                    return Ok((false, Pos));
                }
                if self.track.loops != 0 && self.cycle + 1 >= self.track.loops as u64 {
                    return Ok((true, self.track.duration));
                }
                self.index = 0;
                self.cycle += 1;
                continue;
            }
            let E = self.track.events[self.index];
            if E.time > Pos || !focused(self.target) {
                return Ok((false, Pos));
            }
            send(E.action, E.down, self.track.relative)
                .with_context(|| format!("Playback event #{}", self.index + 1))?;
            if E.action.Hold() {
                if E.down {
                    if !self.pressed.contains(&E.action) {
                        self.pressed.push(E.action);
                    }
                } else {
                    self.pressed.retain(|k| *k != E.action);
                }
            }
            self.index += 1;
        }
        Ok((
            false,
            (Elapsed as u64).saturating_sub(self.cycle * self.track.duration),
        ))
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        if let Err(error) = self.Release() {
            native::Warn(&format!("Emergency stop · {error:#}"));
        }
        if unsafe { timeEndPeriod(1) } != 0 {
            native::Warn("Could not stop high-resolution timer");
        }
    }
}

enum Mode {
    Idle,
    Arming(Instant, Command),
    Recording(Capture),
    Playing(Player),
}
struct Worker {
    reports: Sender<Reply>,
    commands: Receiver<Command>,
    keys: Vec<(i32, u32)>,
    mode: Mode,
    report: Instant,
}
impl Worker {
    fn Report(&self, value: Reply) {
        if self.reports.send(value).is_err() {
            eprintln!("WARN Window closed");
        }
    }
    fn Fail(&mut self, error: anyhow::Error) {
        self.mode = Mode::Idle;
        self.Report(Reply::Error(format!("{error:#}")));
    }
    fn Unbind(&mut self) -> Result<()> {
        while let Some((id, key)) = self.keys.pop() {
            if unsafe { UnregisterHotKey(null_mut(), id) } == 0 {
                return Err(io::Error::last_os_error())
                    .with_context(|| format!("Cannot unregister F{}", key - 111));
            }
        }
        Ok(())
    }
    fn Execute(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Stop => {
                let Old = std::mem::replace(&mut self.mode, Mode::Idle);
                if let Mode::Recording(capture) = Old {
                    let (End, Steps) = capture.Finish();
                    self.Report(Reply::Finished(End, Steps));
                } else {
                    drop(Old);
                    self.Report(Reply::Idle);
                }
            }
            Command::Bind(keys) => {
                ensure!(
                    matches!(self.mode, Mode::Idle),
                    "Stop recording or playback before changing shortcuts"
                );
                self.Unbind()?;
                // Register emergency stop first.
                for (id, key) in keys {
                    if unsafe { RegisterHotKey(null_mut(), id, MOD_NOREPEAT, key) } == 0 {
                        let Error = io::Error::last_os_error();
                        self.Unbind()?;
                        return Err(Error).with_context(|| {
                            format!("Cannot register F{} · Reassign it in Shortcuts", key - 111)
                        });
                    }
                    self.keys.push((id, key));
                }
                self.Report(Reply::Bound);
            }
            Command::Pause => {
                if let Mode::Playing(player) = &mut self.mode {
                    if player.paused.is_none() {
                        player.Pause()?;
                        self.Report(Reply::Paused("Playback paused".into()));
                    } else if player.target == unsafe { GetForegroundWindow() } {
                        player.Resume()?;
                        self.report = Instant::now() - Duration::from_secs(1);
                    } else {
                        self.Report(Reply::Paused(
                            "Return to the original window and press the pause shortcut".into(),
                        ));
                    }
                }
            }
            Command::Quit => unreachable!(),
            other => {
                ensure!(
                    matches!(self.mode, Mode::Idle),
                    "Stop the current task first"
                );
                ensure!(
                    self.keys.iter().any(|k| k.0 == 4),
                    "Stop hotkey unavailable. Check Shortcuts."
                );
                if native::Own(unsafe { GetForegroundWindow() }) {
                    self.mode = Mode::Arming(Instant::now() + Duration::from_secs(2), other);
                    self.Report(Reply::Armed);
                } else {
                    self.Start(other)?;
                }
            }
        }
        Ok(())
    }
    fn Start(&mut self, command: Command) -> Result<()> {
        self.report = Instant::now() - Duration::from_secs(1);
        self.mode = match command {
            Command::Record(mode) => Mode::Recording(Capture::Begin(
                mode,
                self.keys.iter().map(|k| k.1).collect(),
            )?),
            Command::Play(track) => Mode::Playing(Player::New(track)?),
            _ => bail!("Invalid recording or playback command"),
        };
        Ok(())
    }
    fn Step(&mut self) -> Result<()> {
        let Update = self.report.elapsed() >= Duration::from_millis(32);
        if Update {
            self.report = Instant::now();
        }
        match &mut self.mode {
            Mode::Arming(at, _) if Instant::now() >= *at => {
                if let Mode::Arming(_, cmd) = std::mem::replace(&mut self.mode, Mode::Idle) {
                    self.Start(cmd)?;
                }
            }
            Mode::Recording(capture) if Update => {
                let (Time, N) = capture.Progress();
                ensure!(Time < MAX_TIME, "Recording exceeds the 24 hour limit");
                self.Report(Reply::Recording(Time, N));
            }
            Mode::Playing(player) if player.paused.is_none() => {
                if unsafe { GetForegroundWindow() } != player.target {
                    player.Pause()?;
                    self.Report(Reply::Paused(
                        "Focus lost · Keys released. Return to the target and resume.".into(),
                    ));
                } else {
                    let (Done, Time) =
                        player.Tick(|target| unsafe { GetForegroundWindow() } == target, Inject)?;
                    let Cycle = player.cycle + 1;
                    if Done {
                        self.mode = Mode::Idle;
                        self.Report(Reply::Idle);
                    } else if Update {
                        let Start = player.start;
                        self.Report(Reply::Playing(Time, Cycle, Start));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn Hotkey(&mut self, id: i32) -> Result<()> {
        match id {
            4 => self.Execute(Command::Stop)?,
            3 => self.Execute(Command::Pause)?,
            1 if matches!(self.mode, Mode::Recording(_)) => self.Execute(Command::Stop)?,
            2 if matches!(self.mode, Mode::Playing(_)) => self.Execute(Command::Stop)?,
            _ if matches!(self.mode, Mode::Idle) => self.Report(Reply::Hot(id)),
            _ => {}
        }
        Ok(())
    }
    fn Run(&mut self) -> Result<()> {
        loop {
            let mut Msg = MSG::default();
            for _ in 0..256 {
                if unsafe { PeekMessageW(&mut Msg, null_mut(), 0, 0, PM_REMOVE) } == 0 {
                    break;
                }
                if Msg.message == WM_HOTKEY {
                    if let Err(error) = self.Hotkey(Msg.wParam as i32) {
                        self.Fail(error);
                    }
                } else {
                    if Msg.message == WM_INPUT
                        && let Mode::Recording(c) = &self.mode
                        && let Err(error) = c.ReadRaw(&Msg)
                    {
                        self.Fail(error);
                    }
                    unsafe {
                        TranslateMessage(&Msg);
                        DispatchMessageW(&Msg);
                    }
                }
            }
            loop {
                match self.commands.try_recv() {
                    Ok(Command::Quit) | Err(TryRecvError::Disconnected) => {
                        self.mode = Mode::Idle;
                        return Ok(());
                    }
                    Err(TryRecvError::Empty) => break,
                    Ok(cmd) => {
                        if let Err(error) = self.Execute(cmd) {
                            self.Fail(error);
                        }
                    }
                }
            }
            if let Err(error) = self.Step() {
                self.Fail(error);
            }
            if let Mode::Playing(player) = &self.mode
                && player.paused.is_none()
            {
                if let Err(error) = player.WaitNext() {
                    self.Fail(error);
                }
                continue;
            }
            if unsafe {
                MsgWaitForMultipleObjectsEx(
                    0,
                    std::ptr::null(),
                    16,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            } == WAIT_FAILED
            {
                return Err(io::Error::last_os_error()).context("Input message loop failed");
            }
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "Windows playback wake-up timing benchmark"]
fn SampleClock() {
    assert_eq!(unsafe { timeBeginPeriod(1) }, 0);
    let Timer = DeadlineTimer::New().unwrap();
    let Start = Instant::now();
    let mut Late = Vec::new();
    let mut Bursts = 0;
    for i in 1..=2000 {
        let Due = i * 500;
        if Start.elapsed().as_micros() >= Due {
            Bursts += 1;
        }
        while Start.elapsed().as_micros() < Due {
            Timer
                .Wait(Start + Duration::from_micros(Due as u64))
                .unwrap();
        }
        Late.push(Start.elapsed().as_micros() - Due);
    }
    Late.sort();
    println!(
        "2 kHz dry-run · already due {Bursts}/2000, lateness µs p50 {}, p95 {}, p99 {}, max {}",
        Late[999], Late[1899], Late[1979], Late[1999]
    );
    assert_eq!(unsafe { timeEndPeriod(1) }, 0);
}

#[cfg(test)]
#[test]
#[ignore = "Timed camera replay to a memory buffer, no OS injection"]
fn TimedCameraReplay() {
    use crate::model::Event;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOUSEEVENTF_MOVE, MOUSEEVENTF_MOVE_NOCOALESCE,
    };

    let Events: Vec<_> = (1..=725)
        .map(|i| Event {
            time: i * 500,
            action: Action::Delta((i % 17) as i32 - 8, if i % 2 == 0 { 1 } else { -1 }),
            down: true,
        })
        .collect();
    let Track = Track {
        events: Events.clone(),
        duration: 363_000,
        speed: 1.,
        loops: 2,
        relative: false,
    };
    let mut Observed = Vec::with_capacity(Events.len() * 2);
    let mut Timed = Player::ForTarget(Track, null_mut()).unwrap();
    let Start = Timed.start;

    loop {
        let (Done, _) = Timed
            .Tick(
                |_| true,
                |action, down, relative| {
                    let Input = native::BuildInput(action, down, relative)?;
                    let M = unsafe { Input.Anonymous.mi };
                    Observed.push((Start.elapsed().as_micros(), M.dx, M.dy, M.dwFlags));
                    Ok(())
                },
            )
            .unwrap();
        if Done {
            break;
        }
        assert!(
            Start.elapsed() < Duration::from_secs(5),
            "Scheduler did not finish"
        );
        Timed.WaitNext().unwrap();
    }

    assert_eq!(Observed.len(), Events.len() * 2);
    let mut Late = vec![];
    for (i, (elapsed, x, y, flags)) in Observed.iter().enumerate() {
        let E = Events[i % Events.len()];
        assert_eq!(E.action, Action::Delta(*x, *y));
        assert_eq!(*flags, MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE);
        let Due = E.time + (i / Events.len()) as u64 * Timed.track.duration;
        assert!(*elapsed >= Due as u128);
        Late.push(*elapsed - Due as u128);
    }
    Late.sort_unstable();
    println!(
        "Timed replay · {} samples over 2 passes in order, p95 lateness {} µs",
        Observed.len(),
        Late[Late.len() * 95 / 100]
    );
}
