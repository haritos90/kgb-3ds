//! What is kept of a few addresses, in short lists.

use std::net::IpAddr;
use std::time::Instant;

/// Addresses remembered at most; the stalest goes first.
pub(super) const MAX_ADDRESSES: usize = 64;

/// Something of each of at most `MAX_ADDRESSES` addresses.
pub(super) struct Few<T>(Vec<(IpAddr, T)>);

impl<T> Default for Few<T> {
    fn default() -> Few<T> {
        Few(Vec::new())
    }
}

impl<T> Few<T> {
    fn place(&self, ip: IpAddr) -> Option<usize> {
        self.0.iter().position(|(of, _)| *of == ip)
    }

    pub fn find(&self, ip: IpAddr) -> Option<&T> {
        self.place(ip).map(|at| &self.0[at].1)
    }

    pub fn find_mut(&mut self, ip: IpAddr) -> Option<&mut T> {
        self.place(ip).map(|at| &mut self.0[at].1)
    }

    /// `ip`'s own, or `new`; a full list loses its stalest.
    pub fn of(&mut self, ip: IpAddr, new: T, last: impl Fn(&T) -> Instant) -> &mut T {
        let at = self.place(ip).unwrap_or_else(|| {
            if self.0.len() >= MAX_ADDRESSES {
                let ages = self.0.iter().enumerate().map(|(at, (_, kept))| (last(kept), at));
                ages.min().map(|(_, stalest)| self.0.swap_remove(stalest));
            }
            self.0.push((ip, new));
            self.0.len() - 1
        });
        &mut self.0[at].1
    }

    pub fn remove(&mut self, ip: IpAddr) -> Option<T> {
        self.place(ip).map(|at| self.0.swap_remove(at).1)
    }

    /// Keeps only what `is_kept` says to.
    pub fn retain(&mut self, is_kept: impl Fn(&T) -> bool) {
        self.0.retain(|(_, kept)| is_kept(kept));
    }

    pub fn iter(&self) -> impl Iterator<Item = &(IpAddr, T)> {
        self.0.iter()
    }
}
