//! Where an app's downloads come from.

use crate::install::link::Address;
use crate::store::script::Step;

/// Hosts a project's newest release is asked and fetched from.
const RELEASE_HOSTS: [&str; 2] = ["api.github.com", "github.com"];

/// The hosts `step` names, before any redirect.
pub fn hosts(step: &Step) -> Vec<String> {
    match step {
        Step::Download { link, .. } => Address::parse(link).map(|address| address.host).into_iter().collect(),
        Step::Release { .. } => RELEASE_HOSTS.map(String::from).into(),
        _ => Vec::new(),
    }
}
