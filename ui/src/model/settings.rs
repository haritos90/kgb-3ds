//! The Settings page: the chosen setting and its values.

/// The chosen setting, on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct SettingHelp {
    pub group: String,
    pub name: String,
    /// The current value, drawn large.
    pub preview: String,
    /// A path value shows its tail when long.
    pub is_path: bool,
    pub default: Option<String>,
    /// The setting to turn on first, in the default's place.
    pub needs: Option<String>,
    /// The `Last` line, for a scheduled setting.
    pub last: Option<String>,
    /// Help under the value, wrapped.
    pub note: Option<String>,
}

/// A setting's values, one per row.
#[derive(Clone, PartialEq, Debug)]
pub struct Picker {
    pub title: String,
    pub options: Vec<String>,
    /// Index of the value in use.
    pub selected: Option<usize>,
    /// Index of the value taken when none is set.
    pub default: Option<usize>,
    /// The row the pad is on.
    pub cursor: usize,
    /// Pixels the options have scrolled.
    pub offset: i32,
    /// Beside each option, quieter: its sample; empty for most lists.
    pub samples: Vec<Option<String>>,
}

/// A value as an edit found it, and as edited.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Edit<T> {
    pub opened: T,
    pub edited: T,
}

/// Changes kept aside until applied or thrown away.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Draft<T> {
    edit: Option<Edit<T>>,
}

impl<T> Default for Draft<T> {
    fn default() -> Draft<T> {
        Draft { edit: None }
    }
}

impl<T: Copy + PartialEq> Draft<T> {
    /// Starts over from `saved`.
    pub fn begin(&mut self, saved: T) {
        self.edit = Some(Edit { opened: saved, edited: saved });
    }

    /// The value to change, from `saved` when none began.
    pub fn edit(&mut self, saved: T) -> &mut T {
        &mut self.edit.get_or_insert(Edit { opened: saved, edited: saved }).edited
    }

    /// The edited value, while there is one.
    pub fn edited(&self) -> Option<&T> {
        self.edit.as_ref().map(|edit| &edit.edited)
    }

    /// The value as edited so far.
    pub fn shown<'a>(&'a self, saved: &'a T) -> &'a T {
        self.edited().unwrap_or(saved)
    }

    /// Whether anything differs from what the edit found.
    pub fn has_changes(&self) -> bool {
        self.edit.as_ref().is_some_and(|edit| edit.edited != edit.opened)
    }

    /// The edits to apply, if any; the draft ends.
    pub fn take(&mut self) -> Option<Edit<T>> {
        self.edit.take().filter(|edit| edit.edited != edit.opened)
    }

    /// Throws the edits away.
    pub fn discard(&mut self) {
        self.edit = None;
    }
}
