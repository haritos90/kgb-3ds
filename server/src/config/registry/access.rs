//! The Access settings: who may sign in, and how.

use lang::Label;

use super::super::LinkLife;
use super::super::field::{Choice, PasswordCode, SignOut, Switch, Texts};
use super::{Entry, Group, Row, Saved};

pub(super) const PIN: Entry = Entry::new(
    "pin",
    &Switch { get: |settings| settings.is_pin_enabled, set: |settings, on| settings.is_pin_enabled = on },
)
.shown(Row::new(Group::Access, Label::SettingPin).noting(&[Label::SettingPinNote]))
.reported();

/// No PIN: the code is a plain address.
pub(super) const LINK_LIFE: Entry = Entry::new(
    "link_life",
    &Choice::new(|settings| settings.link_life, |settings, life| settings.link_life = life)
        .texts(Texts::Minutes(LinkLife::minutes)),
)
.shown(Row::new(Group::Access, Label::SettingQrLife).naming_default().noting(&[Label::SettingQrLifeNote]))
.needing("pin")
.saved(Saved::UnlessDefault);

/// Ends every browser's session; the app password stays.
pub(super) const SIGN_OUT_ALL: Entry = Entry::new("sign_out_all", &SignOut)
    .shown(Row::new(Group::Access, Label::SettingSignOutAll).noting(&[Label::SettingSignOutAllNote]))
    .needing("pin")
    .saved(Saved::UnlessDefault);

/// Programs sign in with the app password.
pub(super) const APPS: Entry = Entry::new(
    "apps",
    &Switch { get: |settings| settings.has_app_password, set: |settings, on| settings.has_app_password = on },
)
.shown(Row::new(Group::Access, Label::SettingAppPassword).noting(&[Label::SettingAppPasswordNote]))
.needing("pin")
.saved(Saved::UnlessDefault);

/// Kept while App password is off, so it comes back.
pub(super) const APP_PASSWORD: Entry = Entry::new(
    "app_password",
    &PasswordCode { get: |settings| settings.app_password, set: |settings, password| settings.app_password = password },
)
.shown(Row::new(Group::Access, Label::SettingNewAppPassword).noting(&[Label::SettingAppPasswordNote]))
.needing("apps")
.saved(Saved::UnlessDefault);
