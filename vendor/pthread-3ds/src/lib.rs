#![feature(thread_local)]
#![allow(non_camel_case_types)]
#![allow(clippy::missing_safety_doc)]

mod cond;
mod condvar;
mod destructors;
mod misc;
mod mutex;
mod rwlock;
mod table;
mod thread;
mod thread_keys;
