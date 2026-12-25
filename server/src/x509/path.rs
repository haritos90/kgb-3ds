//! Paths from leaf to carried root, and their rules.

use std::cell::Cell;
use std::ops::ControlFlow;

use super::certificate::{Certificate, Usage};
use super::key::PublicKey;
use super::refusal::{Refusal, TOO_LARGE, Unsupported, Untrusted};
use super::verify::verifier;
use super::{CHAIN_CERTS_MAX, Root, SIGNATURE_CHECKS_MAX};

/// Each sent certificate, read or refused; the leaf comes first.
pub(super) type Sent<'a> = [Option<Result<Certificate<'a>, Refusal>>; CHAIN_CERTS_MAX];
/// Which sent certificates a path already holds.
type Used = [bool; CHAIN_CERTS_MAX];

/// One search, with what is left of its signature budget.
struct Search<'s, 'a> {
    sent: &'s Sent<'a>,
    roots: &'s [Root<'s>],
    floor: u64,
    /// When the leaf's validity starts.
    issued: u64,
    checks_left: Cell<usize>,
}

/// The leaf's own rules: a server's key, not an authority.
#[optimize(size)]
pub(super) fn check_leaf(leaf: &Certificate<'_>) -> Result<(), Untrusted> {
    let extensions = &leaf.extensions;
    if leaf.is_authority() || extensions.is_for_servers == Some(false) {
        return Err(Untrusted::Purpose);
    }
    if extensions.key_usage.is_some_and(|usage| !usage.allows(Usage::DigitalSignature)) {
        return Err(Untrusted::KeyUsage);
    }
    Ok(())
}

