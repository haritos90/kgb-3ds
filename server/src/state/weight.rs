//! Which kinds of work the notification LED follows.

use super::Kind;

/// What a kind of work asks of the notification LED.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    /// The LED follows it from start to end.
    Major,
    /// The LED leaves it out.
    Minor,
}

/// Each kind's weight, in `Kind::ALL`'s order.
const WEIGHTS: [(Kind, Weight); 23] = [
    (Kind::Upload, Weight::Major),
    (Kind::Replace, Weight::Major),
    (Kind::Download, Weight::Minor),
    (Kind::Install, Weight::Major),
    (Kind::Queued, Weight::Minor),
    (Kind::Hash, Weight::Major),
    (Kind::Copy, Weight::Major),
    (Kind::Move, Weight::Major),
    (Kind::Delete, Weight::Major),
    (Kind::Measure, Weight::Minor),
    (Kind::Extract, Weight::Major),
    (Kind::Convert, Weight::Major),
    (Kind::CardTest, Weight::Major),
    (Kind::TitleScan, Weight::Minor),
    (Kind::Check, Weight::Minor),
    (Kind::Uninstall, Weight::Major),
    (Kind::Rename, Weight::Minor),
    (Kind::NewFolder, Weight::Minor),
    (Kind::Undo, Weight::Major),
    (Kind::Clear, Weight::Minor),
    (Kind::Backup, Weight::Major),
    (Kind::Restore, Weight::Major),
    (Kind::Export, Weight::Major),
];

impl Kind {
    /// Whether the LED follows it, from `WEIGHTS`.
    pub fn weight(self) -> Weight {
        WEIGHTS.get(self as usize).map_or(Weight::Minor, |(_, weight)| *weight)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weights_table_lists_every_kind_once_in_order() {
        assert_eq!(WEIGHTS.map(|(kind, _)| kind), Kind::ALL);
    }

    #[test]
    fn the_table_makes_these_kinds_major_and_those_minor() {
        let weighed = |weight| Kind::ALL.into_iter().filter(|kind| kind.weight() == weight).collect::<Vec<_>>();
        let major = [
            Kind::Upload,
            Kind::Replace,
            Kind::Install,
            Kind::Hash,
            Kind::Copy,
            Kind::Move,
            Kind::Delete,
            Kind::Extract,
            Kind::Convert,
            Kind::CardTest,
            Kind::Uninstall,
            Kind::Undo,
            Kind::Backup,
            Kind::Restore,
            Kind::Export,
        ];
        let minor = [
            Kind::Download,
            Kind::Queued,
            Kind::Measure,
            Kind::TitleScan,
            Kind::Check,
            Kind::Rename,
            Kind::NewFolder,
            Kind::Clear,
        ];
        assert_eq!(weighed(Weight::Major), major);
        assert_eq!(weighed(Weight::Minor), minor);
    }
}
