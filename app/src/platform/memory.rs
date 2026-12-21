//! The console's RAM, and how the system divides it.

use server::platform::Space;

const MB: u64 = 1024 * 1024;
/// RAM of the older models, and of the New models.
const OLD_3DS_RAM: u64 = 128 * MB;
const NEW_3DS_RAM: u64 = 256 * MB;
/// The application area's megabytes, by the kernel's memory type.
const APPLICATION_AREAS: [(u32, u64); 7] = [(0, 64), (2, 96), (3, 80), (4, 72), (5, 32), (6, 124), (7, 178)];

/// The RAM a console is built with.
pub fn installed_ram(is_new_3ds: bool) -> u64 {
    if is_new_3ds { NEW_3DS_RAM } else { OLD_3DS_RAM }
}

/// The areas the system divides the console's RAM into.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Areas {
    pub application: Space,
    pub system: Space,
    pub base: Space,
}

/// The memory as the screens read it.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Memory {
    /// The app's own heap and linear heap.
    pub heap: Space,
    pub linear: Space,
    /// The application area as reported, sized as the app's limit.
    pub limit: Space,
    pub areas: Areas,
}

impl Memory {
    /// The app's use of its limit; heaps' free parts excluded.
    pub fn app_share(&self) -> Space {
        let held = self.limit.total.saturating_sub(self.limit.free);
        let used = held.saturating_sub(self.heap.free).saturating_sub(self.linear.free);
        Space { free: self.limit.total - used, total: self.limit.total }
    }
}

/// The application area's real size; New models report the limit.
pub fn application_area(limit: Space, memory_type: u32) -> Space {
    let layout = APPLICATION_AREAS.iter().find(|(known, _)| *known == memory_type);
    let total = layout.map_or(limit.total, |(_, megabytes)| megabytes * MB);
    let held = limit.total.saturating_sub(limit.free);
    Space { free: total.saturating_sub(held), total }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space(free: u64, total: u64) -> Space {
        Space { free, total }
    }

    fn memory(limit: Space, heap: Space, linear: Space) -> Memory {
        Memory { heap, linear, limit, ..Memory::default() }
    }

    #[test]
    fn the_new_models_have_twice_the_ram() {
        assert_eq!((installed_ram(true) / MB, installed_ram(false) / MB), (256, 128));
    }

    #[test]
    fn the_share_is_what_the_limit_holds_less_the_free_parts_of_both_heaps() {
        let share = memory(space(6 * MB, 64 * MB), space(44 * MB, 55 * MB), space(2 * MB, 4 * MB)).app_share();
        assert_eq!(share, space(52 * MB, 64 * MB));
    }

    #[test]
    fn a_limit_with_nothing_free_gives_the_apps_whole_use() {
        let share = memory(space(0, 64 * MB), space(50 * MB, 55 * MB), space(2 * MB, 4 * MB)).app_share();
        assert_eq!((share.total - share.free) / MB, 12);
    }

    #[test]
    fn free_parts_beyond_what_is_held_leave_none_used() {
        let share = memory(space(54 * MB, 64 * MB), space(50 * MB, 55 * MB), space(2 * MB, 4 * MB)).app_share();
        assert_eq!(share, space(64 * MB, 64 * MB));
        assert_eq!(memory(space(0, 0), space(1, 2), space(3, 4)).app_share(), space(0, 0));
    }

    #[test]
    fn a_free_part_over_the_total_is_no_use_either() {
        let share = memory(space(80 * MB, 64 * MB), space(0, 55 * MB), space(0, 4 * MB)).app_share();
        assert_eq!(share, space(64 * MB, 64 * MB));
    }

    #[test]
    fn a_new_model_shows_the_area_it_has_under_the_apps_limit() {
        let area = application_area(space(0, 64 * MB), 6);
        assert_eq!(area, space(60 * MB, 124 * MB));
    }

    #[test]
    fn an_old_model_keeps_its_reported_area() {
        assert_eq!(application_area(space(0, 64 * MB), 0), space(0, 64 * MB));
        assert_eq!(application_area(space(4 * MB, 64 * MB), 0), space(4 * MB, 64 * MB));
    }

    #[test]
    fn every_memory_type_has_its_layout() {
        let sizes: Vec<u64> = (0..8).map(|kind| application_area(space(0, 64 * MB), kind).total / MB).collect();
        assert_eq!(sizes, [64, 64, 96, 80, 72, 32, 124, 178]);
    }

    #[test]
    fn a_type_that_is_none_of_them_keeps_the_reported_size() {
        for kind in [1, 8, 9, u32::MAX] {
            assert_eq!(application_area(space(10 * MB, 64 * MB), kind), space(10 * MB, 64 * MB), "type {kind}");
        }
    }

    #[test]
    fn use_beyond_the_layout_leaves_none_free() {
        assert_eq!(application_area(space(0, 80 * MB), 5), space(0, 32 * MB));
    }
}
