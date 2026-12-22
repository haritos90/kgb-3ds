//! Which region's copy of a game the Store shows.

use super::field::Listed;

/// The region whose copy leads a game's others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RegionFirst {
    /// The console's own region.
    #[default]
    Console,
    Usa,
    Eur,
    Jpn,
}

impl RegionFirst {
    /// In the order its page lists them.
    pub const ALL: [RegionFirst; 4] = [RegionFirst::Console, RegionFirst::Usa, RegionFirst::Eur, RegionFirst::Jpn];

    /// The region code chosen; none follows the console.
    pub const fn code(self) -> Option<&'static str> {
        match self {
            RegionFirst::Console => None,
            RegionFirst::Usa => Some("USA"),
            RegionFirst::Eur => Some("EUR"),
            RegionFirst::Jpn => Some("JPN"),
        }
    }
}

impl Listed for RegionFirst {
    const VALUES: &'static [RegionFirst] = &RegionFirst::ALL;

    fn name(self) -> &'static str {
        self.code().unwrap_or("console")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::REGIONS_FIRST;

    #[test]
    fn it_offers_the_console_then_the_regions_a_table_leads_with() {
        let codes: Vec<&str> = RegionFirst::ALL.iter().filter_map(|region| region.code()).collect();
        assert_eq!((RegionFirst::ALL[0], codes.as_slice()), (RegionFirst::Console, &REGIONS_FIRST[..]));
        assert!(RegionFirst::ALL.iter().all(|region| RegionFirst::named(region.name()) == Some(*region)));
    }
}
