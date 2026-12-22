//! What modules above the state keep in it.

use std::any::Any;
use std::sync::{Arc, Mutex};

use super::State;
use crate::lock::LockExt;

/// One value of each type, made when first asked for.
#[derive(Default)]
pub(super) struct Extensions(Mutex<Vec<Arc<dyn Any + Send + Sync>>>);

impl Extensions {
    fn one<T: Default + Send + Sync + 'static>(&self) -> Arc<T> {
        let mut kept = self.0.locked();
        if let Some(found) = kept.iter().find_map(|each| each.clone().downcast().ok()) {
            return found;
        }
        let made = Arc::new(T::default());
        kept.push(made.clone());
        made
    }
}

impl State {
    /// The one `T` kept here for a module above.
    pub(crate) fn extension<T: Default + Send + Sync + 'static>(&self) -> Arc<T> {
        self.extensions.one()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::config::Settings;

    #[test]
    fn each_type_is_made_once_and_shared() {
        let state = State::new(Settings::default());
        state.extension::<AtomicU32>().store(7, Ordering::Relaxed);
        assert!(state.extension::<Mutex<String>>().locked().is_empty());
        assert_eq!(state.extension::<AtomicU32>().load(Ordering::Relaxed), 7);
        assert!(Arc::ptr_eq(&state.extension::<Mutex<String>>(), &state.extension()));
        let other = State::new(Settings::default());
        assert_eq!(other.extension::<AtomicU32>().load(Ordering::Relaxed), 0);
    }
}
