//! The Music settings: folder, lid keys and playback preferences.

use lang::Label;

use super::super::MAX_MUSIC_VOLUME;
use super::super::field::{Choice, FolderPath, Number, Switch};
use super::{Entry, Group, Row, Saved};

const VOLUMES: [u8; 11] = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];

pub(super) const FOLDER: Entry = Entry::new(
    "music_folder",
    &FolderPath { get: |settings| settings.music_folder, set: |settings, folder| settings.music_folder = folder },
)
.shown(Row::new(Group::Music, Label::SettingMusicFolder).naming_default().noting(&[Label::SettingMusicFolderNote]))
.saved(Saved::UnlessDefault);

pub(super) const LID_KEYS: Entry = Entry::new(
    "music_lid_keys",
    &Switch { get: |settings| settings.music_lid_keys, set: |settings, on| settings.music_lid_keys = on },
)
.shown(Row::new(Group::Music, Label::SettingMusicLidKeys).noting(&[Label::SettingMusicLidKeysNote]))
.saved(Saved::UnlessDefault);

pub(super) const SHUFFLE: Entry = Entry::new(
    "music_shuffle",
    &Switch { get: |settings| settings.music_shuffle, set: |settings, on| settings.music_shuffle = on },
)
.saved(Saved::UnlessDefault);

pub(super) const REPEAT: Entry = Entry::new(
    "music_repeat",
    &Choice::new(|settings| settings.music_repeat, |settings, repeat| settings.music_repeat = repeat),
)
.saved(Saved::UnlessDefault);

pub(super) const VOLUME: Entry = Entry::new(
    "music_volume",
    &Number {
        get: |settings| Some(settings.music_volume),
        set: |settings, volume| settings.music_volume = volume.unwrap_or(settings.music_volume),
        offered: &VOLUMES,
        is_allowed: |volume| volume <= MAX_MUSIC_VOLUME,
        is_optional: false,
    },
)
.saved(Saved::UnlessDefault);
