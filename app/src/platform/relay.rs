//! A console state any thread sends, without waiting for another.

use std::sync::Mutex;

use server::lock::LockExt;

/// How a call ended: done, or the console's result code.
pub type Answer = Result<(), i32>;

struct Wish<T> {
    wanted: T,
    /// What the last call set, or sets now.
    sent: T,
    /// No call has begun for what is wanted.
    is_due: bool,
    is_calling: bool,
    /// How the call for the newest wish ended.
    answer: Option<Answer>,
    /// The last wish was made.
    is_settled: bool,
}

impl<T: Copy + PartialEq> Wish<T> {
    fn want(&mut self, value: T) -> bool {
        if !self.is_settled {
            (self.wanted, self.is_due, self.answer) = (value, value != self.sent, None);
        }
        self.is_due
    }
}

/// One state of the console; any thread may send it.
pub struct Relay<T>(Mutex<Wish<T>>);

impl<T: Copy + PartialEq> Relay<T> {
    /// The console has `sent` already.
    pub const fn new(sent: T) -> Relay<T> {
        let wish = Wish { wanted: sent, sent, is_due: false, is_calling: false, answer: None, is_settled: false };
        Relay(Mutex::new(wish))
    }

    /// Notes `value`; true while a call for it is due.
    pub fn want(&self, value: T) -> bool {
        self.0.locked().want(value)
    }

    /// Wants `value` for good; a later `want` changes nothing.
    pub fn settle(&self, value: T) {
        let mut wish = self.0.locked();
        wish.want(value);
        wish.is_settled = true;
    }

    /// Notes `value`, sent even if the console has it.
    pub fn want_again(&self, value: T) {
        let mut wish = self.0.locked();
        (wish.wanted, wish.is_due, wish.answer) = (value, true, None);
    }

    /// What the last call set, or sets now.
    pub fn sent(&self) -> T {
        self.0.locked().sent
    }

    /// Told once: how the call for the newest wish ended.
    pub fn take_answer(&self) -> Option<Answer> {
        self.0.locked().answer.take()
    }

    /// Sends what is due; a thread mid-call takes it over.
    pub fn send(&self, mut call: impl FnMut(T) -> Answer) {
        while let Some((value, before)) = self.begin() {
            let answer = call(value);
            self.end(answer, before);
        }
    }

    /// The value to send now, and the one before it.
    fn begin(&self) -> Option<(T, T)> {
        let mut wish = self.0.locked();
        if wish.is_calling || !wish.is_due {
            return None;
        }
        (wish.is_calling, wish.is_due) = (true, false);
        let value = wish.wanted;
        Some((value, std::mem::replace(&mut wish.sent, value)))
    }

    fn end(&self, answer: Answer, before: T) {
        let mut wish = self.0.locked();
        wish.is_calling = false;
        if answer.is_err() {
            wish.sent = before;
        }
        // A newer wish waits for its own answer.
        if !wish.is_due {
            wish.answer = Some(answer);
        }
    }
}

#[cfg(test)]
mod tests;
