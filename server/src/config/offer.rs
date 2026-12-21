//! Listed values, marking the one in use and the default.

/// Values a pop-up list offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer<T> {
    /// In list order.
    pub values: Vec<T>,
    /// Where the value in use is.
    pub selected: Option<usize>,
    /// Where the value taken when none is set is.
    pub default: Option<usize>,
}

impl<T> Default for Offer<T> {
    fn default() -> Offer<T> {
        Offer { values: Vec::new(), selected: None, default: None }
    }
}

impl<T: PartialEq> Offer<T> {
    /// `values` in their order, marking `current` and `default`.
    pub fn listed(values: Vec<T>, current: &T, default: &T) -> Offer<T> {
        let place = |wanted: &T| values.iter().position(|value| value == wanted);
        Offer { selected: place(current), default: place(default), values }
    }

    /// Opens on the value in use, else on the default.
    pub fn opening(&self) -> usize {
        self.selected.or(self.default).unwrap_or_default()
    }

    /// The same list of other values.
    pub fn map<U>(self, change: impl FnMut(T) -> U) -> Offer<U> {
        Offer { values: self.values.into_iter().map(change).collect(), selected: self.selected, default: self.default }
    }
}

impl<T: Copy + Ord> Offer<T> {
    /// `fixed` with `current` and `default` added, in ascending order.
    pub fn sorted(fixed: &[T], current: Option<T>, default: Option<T>) -> Offer<T> {
        let mut values: Vec<T> = fixed.iter().copied().chain(current).chain(default).collect();
        values.sort_unstable();
        values.dedup();
        let place = |wanted: Option<T>| wanted.and_then(|wanted| values.binary_search(&wanted).ok());
        Offer { selected: place(current), default: place(default), values }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sorted_offer_adds_the_value_in_use_and_the_default() {
        let offer = Offer::sorted(&[30, 10, 20], Some(25), Some(10));
        assert_eq!(offer, Offer { values: vec![10, 20, 25, 30], selected: Some(2), default: Some(0) });
        assert_eq!(offer.opening(), 2);
        let unset = Offer::sorted(&[30, 10], None, Some(5));
        assert_eq!((unset.values, unset.selected, unset.default), (vec![5, 10, 30], None, Some(0)));
        assert_eq!(Offer::sorted(&[1, 2], None, None).opening(), 0);
    }

    #[test]
    fn a_listed_offer_keeps_its_order() {
        let offer = Offer::listed(vec!['b', 'a', 'c'], &'c', &'b');
        assert_eq!((offer.selected, offer.default, offer.opening()), (Some(2), Some(0), 2));
        let stray = Offer::listed(vec!['b', 'a'], &'z', &'a');
        assert_eq!((stray.selected, stray.opening()), (None, 1));
        assert_eq!(offer.map(|character| character.to_ascii_uppercase()).values, ['B', 'A', 'C']);
        assert_eq!(Offer::<u8>::default().opening(), 0);
    }
}
