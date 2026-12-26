//! A list that counts its arrivals.

use std::ops::Deref;

/// What waits, and how many ever came.
pub struct Arrivals<T> {
    listed: Vec<T>,
    /// Wraps at its top.
    came: u32,
}

impl<T> Default for Arrivals<T> {
    fn default() -> Self {
        Arrivals { listed: Vec::new(), came: 0 }
    }
}

impl<T> Deref for Arrivals<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.listed
    }
}

impl<T> Arrivals<T> {
    pub fn push(&mut self, one: T) {
        self.came = self.came.wrapping_add(1);
        self.listed.push(one);
    }

    /// Takes off the first that `is_it`; whether there was one.
    pub fn remove(&mut self, is_it: impl FnMut(&T) -> bool) -> bool {
        let found = self.listed.iter().position(is_it);
        found.map(|at| self.listed.swap_remove(at)).is_some()
    }

    /// Changes with every arrival, and only then.
    pub fn came(&self) -> u32 {
        self.came
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_comes_as_another_goes_is_told() {
        let mut list = Arrivals::default();
        list.push('a');
        list.push('b');
        let seen = list.came();
        assert!(list.remove(|one| *one == 'a') && !list.remove(|one| *one == 'a'));
        assert_eq!((list.came(), &*list), (seen, ['b'].as_slice()), "nobody came");
        list.push('c');
        assert_ne!(list.came(), seen, "as many wait as before, but not the same");
        assert_eq!(*list, ['b', 'c']);
    }

    #[test]
    fn arrivals_are_told_past_the_highest_count() {
        let mut list = Arrivals { listed: Vec::new(), came: u32::MAX };
        let seen = list.came();
        list.push(());
        assert_ne!(list.came(), seen);
    }
}
