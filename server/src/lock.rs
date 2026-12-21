//! Locks that stay usable after a holder panicked.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};
use std::time::Duration;

pub trait LockExt<T> {
    fn locked(&self) -> MutexGuard<'_, T>;
    /// The guard when the lock is free now.
    fn try_locked(&self) -> Option<MutexGuard<'_, T>>;
}

impl<T> LockExt<T> for Mutex<T> {
    #[inline(never)]
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn try_locked(&self) -> Option<MutexGuard<'_, T>> {
        match self.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

pub trait RwLockExt<T> {
    fn read_locked(&self) -> RwLockReadGuard<'_, T>;
    fn write_locked(&self) -> RwLockWriteGuard<'_, T>;
}

impl<T> RwLockExt<T> for RwLock<T> {
    fn read_locked(&self) -> RwLockReadGuard<'_, T> {
        self.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_locked(&self) -> RwLockWriteGuard<'_, T> {
        self.write().unwrap_or_else(PoisonError::into_inner)
    }
}

pub trait CondvarExt {
    fn wait_locked<'a, T>(&self, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T>;
    fn wait_timeout_locked<'a, T>(&self, guard: MutexGuard<'a, T>, timeout: Duration) -> MutexGuard<'a, T>;
    /// Waits while `condition` holds, at most `timeout`.
    fn wait_timeout_while_locked<'a, T, F>(
        &self,
        guard: MutexGuard<'a, T>,
        timeout: Duration,
        condition: F,
    ) -> MutexGuard<'a, T>
    where
        F: FnMut(&mut T) -> bool;
}

impl CondvarExt for Condvar {
    fn wait_locked<'a, T>(&self, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
        self.wait(guard).unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_timeout_locked<'a, T>(&self, guard: MutexGuard<'a, T>, timeout: Duration) -> MutexGuard<'a, T> {
        self.wait_timeout(guard, timeout).unwrap_or_else(PoisonError::into_inner).0
    }

    fn wait_timeout_while_locked<'a, T, F>(
        &self,
        guard: MutexGuard<'a, T>,
        timeout: Duration,
        condition: F,
    ) -> MutexGuard<'a, T>
    where
        F: FnMut(&mut T) -> bool,
    {
        self.wait_timeout_while(guard, timeout, condition).unwrap_or_else(PoisonError::into_inner).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn locks_survive_a_panicking_holder() {
        let mutex = Arc::new(Mutex::new(1));
        let shared = Arc::new(RwLock::new(2));
        let (mutex_handle, shared_handle) = (mutex.clone(), shared.clone());
        let holder = std::thread::spawn(move || {
            let _held = (mutex_handle.lock().unwrap(), shared_handle.write().unwrap());
            panic!("poisons both locks");
        });
        assert!(holder.join().is_err());
        assert!(mutex.is_poisoned() && shared.is_poisoned());
        *mutex.locked() += 1;
        *shared.write_locked() += 1;
        assert_eq!((*mutex.locked(), *shared.read_locked()), (2, 3));
        let guard = Condvar::new().wait_timeout_locked(mutex.locked(), Duration::from_millis(1));
        assert_eq!(*guard, 2);
        drop(guard);
        let guard = Condvar::new().wait_timeout_while_locked(mutex.locked(), Duration::from_millis(1), |n| *n == 2);
        assert_eq!(*guard, 2);
        drop(guard);
        assert_eq!(mutex.try_locked().as_deref(), Some(&2));
    }

    #[test]
    fn try_locked_skips_a_held_lock() {
        let mutex = Mutex::new(());
        let _held = mutex.locked();
        assert!(mutex.try_locked().is_none());
    }
}
