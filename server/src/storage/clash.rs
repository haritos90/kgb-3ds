//! Taken names in copies and moves: the choice and counts.

use lang::{Label, Locale};

use crate::json::Object;

/// What a copy or move does with a taken name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnClash {
    /// The item fails; the old stays.
    #[default]
    Fail,
    /// The item stays where it was.
    Skip,
    /// The item lands; the old goes to the undo space.
    Replace,
    /// The item lands beside, numbered.
    Rename,
}

/// Taken names a job met, by what each got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clashes {
    pub skipped: u64,
    pub replaced: u64,
    pub renamed: u64,
}

impl Clashes {
    pub fn is_empty(self) -> bool {
        self == Clashes::default()
    }

    /// Such as "1 skipped, 2 renamed".
    pub fn text(self, locale: Locale) -> String {
        let parts = [(self.skipped, Label::ClashSkipped), (self.replaced, Label::ClashReplaced)];
        let parts = parts.into_iter().chain([(self.renamed, Label::ClashRenamed)]);
        let named: Vec<String> = parts
            .filter(|(n, _)| *n > 0)
            .map(|(n, label)| locale.language.fill(label, &[&locale.marks.count(n)]))
            .collect();
        locale.language.join(Label::ListPair, &named)
    }

    pub fn json(self) -> Object {
        Object::new().number("skipped", self.skipped).number("replaced", self.replaced).number("renamed", self.renamed)
    }
}
