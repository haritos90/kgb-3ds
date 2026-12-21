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

/// Changes kept aside until applied or thrown away.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Draft<T> {
    edited: Option<T>,
}

impl<T> Default for Draft<T> {
    fn default() -> Draft<T> {
        Draft { edited: None }
    }
}

impl<T: Copy + PartialEq> Draft<T> {
    /// Starts over from `saved`.
    pub fn begin(&mut self, saved: T) {
        self.edited = Some(saved);
    }

    /// The value to change, from `saved` when none began.
    pub fn edit(&mut self, saved: T) -> &mut T {
        self.edited.get_or_insert(saved)
    }

    /// The edited value, while there is one.
    pub fn edited(&self) -> Option<&T> {
        self.edited.as_ref()
    }

    /// The value as edited so far.
    pub fn shown<'a>(&'a self, saved: &'a T) -> &'a T {
        self.edited.as_ref().unwrap_or(saved)
    }

    /// Whether applying would change `saved`.
    pub fn has_changes(&self, saved: &T) -> bool {
        self.edited.as_ref().is_some_and(|edited| edited != saved)
    }

    /// The edits to apply; the draft ends.
    pub fn take(&mut self) -> Option<T> {
        self.edited.take()
    }

    /// Throws the edits away.
    pub fn discard(&mut self) {
        self.edited = None;
    }
}