/// The earliest end on a path from `leaf`, at `floor`.
#[optimize(size)]
pub(super) fn find(
    leaf: &Certificate<'_>,
    issued: u64,
    sent: &Sent<'_>,
    roots: &[Root<'_>],
    floor: u64,
) -> Result<u64, Refusal> {
    #[cfg(test)]
    super::tests::SEARCHES.set(super::tests::SEARCHES.get() + 1);
    let search = Search { sent, roots, floor, issued, checks_left: Cell::new(SIGNATURE_CHECKS_MAX) };
    match search.above(leaf, 0, with([false; CHAIN_CERTS_MAX], 0)) {
        Err(Refusal::UnknownAuthority(Untrusted::NoRoot)) => {
            let unreadable = sent.iter().flatten().find_map(|read| read.as_ref().err().copied());
            Err(unreadable.unwrap_or(Untrusted::NoRoot.into()))
        }
        found => found,
    }
}

impl Search<'_, '_> {
    /// The earliest end from `child`, over `below` authorities, up.
    #[optimize(size)]
    fn above(&self, child: &Certificate<'_>, below: usize, used: Used) -> Result<u64, Refusal> {
        let by_roots = self.roots.iter().filter(|root| root.subject == child.issuer);
        let rooted = by_roots.map(|root| self.ends_at(child, root, below).map(|()| child.not_after));
        let issuers = self.sent.iter().enumerate().filter_map(|(at, sent)| match sent {
            Some(Ok(issuer)) if used.get(at) == Some(&false) && issuer.subject == child.issuer => Some((at, issuer)),
            _ => None,
        });
        let through = issuers.map(|(at, issuer)| self.through(child, issuer, below, with(used, at)));
        let folded = rooted.chain(through).try_fold(Refusal::from(Untrusted::NoRoot), |worst, checked| match checked {
            Ok(until) => ControlFlow::Break(Ok(until)),
            Err(TOO_LARGE) => ControlFlow::Break(Err(TOO_LARGE)),
            Err(refusal) => ControlFlow::Continue(heavier(worst, refusal)),
        });
        match folded {
            ControlFlow::Break(done) => done,
            ControlFlow::Continue(worst) => Err(worst),
        }
    }

    /// The path through `issuer`, a sent certificate naming `child`'s issuer.
    #[optimize(size)]
    fn through(
        &self,
        child: &Certificate<'_>,
        issuer: &Certificate<'_>,
        below: usize,
        used: Used,
    ) -> Result<u64, Refusal> {
        check_authority(issuer, below)?;
        if issuer.not_after < self.floor {
            return Err(Refusal::Expired);
        }
        let missing = match self.check_signature(child, &issuer.key) {
            Ok(()) => None,
            Err(Refusal::Unsupported(Unsupported::Algorithm(missing))) => Some(missing),
            Err(refusal) => return Err(refusal),
        };
        match (self.above(issuer, below + 1, used), missing) {
            // Needed only if the rest of the path would pass.
            (Ok(_) | Err(Refusal::Unsupported(Unsupported::Algorithm(_))), Some(missing)) => {
                Err(Unsupported::Algorithm(missing).into())
            }
            (above, _) => above.map(|until| until.min(child.not_after)),
        }
    }

    /// The path's end at `root`, which signed `child` if any.
    #[optimize(size)]
    fn ends_at(&self, child: &Certificate<'_>, root: &Root<'_>, below: usize) -> Result<(), Refusal> {
        if root.path_length.is_some_and(|most| below > most as usize) {
            return Err(Untrusted::PathLength.into());
        }
        if root.distrust_after.is_some_and(|date| self.issued > date) {
            return Err(Untrusted::Distrusted.into());
        }
        PublicKey::read(root.key).and_then(|key| self.check_signature(child, &key))
    }

    /// Whether `key` signed `child`; past the budget, the search stops.
    #[optimize(size)]
    fn check_signature(&self, child: &Certificate<'_>, key: &PublicKey<'_>) -> Result<(), Refusal> {
        let left = self.checks_left.get().checked_sub(1).ok_or(TOO_LARGE)?;
        self.checks_left.set(left);
        verifier(key.algorithm).verify(key.bytes, child.scheme, child.signed, child.signature)
    }
}

/// Whether `issuer` may sign for `below` authorities under it.
#[optimize(size)]
fn check_authority(issuer: &Certificate<'_>, below: usize) -> Result<(), Untrusted> {
    let extensions = &issuer.extensions;
    let constraints = extensions.basic_constraints.filter(|constraints| constraints.is_authority);
    let constraints = constraints.ok_or(Untrusted::NotAuthority)?;
    if extensions.key_usage.is_some_and(|usage| !usage.allows(Usage::KeyCertSign)) {
        return Err(Untrusted::KeyUsage);
    }
    if constraints.path_length.is_some_and(|most| below > most as usize) {
        return Err(Untrusted::PathLength);
    }
    if extensions.is_for_servers == Some(false) {
        return Err(Untrusted::Purpose);
    }
    Ok(())
}

#[optimize(size)]
fn with(used: Used, at: usize) -> Used {
    let mut used = used;
    if let Some(slot) = used.get_mut(at) {
        *slot = true;
    }
    used
}

/// The weightier of two refusals; ties keep `kept`.
#[optimize(size)]
fn heavier(kept: Refusal, other: Refusal) -> Refusal {
    if weight(other) > weight(kept) { other } else { kept }
}

/// Which refusal to report; a failed signature outranks all.
#[optimize(size)]
fn weight(refusal: Refusal) -> u8 {
    match refusal {
        Refusal::UnknownAuthority(Untrusted::NoRoot) => 0,
        Refusal::UnknownAuthority(_) => 1,
        Refusal::Unsupported(Unsupported::Algorithm(_)) => 5,
        // Reached only once the issuer passed every rule, unlike expiry.
        Refusal::Unsupported(Unsupported::Scheme(_) | Unsupported::RsaKey(_)) => 4,
        Refusal::Unsupported(_) => 2,
        Refusal::Expired => 3,
        Refusal::BadSignature => 6,
        _ => 0,
    }
}
