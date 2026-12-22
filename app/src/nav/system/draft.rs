//! The Settings page's edits, put onto the settings of now.

use server::config::Settings;
use ui::model::Edit;

/// Sets `onto` where `edited` differs from `opened`.
fn carry<T: Copy + PartialEq>(onto: &mut T, opened: &T, edited: &T) {
    if edited != opened {
        *onto = *edited;
    }
}

/// Carries each listed field of `edit` to `onto`.
macro_rules! carry {
    ($edit:ident, $onto:ident, { $($field:ident),+ $(,)? }) => {
        // Without `..`, a field missing here does not compile.
        let Settings { $($field),+ } = &$edit.edited;
        $(carry(&mut $onto.$field, &$edit.opened.$field, $field);)+
    };
}

/// `current` with what `edit` changed, and nothing else.
pub(super) fn applied(edit: &Edit<Settings>, current: &Settings) -> Settings {
    let mut settings = *current;
    carry!(edit, settings, {
        is_pin_enabled,
        link_life,
        has_app_password,
        app_password,
        has_autostart,
        has_web_page,
        port,
        serves_with_lid_closed,
        screens_off,
        touch_delay,
        has_mdns,
        date,
        time,
        number_format,
        is_debug,
        is_nand_on,
        nand_pin,
        retired_pin,
        theme,
        web_theme,
        language,
        has_tab_animation,
        has_status_marks,
        has_job_led,
        editor_keys,
        files,
        titles,
        reader,
        store_region,
        app_check,
        has_list_check,
        has_games_check,
        undo_space,
        home_log,
        system_log,
        screenshot_keys,
        screenshots,
        screenshot_folder,
        music_folder,
        music_lid_keys,
        music_shuffle,
        music_repeat,
        music_volume,
        zone,
        io,
        socket_service_bytes,
        answered,
    });
    settings
}
