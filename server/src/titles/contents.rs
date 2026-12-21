//! What an installed application's contents hold.

/// The content index of the electronic manual.
const MANUAL_INDEX: u16 = 1;
/// The content index of the Download Play child.
const DOWNLOAD_PLAY_INDEX: u16 = 2;

/// One installed content, as the title manager lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Content {
    pub index: u16,
    pub size: u64,
}

/// An application's contents, the manual and Download Play named.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub count: usize,
    /// Bytes of the electronic manual.
    pub manual: Option<u64>,
    /// Bytes of the program Download Play sends.
    pub download_play: Option<u64>,
}

impl Contents {
    pub fn of(listed: &[Content]) -> Contents {
        let size = |index: u16| listed.iter().find(|content| content.index == index).map(|content| content.size);
        Contents { count: listed.len(), manual: size(MANUAL_INDEX), download_play: size(DOWNLOAD_PLAY_INDEX) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manual_and_download_play_go_by_index() {
        let listed = [Content { index: 0, size: 900 }, Content { index: 2, size: 40 }];
        assert_eq!(Contents::of(&listed), Contents { count: 2, manual: None, download_play: Some(40) });
        let all = [listed[0], Content { index: 1, size: 7 }, listed[1]];
        assert_eq!(Contents::of(&all).manual, Some(7));
        assert_eq!(Contents::of(&[]), Contents::default());
    }
}
