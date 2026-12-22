//! Luma3DS's homebrew loader, told which `.3dsx` runs next.

use std::io;

use ctru_sys::{Handle, envIsHomebrew, getThreadCommandBuffer, svcCloseHandle, svcConnectToPort, svcSendSyncRequest};
use libc::memcpy;
use server::loader::{Message, PORT, card_path};

use super::result::check;

/// A reply's words: its header, then its result.
const REPLY_WORDS: usize = 2;

/// Sends one request over `session`; the loader's result.
fn send(session: Handle, message: &Message) -> io::Result<()> {
    let request = [message.header, message.descriptor, message.bytes.as_ptr() as u32];
    // SAFETY: takes nothing; returns this thread's own buffer.
    let buffer = unsafe { getThreadCommandBuffer() };
    // SAFETY: the buffer holds 64 words; three are written.
    unsafe { memcpy(buffer.cast(), request.as_ptr().cast(), size_of_val(&request)) };
    // SAFETY: an open session; `message.bytes` outlives the call.
    check(unsafe { svcSendSyncRequest(session) })?;
    let mut reply = [0u32; REPLY_WORDS];
    // SAFETY: the reply's two words, into a live local.
    unsafe { memcpy(reply.as_mut_ptr().cast(), buffer.cast(), size_of_val(&reply)) };
    check(reply[1] as i32)
}

/// Sends `messages` until a refusal; none only checks the port.
pub fn tell(messages: &[Message]) -> io::Result<()> {
    let mut session: Handle = 0;
    // SAFETY: a live local and a zero-ended name.
    check(unsafe { svcConnectToPort(&raw mut session, PORT.as_ptr()) })?;
    let sent = messages.iter().try_for_each(|message| send(session, message));
    // SAFETY: closes the session opened above, once.
    let closed = check(unsafe { svcCloseHandle(session) });
    sent.and(closed)
}

/// The card path of the `.3dsx` the app runs as.
pub fn own_program() -> Option<String> {
    let started = std::env::args_os().next().filter(|_| runs_as_homebrew())?;
    card_path(started.to_str()?).map(Into::into)
}

/// Whether the app runs as a `.3dsx`.
pub fn runs_as_homebrew() -> bool {
    // SAFETY: reads the launch environment; takes nothing.
    unsafe { envIsHomebrew() }
}
