//! The one macro the thread library takes from the crate of this name.

#[macro_export]
macro_rules! const_assert {
    ($holds:expr $(,)?) => {
        const _: () = assert!($holds);
    };
}
