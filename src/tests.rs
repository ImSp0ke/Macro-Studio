use super::*;
use crate::model::{Action, Button, Library, Macro, Recorder};

#[test]
#[ignore = "Read an existing library from MACRO_TEST_LIBRARY without playing it"]
fn LegacyMacrosAreReadOnly() {
    let Path = std::path::PathBuf::from(
        std::env::var_os("MACRO_TEST_LIBRARY").expect("Set MACRO_TEST_LIBRARY to an existing file"),
    );
    let Before = std::fs::read(&Path).unwrap();
    let Data = Library::Load(&Path).unwrap();
    for (i, m) in Data.macros.iter().enumerate() {
        if m.steps.is_empty() {
            continue;
        }
        let Track = m.Compile(None).unwrap();
        assert_eq!(
            Track.events.len(),
            m.steps
                .iter()
                .map(|s| 1 + s.repeats.len() + usize::from(s.action.Hold()))
                .sum::<usize>()
        );
        assert!(Track.events.is_sorted_by_key(|e| e.time));
        let mut Right = false;
        let mut Absolute = 0;
        for event in &Track.events {
            match event.action {
                Action::Click(Button::Right) => Right = event.down,
                Action::Move(..) if Right && !m.relative => Absolute += 1,
                _ => {}
            }
        }
        println!(
            "Macro {}: {} replay events, {} absolute samples inside a right hold",
            i + 1,
            Track.events.len(),
            Absolute
        );
    }
    assert_eq!(Before, std::fs::read(&Path).unwrap());
}

use crate::model::RecordMode;
use windows_sys::Win32::{
    Foundation::POINT,
    UI::{
        Input::{KeyboardAndMouse::*, RAWMOUSE, RAWMOUSE_0, RAWMOUSE_0_0},
        WindowsAndMessaging::*,
    },
};

fn Packet(flags: u32, dx: i32, dy: i32, wheel: i16) -> RAWMOUSE {
    RAWMOUSE {
        lLastX: dx,
        lLastY: dy,
        Anonymous: RAWMOUSE_0 {
            Anonymous: RAWMOUSE_0_0 {
                usButtonFlags: flags as u16,
                usButtonData: wheel as u16,
            },
        },
        ..Default::default()
    }
}

fn Game(recorder: Recorder, duration: u64) -> Macro {
    let mut M = Macro::New("Camera".into());
    M.version = 2;
    M.steps = recorder.Finish(duration);
    M.duration = duration;
    M.Normalize();
    M
}

#[test]
fn RightDragPreservesAllRawSamplesEvenWhenPointerIsLocked() {
    let mut R = Recorder::New();
    let Center = POINT { x: 1553, y: 483 };
    let Key = Action::Key {
        vk: 87,
        scan: 17,
        ext: false,
    };
    R.Capture(20, Key, true);
    native::RecordMousePacket(
        &mut R,
        RecordMode::Game,
        200,
        &Packet(RI_MOUSE_RIGHT_BUTTON_DOWN, 0, 0, 0),
        Center,
    );
    let mut Expected = Vec::new();
    for i in 0..725 {
        let T = 500 + i * 500;
        let X = (i as i32 % 17) - 8;
        let Y = if i % 2 == 0 { 1 } else { -1 };
        native::RecordMousePacket(&mut R, RecordMode::Game, T, &Packet(0, X, Y, 0), Center);
        Expected.push((T, X, Y));
    }
    native::RecordMousePacket(
        &mut R,
        RecordMode::Game,
        365000,
        &Packet(RI_MOUSE_RIGHT_BUTTON_UP, 0, 0, 0),
        Center,
    );
    R.Capture(370000, Key, false);
    let M = Game(R, 400000);
    let Stored: Macro = serde_json::from_slice(&serde_json::to_vec(&M).unwrap()).unwrap();
    assert_eq!(M, Stored);
    let Track = Stored.Compile(None).unwrap();
    let mut Sent = vec![];
    for e in &Track.events {
        let Input = native::BuildInput(e.action, e.down, Track.relative).unwrap();
        if Input.r#type != INPUT_MOUSE {
            continue;
        }
        let Mouse = unsafe { Input.Anonymous.mi };
        assert_eq!(Mouse.dwFlags & MOUSEEVENTF_ABSOLUTE, 0);
        if Mouse.dwFlags & MOUSEEVENTF_MOVE != 0 {
            assert_ne!(Mouse.dwFlags & MOUSEEVENTF_MOVE_NOCOALESCE, 0);
            Sent.push((e.time, Mouse.dx, Mouse.dy));
        }
    }
    assert_eq!(Expected, Sent);
    assert_eq!(Track.events.len(), 729);
    assert_eq!(Track.events[1].action, Action::Click(Button::Right));
    assert!(!Track.events[727].down);
    assert_eq!(Track.events[728].time, 370000);
    println!(
        "Camera loopback · {} of {} packet times and deltas identical, no absolute moves",
        Sent.len(),
        Expected.len()
    );
}

