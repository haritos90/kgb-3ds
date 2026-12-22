//! The versions an install moves a title between.

use lang::{Label, Language};

use crate::paths;
use crate::version::Version;

/// What an install's versions are of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VersionsOf {
    /// A package's title.
    #[default]
    Title,
    /// An app that a script installs for the first time.
    NewApp,
    /// An app that a script installed before.
    KnownApp,
}

impl VersionsOf {
    pub fn as_str(self) -> &'static str {
        match self {
            VersionsOf::Title => "",
            VersionsOf::NewApp => "new_app",
            VersionsOf::KnownApp => "known_app",
        }
    }

    pub fn parse(word: &str) -> VersionsOf {
        match word {
            "new_app" => VersionsOf::NewApp,
            "known_app" => VersionsOf::KnownApp,
            _ => VersionsOf::Title,
        }
    }
}

/// The versions an install moves between.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Versions {
    /// Installed before; none for a new title.
    pub from: Option<Version>,
    /// What the package brings; none for a ticket.
    pub to: Option<Version>,
    pub of: VersionsOf,
}

/// What an install does to its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// A new title, or the same version again.
    Install,
    Update,
    Downgrade,
}

impl InstallKind {
    pub fn as_str(self) -> &'static str {
        match self {
            InstallKind::Install => "install",
            InstallKind::Update => "update",
            InstallKind::Downgrade => "downgrade",
        }
    }
}

impl Versions {
    /// The change, such as "1.0.0 → 1.2.0", else the version.
    pub fn text(&self, language: Language) -> String {
        match (self.kind(), self.from, self.to) {
            (InstallKind::Update | InstallKind::Downgrade, Some(from), Some(to)) if from != to => {
                language.fill(Label::JobVersionChange, &[&from.to_string(), &to.to_string()])
            }
            (_, _, Some(to)) => to.to_string(),
            _ => String::new(),
        }
    }

    pub fn kind(&self) -> InstallKind {
        match (self.of, self.from, self.to) {
            (VersionsOf::KnownApp, ..) => InstallKind::Update,
            (VersionsOf::Title, Some(from), Some(to)) if from < to => InstallKind::Update,
            (VersionsOf::Title, Some(from), Some(to)) if from > to => InstallKind::Downgrade,
            _ => InstallKind::Install,
        }
    }

    /// The name before a version; a package's loses its extension.
    pub fn title<'a>(&self, name: &'a str) -> &'a str {
        if self.of != VersionsOf::Title {
            return name;
        }
        let name = paths::name(name);
        if self.to.is_some() { paths::stem(name) } else { name }
    }
}
