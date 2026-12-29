//! How often the screen shows a new picture. CEF doesn't tell, so this asks the Wayland compositor over a connection of
//! its own.

use cef::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    io::{Error, Read, Result, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};

/// In thousandths of a hertz, like Wayland's own.
const USUAL_RATE: u32 = 60_000;
/// The interface waits for the answer.
const TIMEOUT: Duration = Duration::from_millis(50);

const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;
const FIRST_SYNC: u32 = 3;
const FIRST_OUTPUT: u32 = 4;
const OUTPUT: &[u8] = b"wl_output\0";

thread_local! {
    /// By the place of the screen's corner.
    static FRAME_TIMES: RefCell<HashMap<(i32, i32), Duration>> = RefCell::default();
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Screen {
    corner: (i32, i32),
    rate: u32,
}

/// The time between two pictures of this screen.
// shortcut: X11 counts as 60 Hz, and a rate changed in the system's settings only applies after a restart. Ask again
// now and then if that ever bothers someone.
pub fn frame_time(display: Option<Display>) -> Duration {
    let Rect { x, y, .. } = display.map(|display| display.bounds()).unwrap_or_default();
    if let Some(known) = FRAME_TIMES.with_borrow(|known| known.get(&(x, y)).copied()) {
        return known;
    }
    let screens = connect().and_then(screens).unwrap_or_default();
    let same = screens.iter().find(|screen| screen.corner == (x, y));
    let rate = same.or(screens.iter().max_by_key(|screen| screen.rate)).map_or(0, |screen| screen.rate);
    let time = Duration::from_secs_f64(1000.0 / if rate > 0 { rate } else { USUAL_RATE } as f64);
    FRAME_TIMES.with_borrow_mut(|known| known.insert((x, y), time));
    time
}

/// When to draw after `now`, a whole number of frames after `due`. Frames that took too long are left out, which leaves
/// time for the pointer and keyboard.
pub fn next_frame(due: Instant, now: Instant, frame_time: Duration) -> Instant {
    let late = now.saturating_duration_since(due).as_nanos() % frame_time.as_nanos();
    now + frame_time - Duration::from_nanos(late as u64)
}

fn connect() -> Result<UnixStream> {
    let name = env::var_os("WAYLAND_DISPLAY").ok_or_else(|| Error::other("not on Wayland"))?;
    // An absolute name replaces the folder.
    UnixStream::connect(Path::new(&env::var_os("XDG_RUNTIME_DIR").unwrap_or_default()).join(name))
}

fn screens(mut stream: UnixStream) -> Result<Vec<Screen>> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    send(&mut stream, DISPLAY, 1, &[REGISTRY])?;
    send(&mut stream, DISPLAY, 0, &[FIRST_SYNC])?;
    let mut names = Vec::new();
    receive(&mut stream, FIRST_SYNC, |object, event, body| {
        // The name of the global, then the length and text of its kind.
        if (object, event) == (REGISTRY, 0) && body.get(8..).is_some_and(|kind| kind.starts_with(OUTPUT)) {
            names.push(number(body, 0));
        }
    })?;

    for (name, id) in names.iter().zip(FIRST_OUTPUT..) {
        send(&mut stream, REGISTRY, 0, &[&[*name], &text(OUTPUT)[..], &[1, id]].concat())?;
    }
    let last_sync = FIRST_OUTPUT + names.len() as u32;
    send(&mut stream, DISPLAY, 0, &[last_sync])?;
    let mut screens = vec![Screen::default(); names.len()];
    receive(&mut stream, last_sync, |object, event, body| {
        let index = object.checked_sub(FIRST_OUTPUT).map(|index| index as usize);
        let Some(screen) = index.and_then(|index| screens.get_mut(index)) else { return };
        match event {
            0 => screen.corner = (number(body, 0) as i32, number(body, 1) as i32),
            // Only the mode in use.
            1 if number(body, 0) & 1 != 0 => screen.rate = number(body, 3),
            _ => {}
        }
    })?;
    Ok(screens)
}

fn number(body: &[u8], index: usize) -> u32 {
    let bytes = body.get(4 * index..4 * index + 4).and_then(|bytes| bytes.try_into().ok());
    bytes.map_or(0, u32::from_ne_bytes)
}

/// A text's length, and then the text itself.
fn text(bytes: &[u8]) -> Vec<u32> {
    let words = bytes.len().div_ceil(4);
    let mut padded = bytes.to_vec();
    padded.resize(4 * words, 0);
    [bytes.len() as u32].into_iter().chain((0..words).map(|index| number(&padded, index))).collect()
}

/// Each message starts with its object, and then its length and kind in one number.
fn send(stream: &mut impl Write, object: u32, request: u32, arguments: &[u32]) -> Result<()> {
    let length = 8 + 4 * arguments.len() as u32;
    let words = [&[object, length << 16 | request], arguments].concat();
    stream.write_all(&words.into_iter().flat_map(u32::to_ne_bytes).collect::<Vec<u8>>())
}

/// Passes on what arrives until the compositor answers this sync.
fn receive(stream: &mut impl Read, sync: u32, mut each: impl FnMut(u32, u32, &[u8])) -> Result<()> {
    loop {
        let mut head = [0; 8];
        stream.read_exact(&mut head)?;
        let (object, kind) = (number(&head, 0), number(&head, 1));
        let mut body = vec![0; (kind >> 16).saturating_sub(8) as usize];
        stream.read_exact(&mut body)?;
        match (object, kind & 0xFFFF) {
            (DISPLAY, 0) => return Err(Error::other("the compositor refused")),
            (object, _) if object == sync => return Ok(()),
            (object, event) => each(object, event, &body),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_rate_of_each_screen() {
        let (ours, mut compositor) = UnixStream::pair().unwrap();
        let mut event = |object, event, body: &[u32]| send(&mut compositor, object, event, body).unwrap();
        event(REGISTRY, 0, &[&[7], &text(b"wl_seat\0")[..], &[5]].concat());
        event(REGISTRY, 0, &[&[8], &text(OUTPUT)[..], &[4]].concat());
        event(REGISTRY, 0, &[&[9], &text(OUTPUT)[..], &[4]].concat());
        event(FIRST_SYNC, 0, &[0]);
        event(FIRST_OUTPUT, 0, &[1920, -5i32 as u32, 0, 0, 0]);
        event(FIRST_OUTPUT, 1, &[2, 1920, 1080, 50_000]);
        event(FIRST_OUTPUT, 1, &[1, 1920, 1080, 143_981]);
        event(FIRST_OUTPUT + 1, 1, &[3, 1920, 1080, 60_000]);
        event(FIRST_OUTPUT + 2, 0, &[0]);
        let found = screens(ours).unwrap();
        assert_eq!(found, [Screen { corner: (1920, -5), rate: 143_981 }, Screen { corner: (0, 0), rate: 60_000 }]);
    }

    #[test]
    fn frames_keep_their_rhythm() {
        let (start, frame) = (Instant::now(), Duration::from_millis(10));
        let after = |late| next_frame(start, start + Duration::from_millis(late), frame) - start;
        assert_eq!(after(0), frame);
        assert_eq!(after(3), frame);
        assert_eq!(after(24), 3 * frame);
    }
}
