//! Orders for the install engine, from added stores' apps.

use super::Opened;
use crate::failure::{Failure, Result};
use crate::install::link::Address;
use crate::store::Order;
use crate::store::details::Script;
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

impl Opened {
    fn script(&self, at: usize) -> Result<&Script> {
        Ok(self.app.details.scripts.get(at).ok_or(Failure::FileChanged)?)
    }

    /// What installs its script at `at`, noted under the store.
    pub(super) fn order(&self, at: usize) -> Result<Order> {
        let (release, script) = (&self.app.release, self.script(at)?);
        Ok(Order {
            origin: self.store.origin(),
            app: release.name.clone(),
            script: script.name.clone(),
            version: release.version.clone(),
            released: release.released.clone(),
            plan: script.plan.clone()?,
            named: Vec::new(),
            ids: Vec::new(),
            is_step_back: false,
        })
    }

    /// The hosts its script at `at` loads from, each once.
    pub fn hosts(&self, at: usize) -> Result<Vec<String>> {
        let mut found: Vec<String> = Vec::new();
        let plan = self.script(at)?.plan.as_ref().map_err(Clone::clone)?;
        for host in plan.steps.iter().flat_map(hosts) {
            if !found.contains(&host) {
                found.push(host);
            }
        }
        Ok(found)
    }
}
