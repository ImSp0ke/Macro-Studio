use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordMode {
    Game,
    Relative,
    Desktop,
}

pub const SECOND: u64 = 1_000_000;
pub const MAX_TIME: u64 = 24 * 60 * 60 * SECOND;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Button {
    Left,
    Right,
    Middle,
    Side1,
    Side2,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Action {
    Key { vk: u16, scan: u16, ext: bool },
    Click(Button),
    Move(i32, i32),
    Delta(i32, i32),
    Wheel { delta: i32, horizontal: bool },
}
impl Action {
    pub fn Hold(self) -> bool {
        matches!(self, Self::Key { .. } | Self::Click(_))
    }
    pub fn Lane(self) -> usize {
        match self {
            Self::Key { .. } => 0,
            Self::Click(_) => 1,
            Self::Move(..) | Self::Delta(..) => 2,
            Self::Wheel { .. } => 3,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub at: u64,
    pub len: u64,
    pub action: Action,
    pub repeats: Vec<u64>,
}
impl Step {
    pub fn End(&self) -> u64 {
        self.at + self.len
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Macro {
    pub version: u32,
    pub name: String,
    pub relative: bool,
    pub speed: f64,
    pub loops: u32,
    pub shortcut: Option<u32>,
    pub duration: u64,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Library {
    pub version: u32,
    pub macros: Vec<Macro>,
    pub selected: usize,
    pub global: [u32; 4],
}

impl Library {
    pub fn New() -> Self {
        Self {
            version: 1,
            macros: vec![Macro::New("Macro 01".into())],
            selected: 0,
            global: [0x77, 0x78, 0x79, 0x7a],
        }
    }
    pub fn Validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 && self.selected < self.macros.len(),
            "Invalid library version or macro index"
        );
        let mut Names = HashSet::new();
        let mut Keys = HashSet::new();
        for key in self
            .global
            .into_iter()
            .chain(self.macros.iter().filter_map(|m| m.shortcut))
        {
            ensure!(
                (0x70..=0x7a).contains(&key) && Keys.insert(key),
                "Invalid or duplicate shortcut. Choose an unused key (F1 – F11)."
            );
        }
        for m in &self.macros {
            m.Validate()
                .with_context(|| format!("Macro “{}”", m.name))?;
            ensure!(
                Names.insert(&m.name),
                "A macro named “{}” already exists",
                m.name
            );
        }
        Ok(())
    }
    pub fn Path() -> Result<PathBuf> {
        Ok(PathBuf::from(std::env::var("LOCALAPPDATA")?)
            .join("MacroStudio")
            .join("library.json"))
    }
    pub fn Load(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self::New());
        }
        let Data: Self = serde_json::from_slice(&fs::read(path)?)?;
        Data.Validate()?;
        Ok(Data)
    }
    pub fn Unique(&self, base: &str) -> String {
        if !self.macros.iter().any(|m| m.name == base) {
            return base.to_owned();
        }
        let mut N = 2;
        while self
            .macros
            .iter()
            .any(|m| m.name == format!("{base} ({N})"))
        {
            N += 1;
        }
        format!("{base} ({N})")
    }
}

pub fn Save(path: &Path, data: &impl Serialize) -> Result<()> {
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let Dir = path.parent().context("Missing destination directory")?;
    fs::create_dir_all(Dir)?;
    let Temp = Dir.join(format!(
        ".macro-studio-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut File = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&Temp)?;
    File.write_all(&serde_json::to_vec(data)?)?;
    File.sync_all()?;
    drop(File);
    let From: Vec<_> = Temp.as_os_str().encode_wide().chain([0]).collect();
    let To: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    if unsafe {
        MoveFileExW(
            From.as_ptr(),
            To.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("Cannot save to {}", path.display()));
    }
    Ok(())
}

//----------< Recording >--------------------------------------------------
pub struct Recorder {
    pub steps: Vec<Step>,
    held: HashMap<Action, usize>,
    last: Option<u64>,
}
impl Recorder {
    pub fn New() -> Self {
        Self {
            steps: Vec::new(),
            held: HashMap::new(),
            last: None,
        }
    }
    pub fn RightHeld(&self) -> bool {
        self.held.contains_key(&Action::Click(Button::Right))
    }
    pub fn Capture(&mut self, at: u64, action: Action, down: bool) {
        // Preserve packet order when multiple edges share one timestamp.
        let at = match self.last {
            Some(previous) => at.max(previous + 1),
            None => at,
        };
        self.last = Some(at);
        if action.Hold() {
            if !down {
                // A key already held when recording began has no recorded press.
                if let Some(index) = self.held.remove(&action) {
                    let Step = &mut self.steps[index];
                    Step.len = (at - Step.at).max(1);
                    Step.repeats.retain(|v| *v < Step.len);
                }
                return;
            }
            if let Some(index) = self.held.get(&action) {
                let Step = &mut self.steps[*index];
                Step.repeats.push(at - Step.at);
                return;
            }
            self.held.insert(action, self.steps.len());
        }
        self.steps.push(Step {
            at,
            action,
            len: 0,
            repeats: Vec::new(),
        });
    }
    pub fn Finish(mut self, end: u64) -> Vec<Step> {
        let end = match self.last {
            Some(last) => end.max(last + 1),
            None => end,
        };
        for index in self.held.into_values() {
            let Step = &mut self.steps[index];
            Step.len = (end - Step.at).max(1);
            Step.repeats.retain(|v| *v < Step.len);
        }
        self.steps
    }
}

//----------< Timeline >--------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub time: u64,
    pub action: Action,
    pub down: bool,
}
pub struct Track {
    pub events: Vec<Event>,
    pub duration: u64,
    pub speed: f64,
    pub loops: u32,
    pub relative: bool,
}

impl Macro {
    pub fn New(name: String) -> Self {
        Self {
            version: 1,
            name,
            relative: false,
            speed: 1.,
            loops: 1,
            shortcut: None,
            duration: 0,
            steps: vec![],
        }
    }
    pub fn Normalize(&mut self) {
        self.steps.sort_by_key(|s| s.at);
        if self.steps.is_empty() {
            self.duration = 0;
        }
        for step in &self.steps {
            self.duration = self.duration.max(step.End());
        }
    }
    pub fn Validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 || self.version == 2 && !self.relative,
            "Unsupported macro version {}",
            self.version
        );
        ensure!(
            !self.name.trim().is_empty() && !self.name.contains(char::is_control),
            "Enter a valid macro name"
        );
        ensure!(
            (0.1..=10.).contains(&self.speed) && self.duration <= MAX_TIME,
            "Speed or duration out of range"
        );
        ensure!(
            self.shortcut.is_none_or(|v| (0x70..=0x7a).contains(&v)),
            "Invalid hotkey"
        );
        let mut Ends = HashMap::new();
        let mut Last = 0;
        for (i, s) in self.steps.iter().enumerate() {
            ensure!(
                s.at >= Last && s.at <= self.duration && s.len <= self.duration - s.at,
                "Invalid time at step {}",
                i + 1
            );
            Last = s.at;
            ensure!(
                self.version == 2 || !matches!(s.action, Action::Delta(..)),
                "Camera movement requires format 2"
            );
            if self.version == 2 {
                let Camera = Ends
                    .get(&Action::Click(Button::Right))
                    .is_some_and(|end| *end > s.at);
                ensure!(
                    !matches!(s.action, Action::Move(..)) || !Camera,
                    "Desktop move inside a camera drag at step {}",
                    i + 1
                );
                ensure!(
                    !matches!(s.action, Action::Delta(..)) || Camera,
                    "Camera movement outside a right hold at step {}",
                    i + 1
                );
            }
            ensure!(
                s.action.Hold() == (s.len > 0),
                "Invalid hold duration at step {}",
                i + 1
            );
            ensure!(
                s.repeats.is_sorted() && s.repeats.iter().all(|v| *v < s.len),
                "Invalid repeat timing at step {}",
                i + 1
            );
            if let Action::Key { vk, scan, .. } = s.action {
                ensure!(
                    (1..=254).contains(&vk) && scan <= 255,
                    "Invalid key code at step {}",
                    i + 1
                );
            }
            if s.action.Hold() && Ends.insert(s.action, s.End()).is_some_and(|end| end > s.at) {
                bail!("Step {} overlaps another press of the same key", i + 1);
            }
        }
        Ok(())
    }
    pub fn Compile(&self, range: Option<(u64, u64)>) -> Result<Track> {
        self.Validate()?;
        let (Start, End) = match range {
            Some(r) => r,
            None => (0, self.duration),
        };
        ensure!(
            End > Start && End <= self.duration,
            "Invalid playback range"
        );
        let mut Events = vec![];
        for s in &self.steps {
            if s.at >= End && !(range.is_none() && s.at == End) {
                break;
            }
            if s.at < Start && s.End() <= Start {
                continue;
            }
            Events.push(Event {
                time: s.at.saturating_sub(Start),
                action: s.action,
                down: true,
            });
            if s.action.Hold() {
                for r in &s.repeats {
                    let T = s.at + r;
                    if T >= Start && T < End {
                        Events.push(Event {
                            time: T - Start,
                            action: s.action,
                            down: true,
                        });
                    }
                }
                Events.push(Event {
                    time: s.End().min(End) - Start,
                    action: s.action,
                    down: false,
                });
            }
        }
        ensure!(!Events.is_empty(), "No actions to play in this range");
        Events.sort_by_key(|e| e.time);
        let InCamera = self.version == 2
            && Events
                .iter()
                .take_while(|e| e.time == 0)
                .any(|e| e.action == Action::Click(Button::Right) && e.down);
        if !self.relative
            && !InCamera
            && Start > 0
            && !matches!(Events[0].action, Action::Move(..))
            && let Some(step) = self
                .steps
                .iter()
                .rev()
                .find(|s| s.at < Start && matches!(s.action, Action::Move(..)))
        {
            Events.insert(
                0,
                Event {
                    time: 0,
                    action: step.action,
                    down: true,
                },
            );
        }
        Ok(Track {
            events: Events,
            duration: End - Start,
            speed: self.speed,
            loops: self.loops,
            relative: self.relative,
        })
    }
}

pub fn Time(t: u64) -> String {
    format!(
        "{:02}:{:02}.{:03}",
        t / SECOND / 60,
        t / SECOND % 60,
        t / 1000 % 1000
    )
}
