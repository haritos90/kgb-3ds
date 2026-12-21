//! The app's name and id.

/// The app's name as people read it.
pub const NAME: &str = "KGB";
/// The app's id: host name, card folder and file names.
pub const ID: &str = crate::app_id!();

/// The app's id as a literal, for `concat!`.
#[macro_export]
macro_rules! app_id {
    () => {
        "kgb"
    };
}
