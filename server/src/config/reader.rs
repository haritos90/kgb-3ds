//! How large the reader draws its text, kept between starts.

use super::field::Listed;

/// Words of an earlier release and the sizes they meant.
const EARLIER: [(&str, ReaderSize); 3] =
    [("small", ReaderSize::Smaller), ("medium", ReaderSize::Medium), ("large", ReaderSize::Large)];

/// The reader's text size, as L and R left it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReaderSize {
    Smallest,
    Smaller,
    Small,
    #[default]
    Medium,
    Large,
    Larger,
    Largest,
}

impl ReaderSize {
    pub const ALL: [ReaderSize; 7] = [
        ReaderSize::Smallest,
        ReaderSize::Smaller,
        ReaderSize::Small,
        ReaderSize::Medium,
        ReaderSize::Large,
        ReaderSize::Larger,
        ReaderSize::Largest,
    ];
}

/// Kept as its text's height in pixels, such as `13`.
impl Listed for ReaderSize {
    const VALUES: &'static [ReaderSize] = &ReaderSize::ALL;

    fn name(self) -> &'static str {
        match self {
            ReaderSize::Smallest => "10",
            ReaderSize::Smaller => "11",
            ReaderSize::Small => "12",
            ReaderSize::Medium => "13",
            ReaderSize::Large => "15",
            ReaderSize::Larger => "18",
            ReaderSize::Largest => "21",
        }
    }

    fn named(word: &str) -> Option<ReaderSize> {
        let earlier = EARLIER.iter().find(|(said, _)| *said == word).map(|(_, size)| *size);
        earlier.or_else(|| Self::VALUES.iter().copied().find(|size| size.name() == word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_kept_as_pixels_and_earlier_words_still_read() {
        let names: Vec<&str> = ReaderSize::ALL.iter().map(|size| size.name()).collect();
        assert_eq!(names, ["10", "11", "12", "13", "15", "18", "21"]);
        assert!(ReaderSize::ALL.iter().all(|size| ReaderSize::named(size.name()) == Some(*size)));
        let earlier = ["small", "medium", "large"].map(ReaderSize::named);
        assert_eq!(earlier, [Some(ReaderSize::Smaller), Some(ReaderSize::Medium), Some(ReaderSize::Large)]);
        assert_eq!(ReaderSize::named("huge"), None);
    }
}
