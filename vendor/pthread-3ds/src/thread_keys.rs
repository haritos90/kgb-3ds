//! Thread keys implementation for the standard library.

use std::cell::RefCell;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};

use spin::rwlock::RwLock;

use crate::destructors;

type Key = libc::pthread_t;
type Destructor = unsafe extern "C" fn(*mut libc::c_void);

static NEXT_KEY: AtomicU32 = AtomicU32::new(1);

// This is a spin-lock RwLock which yields the thread every loop
static KEYS: RwLock<Vec<(Key, Option<Destructor>)>, spin::Yield> = RwLock::new(Vec::new());

// Differs from the published 5d9e47a, which has a `static mut` here and warns.
#[thread_local]
static LOCALS: RefCell<Vec<(Key, *mut libc::c_void)>> = RefCell::new(Vec::new());

fn is_valid_key(key: Key) -> bool {
    KEYS.read().iter().any(|(known, _)| *known == key)
}

// Differs from the published 5d9e47a: see `destructors`.
pub(crate) fn run_local_destructors() {
    // When using `std` and the `thread_local!` macro there should be only one key registered here,
    // which is the list of keys to destroy.
    //
    // It's important that neither the KEYS lock nor the LOCALS borrow is held
    // while a destructor runs, since it may use both.
    destructors::run(
        |last| destructors::take(&KEYS.read(), &mut LOCALS.borrow_mut(), last),
        |destructor, value| unsafe { destructor(value) },
    );

    // Nothing else frees this map: thread-local statics are not dropped.
    drop(LOCALS.take());
}

#[no_mangle]
pub unsafe extern "C" fn pthread_key_create(
    key: *mut libc::pthread_key_t,
    destructor: Option<Destructor>,
) -> libc::c_int {
    let new_key = NEXT_KEY.fetch_add(1, Ordering::SeqCst);
    destructors::set(&mut KEYS.write(), new_key, destructor);

    *key = new_key;

    0
}

#[no_mangle]
pub unsafe extern "C" fn pthread_key_delete(key: libc::pthread_key_t) -> libc::c_int {
    let mut keys = KEYS.write();
    match keys.iter().position(|(known, _)| *known == key) {
        // We had a entry, so it was a valid key.
        // It's officially undefined behavior if they use the key after this,
        // so don't worry about cleaning up LOCALS, especially since we can't
        // clean up every thread's map.
        Some(pos) => {
            keys.swap_remove(pos);
            0
        }
        // The key is unknown
        None => libc::EINVAL,
    }
}

#[no_mangle]
pub unsafe extern "C" fn pthread_getspecific(key: libc::pthread_key_t) -> *mut libc::c_void {
    LOCALS
        .borrow()
        .iter()
        .find(|(known, _)| *known == key)
        .map_or(ptr::null_mut(), |&(_, value)| value)
}

#[no_mangle]
pub unsafe extern "C" fn pthread_setspecific(
    key: libc::pthread_key_t,
    value: *const libc::c_void,
) -> libc::c_int {
    if !is_valid_key(key) {
        return libc::EINVAL;
    }

    destructors::set(&mut LOCALS.borrow_mut(), key, value.cast_mut());

    0
}
