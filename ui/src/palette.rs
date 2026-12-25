//! Each theme's value for every role, from `themes.tsv`.

use crate::model::Tone;

pub use lang::Theme;

/// A theme's palette; only `ui` knows them.
pub trait ThemePalette {
    fn palette(self) -> &'static Palette;
}

include!(concat!(env!("OUT_DIR"), "/palette.rs"));

impl Palette {
    /// The colour of text in `tone`.
    pub fn tone(&self, tone: Tone) -> u32 {
        match tone {
            Tone::Plain => self.text,
            Tone::Muted | Tone::Heading => self.muted_text,
            Tone::Accent => self.accent,
            Tone::Good => self.success,
            Tone::Warn => self.warning,
            Tone::Bad => self.error,
        }
    }

    /// What a plain ink turns into on a selection.
    pub fn on_selection(&self, ink: u32) -> u32 {
        let swaps = [(self.text, self.selected_text), (self.muted_text, self.selected_muted)];
        let swaps = swaps.into_iter().chain([(self.accent, self.selected_accent)]);
        swaps.into_iter().find_map(|(plain, own)| (plain == ink).then_some(own)).unwrap_or(ink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{mix, pack, unpack};
    use crate::text::Text;

    /// The least contrast text keeps with what is behind it.
    const READABLE: f64 = 4.5;

    #[test]
    fn themes_pick_their_palettes() {
        assert_eq!(Theme::default().palette(), &DARK);
        assert_eq!(
            Theme::ALL.map(|theme| theme.palette().surface),
            [DARK, LIGHT, GRUVBOX, CATPPUCCIN, WINAMP, CONTRAST, BALATRO].map(|palette| palette.surface)
        );
    }

    #[test]
    fn tones_take_their_roles() {
        let tones = [Tone::Plain, Tone::Muted, Tone::Heading, Tone::Accent, Tone::Good, Tone::Warn, Tone::Bad];
        let roles = [DARK.text, DARK.muted_text, DARK.muted_text, DARK.accent, DARK.success, DARK.warning, DARK.error];
        assert_eq!(tones.map(|tone| DARK.tone(tone)), roles);
    }

    fn luminance(rgb: u32) -> f64 {
        let channel = |shift: u32| {
            let value = f64::from((rgb >> shift) & 0xFF) / 255.0;
            if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    fn contrast(first: u32, second: u32) -> f64 {
        let (high, low) = (luminance(first).max(luminance(second)), luminance(first).min(luminance(second)));
        (high + 0.05) / (low + 0.05)
    }

    #[test]
    fn row_text_reads_on_the_warning_band() {
        for palette in Theme::ALL.map(ThemePalette::palette) {
            assert!(contrast(palette.text, palette.warning_band) >= 7.0);
            assert!(contrast(palette.muted_text, palette.warning_band) >= READABLE);
        }
    }

    #[test]
    fn every_text_reads_on_every_ground_in_every_theme() {
        for palette in Theme::ALL.map(ThemePalette::palette) {
            for ground in [palette.surface, palette.panel, palette.bar, palette.sheet] {
                assert!(Text::ALL.iter().all(|text| contrast(text.ink(palette), ground) >= READABLE));
            }
            let filled = [(palette.on_primary, palette.primary), (palette.on_danger, palette.danger)];
            let marks = [(palette.on_chosen, palette.chosen), (palette.on_target, palette.target)];
            for (ink, fill) in filled.into_iter().chain(marks).chain([(palette.on_nand, palette.nand)]) {
                assert!(contrast(ink, fill) >= READABLE);
            }
            assert!(contrast(palette.on_warning, palette.warning) >= READABLE);
        }
    }

    /// Text in the Contrast theme keeps this much.
    const STRONG: f64 = 7.0;
    /// Knobs against tracks, key marks against their faces.
    const MARK: f64 = 3.0;

    /// What text keeps in `theme`.
    fn floor(theme: Theme) -> f64 {
        if theme == Theme::Contrast { STRONG } else { READABLE }
    }

    /// A colour as the screen shows it.
    fn shown(rgb: u32) -> u32 {
        let (red, green, blue) = unpack(pack(rgb));
        red << 16 | green << 8 | blue
    }

    /// The colours a job kind wears, by role.
    fn job_inks(colors: &Palette) -> [u32; 7] {
        [
            colors.upload_job,
            colors.download_job,
            colors.install_job,
            colors.update_job,
            colors.check_job,
            colors.scan_job,
            colors.files_job,
        ]
    }

    /// A job's label fills: its kinds', then its ends'.
    fn label_fills(colors: &Palette) -> Vec<u32> {
        let ends = [colors.muted_text, colors.success, colors.warning, colors.error];
        job_inks(colors).into_iter().chain(ends).collect()
    }

    /// The kind of each colour `job_inks` returns, in its order.
    const JOB_NAMES: [&str; 7] = ["upload", "download", "install", "update", "check", "scan", "files"];

    /// An ink, the fill under it, and its name.
    struct Pair {
        name: String,
        ink: u32,
        fill: u32,
    }

    fn pair(name: impl Into<String>, ink: u32, fill: u32) -> Pair {
        Pair { name: name.into(), ink, fill }
    }

    /// A face: name, fill, ink, whether the fill is solid.
    struct Face {
        name: &'static str,
        fill: u32,
        ink: u32,
        is_solid: bool,
    }

    fn faces(colors: &Palette) -> [Face; 5] {
        [
            Face { name: "plain", fill: colors.button, ink: colors.button_text, is_solid: false },
            Face { name: "quiet", fill: colors.quiet_button, ink: colors.button_text, is_solid: false },
            Face { name: "primary", fill: colors.primary, ink: colors.on_primary, is_solid: true },
            Face { name: "danger", fill: colors.danger, ink: colors.on_danger, is_solid: true },
            Face { name: "held", fill: colors.warning, ink: colors.on_warning, is_solid: true },
        ]
    }

    /// A face's key marks: plain, and a face key's.
    fn marks(colors: &Palette, face: &Face) -> (u32, u32) {
        let mark = mix(face.fill, face.ink, colors.badge_share);
        (mark, mix(mark, colors.face_key, colors.face_key_share))
    }

    /// A face's label and value, and its marks' letters.
    fn on_face(colors: &Palette, face: &Face) -> [Pair; 6] {
        let (fill, ink, share) = (face.fill, face.ink, colors.face_key_share);
        let ((mark, face_mark), face_letter) = (marks(colors, face), mix(fill, colors.on_face_key, share));
        let value = if face.is_solid { mix(fill, ink, colors.control_key_share) } else { colors.button_muted };
        let line = mix(fill, colors.bevel_shade, colors.pattern_share);
        [
            pair(format!("{} label", face.name), ink, fill),
            pair(format!("{} label on the pattern", face.name), ink, line),
            pair(format!("{} value on the pattern", face.name), value, line),
            pair(format!("{} value", face.name), value, fill),
            pair(format!("{} key letter", face.name), fill, mark),
            pair(format!("{} face key letter", face.name), face_letter, face_mark),
        ]
    }

    /// Every ink drawn over a fill of its own.
    fn filled(colors: &Palette) -> Vec<Pair> {
        let selected = [colors.selected_text, colors.selected_muted, colors.selected_accent];
        let selections = [colors.selected_band, colors.selected_row, colors.selected_option];
        let jobs = job_inks(colors);
        let mut pairs = vec![
            pair("open tab", colors.open_tab_text, colors.open_tab),
            pair("chosen", colors.on_chosen, colors.chosen),
            pair("target", colors.on_target, colors.target),
            pair("target note", colors.target, colors.bar),
            pair("nand", colors.on_nand, colors.nand),
            pair("hint cap", colors.text, colors.bar_key),
            pair("warning on a lit row", colors.warning, colors.selected_row),
        ];
        pairs.extend(selections.iter().flat_map(|fill| selected.map(|ink| pair("selection", ink, *fill))));
        pairs.extend(
            [colors.success, colors.warning, colors.error]
                .map(|ink| pair("state on the band", ink, colors.selected_band)),
        );
        let levels = [colors.text, colors.success, colors.warning, colors.error];
        pairs.extend(
            levels.map(|level| pair("battery figure", colors.text, mix(colors.bar, level, colors.level_share))),
        );
        pairs.extend(
            [colors.text, colors.muted_text, colors.success, colors.warning]
                .map(|ink| pair("inset", ink, colors.inset)),
        );
        for fill in [colors.warning_band, colors.target_wash] {
            pairs.extend([colors.text, colors.muted_text, colors.success].map(|ink| pair("targeted row", ink, fill)));
        }
        pairs.extend(label_fills(colors).into_iter().map(|fill| pair("job label", colors.on_job, fill)));
        pairs.extend(jobs.into_iter().map(|ink| pair("lit job label", ink, colors.selected_tag)));
        for fill in [colors.tag, colors.selected_tag] {
            pairs.extend([colors.warning, colors.muted_text].map(|ink| pair("tag", ink, fill)));
        }
        for ink in [colors.success, colors.error] {
            pairs.push(pair("lit end label", ink, colors.selected_tag));
        }
        pairs.extend([colors.warning, colors.on_strip_tag].map(|ink| pair("strip tag", ink, colors.strip_tag)));
        pairs.extend(faces(colors).iter().flat_map(|face| on_face(colors, face)));
        pairs
    }

    #[test]
    fn every_ink_reads_on_its_fill_in_every_theme() {
        let faults = |theme: Theme| {
            let low = move |pair: Pair| {
                let ratio = contrast(shown(pair.ink), shown(pair.fill));
                (ratio < floor(theme)).then(|| format!("{theme:?} {}: {ratio:.2}", pair.name))
            };
            filled(theme.palette()).into_iter().filter_map(low)
        };
        let all: Vec<String> = Theme::ALL.into_iter().flat_map(faults).collect();
        assert!(all.is_empty(), "{all:#?}");
    }

    #[test]
    fn every_key_mark_stands_apart_from_its_face_in_every_theme() {
        let faults = |theme: Theme| {
            let colors = theme.palette();
            let low = move |face: Face| {
                let (mark, face_mark) = marks(colors, &face);
                let ratio = contrast(shown(mark), shown(face.fill)).min(contrast(shown(face_mark), shown(face.fill)));
                (ratio < MARK).then(|| format!("{theme:?} {} key mark: {ratio:.2}", face.name))
            };
            faces(colors).into_iter().filter_map(low)
        };
        let all: Vec<String> = Theme::ALL.into_iter().flat_map(faults).collect();
        assert!(all.is_empty(), "{all:#?}");
    }

    #[test]
    fn state_inks_read_on_every_ground_in_every_theme() {
        for theme in Theme::ALL {
            let colors = theme.palette();
            for ground in [colors.surface, colors.panel, colors.bar, colors.sheet] {
                let inks = [colors.accent, colors.success, colors.warning, colors.error];
                assert!(inks.iter().all(|ink| contrast(*ink, ground) >= floor(theme)), "{theme:?}");
            }
        }
    }

    #[test]
    fn every_theme_keeps_mark_inks_readable_on_the_status_bar() {
        for theme in Theme::ALL {
            let colors = theme.palette();
            let bar = shown(colors.bar);
            for ink in [colors.accent, colors.warning, colors.error, colors.muted_text] {
                let ratio = contrast(shown(ink), bar);
                assert!(ratio >= floor(theme), "{theme:?}: mark ink on bar {ratio:.2}");
            }
            assert_ne!(shown(colors.track), bar, "{theme:?}: gauge outline matches bar");
        }
    }

    #[test]
    fn the_pointer_shows_on_every_selection_and_the_open_tab() {
        for palette in Theme::ALL.map(ThemePalette::palette) {
            let bands = [palette.selected_band, palette.selected_row];
            assert!(bands.iter().all(|band| contrast(shown(palette.chosen), shown(*band)) >= MARK));
            assert!(contrast(shown(palette.open_tab_text), shown(palette.open_tab)) >= MARK);
        }
    }

    #[test]
    fn the_tabs_signs_show_on_an_open_or_closed_tab() {
        for palette in Theme::ALL.map(ThemePalette::palette) {
            let tabs = [palette.bar, palette.open_tab];
            let signs = [palette.music_flow, palette.success];
            assert!(signs.iter().all(|sign| tabs.iter().all(|tab| contrast(shown(*sign), shown(*tab)) >= MARK)));
        }
    }

    #[test]
    fn the_knob_shows_on_either_track() {
        for palette in Theme::ALL.map(ThemePalette::palette) {
            assert!([palette.chosen, palette.switch_off].iter().all(|track| contrast(palette.knob, *track) >= MARK));
        }
    }

    #[test]
    fn label_fills_show_on_the_list_the_card_and_the_selected_band() {
        for theme in Theme::ALL {
            let colors = theme.palette();
            let grounds = [colors.surface, colors.panel, colors.selected_band, colors.selected_row];
            let low = |fill: u32| grounds.iter().any(|ground| contrast(shown(fill), shown(*ground)) < MARK);
            assert!(!label_fills(colors).into_iter().any(low), "{theme:?}");
        }
    }

    /// The least contrast between the strip's pills and the surface.
    const PILL: f64 = 1.35;

    #[test]
    fn the_strips_pills_stand_apart_from_the_surface_in_every_theme() {
        for theme in Theme::ALL {
            let colors = theme.palette();
            let ratio = contrast(shown(colors.strip_tag), shown(colors.surface));
            assert!(ratio >= PILL, "{theme:?}: {ratio:.2}");
        }
    }

    #[test]
    fn a_lit_rows_plain_label_face_shows_on_the_lit_row() {
        for palette in Theme::ALL.map(ThemePalette::palette) {
            assert!(contrast(shown(palette.selected_tag), shown(palette.warning)) >= MARK);
        }
    }

    /// The most contrast a label shadow keeps with its face.
    const FAINT: f64 = 2.3;

    #[test]
    fn a_label_shadow_stays_faint_on_the_plain_faces() {
        for theme in Theme::ALL {
            let colors = theme.palette();
            for face in [colors.button, colors.quiet_button] {
                let shadow = mix(face, colors.bevel_shade, colors.label_shadow_share);
                assert!(contrast(shown(shadow), shown(face)) <= FAINT, "{theme:?}");
            }
        }
    }

    /// The least CIEDE2000 distance that tells two inks apart.
    const APART: f64 = 12.0;
    /// The least Lab chroma that reads as a colour.
    const COLOURFUL: f64 = 25.0;

    /// CIE L*, a* and b* of `rgb` under D65.
    fn lab(rgb: u32) -> [f64; 3] {
        let linear = |shift: u32| {
            let value = f64::from((rgb >> shift) & 0xFF) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        let (red, green, blue) = (linear(16), linear(8), linear(0));
        let root = |value: f64, white: f64| {
            let ratio = value / white;
            if ratio > 0.008_856 { ratio.cbrt() } else { 7.787 * ratio + 16.0 / 116.0 }
        };
        let fx = root(0.412_456_4 * red + 0.357_576_1 * green + 0.180_437_5 * blue, 0.950_47);
        let fy = root(0.212_672_9 * red + 0.715_152_2 * green + 0.072_175_0 * blue, 1.0);
        let fz = root(0.019_333_9 * red + 0.119_192_0 * green + 0.950_304_1 * blue, 1.088_83);
        [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
    }

    /// Chroma, and hue in degrees, of an a*, b* pair.
    fn polar(green_red: f64, blue_yellow: f64) -> (f64, f64) {
        (green_red.hypot(blue_yellow), blue_yellow.atan2(green_red).to_degrees().rem_euclid(360.0))
    }

    /// The CIEDE2000 distance between two L*, a*, b* colours.
    fn distance([light_one, red_one, yellow_one]: [f64; 3], [light_two, red_two, yellow_two]: [f64; 3]) -> f64 {
        let mean = f64::midpoint(red_one.hypot(yellow_one), red_two.hypot(yellow_two));
        let stretch = 1.0 + 0.5 * (1.0 - (mean.powi(7) / (mean.powi(7) + 25_f64.powi(7))).sqrt());
        let ((chroma_one, hue_one), (chroma_two, hue_two)) =
            (polar(red_one * stretch, yellow_one), polar(red_two * stretch, yellow_two));
        let has_hue = chroma_one * chroma_two != 0.0;
        let turn = match hue_two - hue_one {
            _ if !has_hue => 0.0,
            gap if gap > 180.0 => gap - 360.0,
            gap if gap < -180.0 => gap + 360.0,
            gap => gap,
        };
        let sum = hue_one + hue_two;
        let mean_hue = match () {
            () if !has_hue => sum,
            () if (hue_one - hue_two).abs() <= 180.0 => sum / 2.0,
            () if sum < 360.0 => f64::midpoint(sum, 360.0),
            () => (sum - 360.0) / 2.0,
        };
        let (mean_light, mean_chroma) = (f64::midpoint(light_one, light_two), f64::midpoint(chroma_one, chroma_two));
        let degrees = |angle: f64| angle.to_radians();
        let hue_shape = 1.0 - 0.17 * degrees(mean_hue - 30.0).cos()
            + 0.24 * degrees(2.0 * mean_hue).cos()
            + 0.32 * degrees(3.0 * mean_hue + 6.0).cos()
            - 0.20 * degrees(4.0 * mean_hue - 63.0).cos();
        let blue_turn = 30.0 * (-((mean_hue - 275.0) / 25.0).powi(2)).exp();
        let rotation = -2.0
            * (mean_chroma.powi(7) / (mean_chroma.powi(7) + 25_f64.powi(7))).sqrt()
            * degrees(2.0 * blue_turn).sin();
        let light = (light_two - light_one)
            / (1.0 + 0.015 * (mean_light - 50.0).powi(2) / (20.0 + (mean_light - 50.0).powi(2)).sqrt());
        let chroma = (chroma_two - chroma_one) / (1.0 + 0.045 * mean_chroma);
        let hue = 2.0 * (chroma_one * chroma_two).sqrt() * degrees(turn / 2.0).sin()
            / (1.0 + 0.015 * mean_chroma * hue_shape);
        (light * light + chroma * chroma + hue * hue + rotation * chroma * hue).sqrt()
    }

    #[test]
    fn the_distance_matches_the_published_test_data() {
        // Reference pairs from Sharma, Wu and Dalal's published data.
        let pairs = [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
            ([50.0, 2.5, 0.0], [61.0, -5.0, 29.0], 22.8977),
            ([50.0, 2.5, 0.0], [56.0, -27.0, -3.0], 31.9030),
            ([50.0, 2.5, 0.0], [58.0, 24.0, 15.0], 19.4535),
            ([50.0, 2.49, -0.001], [50.0, -2.49, 0.0009], 7.1792),
            ([50.0, -0.001, 2.49], [50.0, 0.0009, -2.49], 4.8045),
        ];
        for (one, two, published) in pairs {
            assert!((distance(one, two) - published).abs() < 1e-4, "{one:?} {two:?}");
        }
    }

    /// Install may sit near success: both mean done.
    fn excused(theme: Theme, job: &str, other: &str) -> bool {
        job == "install" && other == "success" && matches!(theme, Theme::Gruvbox | Theme::Balatro | Theme::Contrast)
    }

    #[test]
    fn every_job_label_is_a_colour_told_apart_from_the_other_inks_of_a_row() {
        let mut faults = Vec::new();
        for theme in Theme::ALL {
            let colors = theme.palette();
            let labels: Vec<(&str, u32)> = JOB_NAMES.into_iter().zip(job_inks(colors)).collect();
            let others = [
                ("text", colors.text),
                ("selected text", colors.selected_text),
                ("muted text", colors.muted_text),
                ("success", colors.success),
                ("target", colors.target),
                ("warning", colors.warning),
                ("error", colors.error),
            ];
            for &(name, rgb) in &labels {
                let ink = lab(shown(rgb));
                let [_, red, yellow] = ink;
                if red.hypot(yellow) < COLOURFUL {
                    faults.push(format!("{theme:?} {name}: chroma {:.1}", red.hypot(yellow)));
                }
                let rivals =
                    labels.iter().chain(&others).filter(|&&(other, _)| other != name && !excused(theme, name, other));
                for &(other, against) in rivals {
                    let gap = distance(ink, lab(shown(against)));
                    if gap < APART {
                        faults.push(format!("{theme:?} {name}: {gap:.1} from {other}"));
                    }
                }
            }
        }
        assert!(faults.is_empty(), "{faults:#?}");
    }
}