#[test]
fn MixedDragAndRangeKeepEdgesAndCoordinatesSeparate() {
    let mut R = Recorder::New();
    let Mut = RecordMode::Game;
    let Point = POINT { x: 1, y: 1 };
    for (t, flag, x, y) in [
        (10, 0, 5, 0),
        (20, RI_MOUSE_RIGHT_BUTTON_DOWN, 1, -1),
        (30, RI_MOUSE_LEFT_BUTTON_DOWN, 0, 0),
        (40, RI_MOUSE_WHEEL, 3, 2),
        (50, RI_MOUSE_LEFT_BUTTON_UP, 0, 0),
        (60, RI_MOUSE_RIGHT_BUTTON_UP, 7, 1),
        (70, RI_MOUSE_LEFT_BUTTON_DOWN, 0, 0),
        (80, RI_MOUSE_LEFT_BUTTON_UP, 0, 0),
    ] {
        native::RecordMousePacket(&mut R, Mut, t, &Packet(flag, x, y, -120), Point);
    }
    let M = Game(R, 100);
    let Full = M.Compile(None).unwrap();
    let Events = Full
        .events
        .iter()
        .map(|e| (e.action, e.down))
        .collect::<Vec<_>>();
    let Right = Action::Click(Button::Right);
    let Left = Action::Click(Button::Left);
    assert_eq!(
        Events,
        vec![
            (Action::Move(1, 1), true),
            (Right, true),
            (Action::Delta(1, -1), true),
            (Left, true),
            (Action::Delta(3, 2), true),
            (
                Action::Wheel {
                    delta: -120,
                    horizontal: false
                },
                true
            ),
            (Left, false),
            (Action::Delta(7, 1), true),
            (Right, false),
            (Action::Move(1, 1), true),
            (Left, true),
            (Left, false)
        ]
    );
    let Part = M.Compile(Some((35, 45))).unwrap();
    assert_eq!(Part.events[0].action, Right);
    assert!(
        !Part
            .events
            .iter()
            .any(|e| matches!(e.action, Action::Move(..)))
    );
    assert_eq!(
        Part.events
            .iter()
            .filter(|e| !e.down && e.time == 10)
            .count(),
        2
    );
    let mut Invalid = M;
    Invalid.steps[1].len = 1;
    assert!(Invalid.Compile(None).is_err());
}

#[test]
fn RelativeLockedPointerAndWheelRemainRelative() {
    let mut R = Recorder::New();
    let P = POINT { x: 1900, y: 800 };
    native::RecordMousePacket(
        &mut R,
        RecordMode::Relative,
        10,
        &Packet(RI_MOUSE_HWHEEL, -17, 3, 120),
        P,
    );
    native::RecordMousePacket(
        &mut R,
        RecordMode::Relative,
        20,
        &Packet(RI_MOUSE_BUTTON_4_DOWN, 0, 0, 0),
        P,
    );
    let mut M = Macro::New("Locked".into());
    M.relative = true;
    M.steps = R.Finish(90);
    M.duration = 90;
    let Track = M.Compile(None).unwrap();
    let First = Track.events[0];
    let Input = native::BuildInput(First.action, First.down, Track.relative).unwrap();
    let Mouse = unsafe { Input.Anonymous.mi };
    assert_eq!((Mouse.dx, Mouse.dy), (-17, 3));
    assert_eq!(Mouse.dwFlags & MOUSEEVENTF_ABSOLUTE, 0);
    assert_eq!(
        Track.events[1].action,
        Action::Wheel {
            horizontal: true,
            delta: 120
        }
    );
    assert_eq!(Track.events[3].action, Action::Click(Button::Side1));
    assert!(!Track.events[3].down);
}

#[test]
fn SubMillisecondRepeatsAndReleaseOrder() {
    let mut R = Recorder::New();
    let Key = Action::Key {
        vk: 65,
        scan: 30,
        ext: false,
    };
    R.Capture(0, Key, true);
    R.Capture(113, Key, true);
    R.Capture(614, Action::Click(Button::Right), true);
    R.Capture(614, Action::Delta(3, 4), true);
    R.Capture(614, Action::Click(Button::Right), false);
    R.Capture(615, Key, false);
    let Track = Game(R, 800).Compile(None).unwrap();
    assert_eq!(
        Track.events.iter().map(|e| e.time).collect::<Vec<_>>(),
        vec![0, 113, 614, 615, 616, 617]
    );
    assert_eq!(Track.events[4].action, Action::Click(Button::Right));
    assert!(!Track.events[4].down);
}

#[test]
fn LegacyRoundTripAndAbsoluteScreenMapping() {
    let mut M = Macro::New("Desktop".into());
    let mut R = Recorder::New();
    R.Capture(1, Action::Move(12, 24), true);
    R.Capture(2, Action::Click(Button::Left), true);
    R.Capture(4, Action::Click(Button::Left), false);
    M.steps = R.Finish(10);
    M.duration = 10;
    let Track = M.Compile(None).unwrap();
    assert_eq!(Track.events.len(), 3);
    let Input = native::BuildInput(Track.events[0].action, true, false).unwrap();
    assert_ne!(
        unsafe { Input.Anonymous.mi.dwFlags } & MOUSEEVENTF_ABSOLUTE,
        0
    );
    assert_ne!(
        unsafe { Input.Anonymous.mi.dwFlags } & MOUSEEVENTF_VIRTUALDESK,
        0
    );
    assert!(native::BuildInput(Action::Move(i32::MAX, 0), true, false).is_err());
}
