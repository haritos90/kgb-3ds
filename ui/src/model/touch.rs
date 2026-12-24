//! What a tap on the bottom screen stands for.

use super::{Key, Step, Tab};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Touch {
    Tab(Tab),
    Key(Key),
    /// Index into the visible rows, or a job's id.
    Row(usize),
    /// A finger has stayed on this row of keys.
    Hold(usize),
    /// The switch of a visible row, flipped at once.
    Switch(usize),
    Filter(usize),
    /// An arrow beside a field or a row's value.
    Step(Step),
    /// A drag or glide: the list's new offset in pixels.
    Scroll(i32),
    /// The magnifier in a list's header.
    Search,
    /// The control of what follows the last job.
    WhenDone,
    /// The mini-player strip on the Music list: opens Now Playing.
    Playing,
    /// The seek bar where the finger lifted, 0 to 1000.
    Seek(u32),
    /// The volume bar where the finger sits, 0 to 100.
    Volume(u8),
    /// A drag over a picture: how far its window moves.
    Pan {
        x: i32,
        y: i32,
    },
}
