//! The browsing panel: item, pad and buttons.

use super::button::{self, Button, CONTROL_HEIGHT, Look, STACKED_HEIGHT, Tint};
use super::card::{VALUE_DROP, fact_at, panel};
use super::controls::{self, PANEL_SLOTS, ROW_TOP};
use super::files::kind_frame;
use super::header::{Fit, Header};
use super::ink;
use super::measure::{
    BODY_TOP, CARD_INSET, CARD_WIDTH, CHIPS_TOP, COLUMN_GAP, GROUP_GAP, HAIRLINE, HEADER_LEFT, HEADER_RIGHT,
    ICON_FRAME_RADIUS, KIND_ICON, MARGIN, TIGHT_GAP,
};
use super::page::{Page, Shape};
use super::parts::{Rect, rect};
use super::pill::{CHIP_HEIGHT, CHIP_PADDING};
use super::pills::{Strip, chip_run};
use super::search;
use super::writing::{below, middle_baseline, put, put_mid, put_right, squeeze};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::model::controls::{arrows, files, music};
use crate::model::{
    Acts, Binding, Fact, FileInfo, FileKind, FilePanel, Flowing, MiniPlayer, MusicView, PREVIEW_HEIGHT, PREVIEW_WIDTH,
    PanelEmpty, Touch,
};
use crate::text::Text;

const CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 58);
/// Compact top card on Music panels.
const MUSIC_CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 52);
/// From the card's sides to its picture and text.
const INSET: i32 = CARD_INSET;
const PREVIEW_TOP: i32 = 7;
/// The detail line, then the facts.
const DETAIL_TOP: i32 = 37;
const FACTS_TOP: i32 = 55;
const MUSIC_DETAIL_TOP: i32 = 35;
const MUSIC_FACTS_TOP: i32 = 50;
const FACTS_SHOWN: usize = 3;
const VIEW: Rect = PANEL_SLOTS[0];
const OPTIONS: Rect = PANEL_SLOTS[1];
const SELECT: Rect = PANEL_SLOTS[2];
const PRIMARY: Rect = PANEL_SLOTS[3];
const STATUS_TOP: i32 = 104;
/// Tappable two-line mini-player plaque shown on Music views.
pub(super) const MINI_PLAYER: Rect = rect(MARGIN, 90, CARD_WIDTH, 44);
/// Animated equalizer icon size on the mini-player plaque.
const MINI_ICON: i32 = 16;
const MINI_BUTTON_HEIGHT: i32 = STACKED_HEIGHT;
const MINI_BUTTON_INSET: i32 = COLUMN_GAP;
const MINI_BUTTON_MIN: i32 = 76;
const MINI_BUTTON_MAX: i32 = 132;
const MINI_TITLE_TOP: i32 = 7;
const MINI_DETAIL_TOP: i32 = 24;
/// Intermittent marquee timing at ten frames a second.
const MARQUEE_HOLD_START: u32 = 25;
const MARQUEE_STEP_PX: i32 = 2;
const MARQUEE_HOLD_END: u32 = 15;
/// Upper edge of the Music view chips touch band.
const MUSIC_CHIPS_HIT_TOP: i32 = 136;
/// The icon box, and the gap before text.
const THUMB: i32 = 42;
const MUSIC_THUMB: i32 = 40;
const THUMB_GAP: i32 = 10;
const FACT_GAP: i32 = 14;
/// Room kept for the first fact.
const FIRST_FACT_MIN: i32 = 64;
/// Between a mark's letter and its label.
const MARK_GAP: i32 = TIGHT_GAP;

const _: () = assert!(MUSIC_CARD.bottom() < MINI_PLAYER.y);
const _: () = assert!(MINI_PLAYER.bottom() < MUSIC_CHIPS_HIT_TOP);
const _: () = assert!(MUSIC_CHIPS_HIT_TOP < CHIPS_TOP);
const _: () = assert!(CHIPS_TOP + CHIP_HEIGHT < ROW_TOP);

/// Horizontal pixel offset for an intermittent scrolling title.
pub(super) fn marquee_offset(text_w: i32, room: i32, steps: u32) -> i32 {
    let overflow = text_w - room;
    if overflow <= 0 || room <= 0 {
        return 0;
    }
    let scroll = (overflow as u32).div_ceil(MARQUEE_STEP_PX as u32) - 1;
    let phase = steps % (MARQUEE_HOLD_START + scroll + MARQUEE_HOLD_END);
    if phase < MARQUEE_HOLD_START {
        0
    } else if phase < MARQUEE_HOLD_START + scroll {
        (phase - MARQUEE_HOLD_START + 1) as i32 * MARQUEE_STEP_PX
    } else {
        overflow
    }
}

/// Placed button and text room inside `MINI_PLAYER`.
struct MiniLayout {
    label: &'static str,
    button: Rect,
    text_left: i32,
    room: i32,
}

fn mini_player_layout(is_resume: bool, language: Language) -> MiniLayout {
    let label = language.text(if is_resume { Label::ActionResume } else { Label::ControlPlayer });
    let btn_w = button::natural(music::NOW_PLAYING.key, label).clamp(MINI_BUTTON_MIN, MINI_BUTTON_MAX);
    let btn_x = MINI_PLAYER.right() - MINI_BUTTON_INSET - btn_w;
    let btn_y = MINI_PLAYER.y + (MINI_PLAYER.h - MINI_BUTTON_HEIGHT) / 2;
    let button = rect(btn_x, btn_y, btn_w, MINI_BUTTON_HEIGHT);
    let text_left = MINI_PLAYER.x + INSET + MINI_ICON + COLUMN_GAP;
    let room = (button.x - COLUMN_GAP - text_left).max(0);
    MiniLayout { label, button, text_left, room }
}

/// Whether `mini`'s song title exceeds the plaque's text room.
pub fn mini_player_overflows(mini: &MiniPlayer, language: Language) -> bool {
    let layout = mini_player_layout(mini.is_resume, language);
    Text::Value.width(&mini.title) > layout.room
}

/// The kind's icon, or the preview.
fn thumb(canvas: &mut Canvas, info: &FileInfo, area: Rect, thumb_side: i32) -> i32 {
    let (x, y) = (area.x + INSET, area.y + PREVIEW_TOP);
    if let Some(preview) = info.preview.as_ref().filter(|preview| preview.width > 0 && preview.width <= PREVIEW_WIDTH) {
        let (wide, high) = (preview.width as i32, (preview.rows.len() / preview.width).min(PREVIEW_HEIGHT) as i32);
        let room = (PREVIEW_WIDTH as i32, PREVIEW_HEIGHT as i32);
        canvas.blit(x + (room.0 - wide) / 2, y + (room.1 - high) / 2, wide, &preview.rows[..(high * wide) as usize]);
        return room.0;
    }
    let y = area.y + (area.h - thumb_side) / 2;
    kind_frame(canvas, rect(x, y, thumb_side, thumb_side), ICON_FRAME_RADIUS, (KIND_ICON, info.kind));
    thumb_side
}

/// The first fact takes the rest; others sit right.
fn facts(canvas: &mut Canvas, left: i32, right: i32, y: i32, list: &[Fact]) {
    let colors = canvas.palette;
    let list = &list[..list.len().min(FACTS_SHOWN)];
    let Some((first, rest)) = list.split_first() else { return };
    let mut widths: Vec<i32> =
        rest.iter().map(|fact| Text::Caption.width(&fact.label).max(Text::Value.width(&fact.value))).collect();
    squeeze(&mut widths, right - left - FIRST_FACT_MIN - FACT_GAP * rest.len() as i32);
    let mut edge = right;
    for (fact, w) in rest.iter().zip(&widths).rev() {
        fact_at(canvas, (edge - w, y, *w), (&fact.label, &fact.value), colors.tone(fact.tone));
        edge -= w + FACT_GAP;
    }
    let w = edge - left;
    let Some(mark) = &first.mark else {
        return fact_at(canvas, (left, y, w), (&first.label, &first.value), colors.tone(first.tone));
    };
    let letter =
        put(canvas, Text::Compact.inked(colors.tone(mark.tone)), left, below(Text::Compact, y), w, &mark.letter);
    let shift = letter - left + MARK_GAP;
    put(canvas, Text::Caption, left + shift, below(Text::Caption, y), w - shift, &first.label);
    put(canvas, Text::Value.inked(colors.tone(first.tone)), left, below(Text::Value, y + VALUE_DROP), w, &first.value);
}

/// The info card: picture, detail line and facts.
fn card(canvas: &mut Canvas, file_panel: &FilePanel) {
    let colors = canvas.palette;
    let is_music = file_panel.acts.music_view().is_some();
    let (area, thumb_side, detail_top, facts_top) = if is_music {
        (MUSIC_CARD, MUSIC_THUMB, MUSIC_DETAIL_TOP, MUSIC_FACTS_TOP)
    } else {
        (CARD, THUMB, DETAIL_TOP, FACTS_TOP)
    };
    panel(canvas, area);
    let Some(info) = &file_panel.item else {
        let empty = match (file_panel.is_searched, file_panel.empty) {
            (true, _) => Label::EmptyNoMatch,
            (false, PanelEmpty::Loading) => Label::EmptyLoading,
            (false, PanelEmpty::Folder) => Label::EmptyFolder,
        };
        put_mid(canvas, Text::Empty, area, canvas.label(empty));
        return;
    };
    let left = area.x + INSET + thumb(canvas, info, area, thumb_side) + THUMB_GAP;
    let right = area.right() - INSET;
    let detail = if info.kind == FileKind::Nand { colors.nand } else { colors.muted_text };
    put(canvas, Text::Detail.inked(detail), left, below(Text::Caption, detail_top), right - left, &info.detail);
    facts(canvas, left, right, facts_top, &info.facts);
}

/// Selection at the left, clipboard at the right.
fn status(canvas: &mut Canvas, file_panel: &FilePanel) {
    if file_panel.acts.music_view().is_some() {
        return;
    }
    let colors = canvas.palette;
    let base = below(Text::Caption, STATUS_TOP);
    let board = if file_panel.clipboard.is_empty() {
        String::new()
    } else {
        canvas.language.fill(Label::FilesClipboard, &[&file_panel.clipboard])
    };
    let mut widths = [Text::Caption.width(&file_panel.status), Text::Caption.width(&board)];
    squeeze(&mut widths, HEADER_RIGHT - HEADER_LEFT - GROUP_GAP);
    put(
        canvas,
        Text::Detail.inked(colors.tone(file_panel.status_tone)),
        HEADER_LEFT,
        base,
        widths[0],
        &file_panel.status,
    );
    put_right(canvas, Text::Caption, HEADER_RIGHT, base, widths[1], &board);
}

/// Tappable now-playing plaque under the song card.
fn mini_player(canvas: &mut Canvas, mini: &MiniPlayer, flow: Option<Flowing>) {
    let colors = canvas.palette;
    let layout = mini_player_layout(mini.is_resume, canvas.language);
    panel(canvas, MINI_PLAYER);
    let bars = if mini.is_playing
        && let Some(flow) = flow.filter(|flow| flow.has_song)
    {
        ink::PLAYING_DANCE[(flow.steps as usize) % ink::PLAYING_DANCE.len()]
    } else {
        ink::PLAYING
    };
    let icon_ink = if mini.is_playing {
        colors.activity_flow
    } else if mini.is_resume {
        colors.muted_text
    } else {
        colors.accent
    };
    let icon_x = MINI_PLAYER.x + INSET;
    let icon_y = MINI_PLAYER.y + (MINI_PLAYER.h - MINI_ICON) / 2;
    ink::icon(canvas, bars, icon_x, icon_y, MINI_ICON, icon_ink);
    let has_detail = !mini.detail.is_empty();
    let title_base = if has_detail {
        below(Text::Value, MINI_PLAYER.y + MINI_TITLE_TOP)
    } else {
        middle_baseline(Text::Value, MINI_PLAYER.y, MINI_PLAYER.h)
    };
    let title_w = Text::Value.width(&mini.title);
    if title_w > layout.room {
        let offset = flow
            .filter(|flow| flow.has_marquee)
            .map_or(0, |flow| marquee_offset(title_w, layout.room, flow.marquee_steps));
        let clip = rect(layout.text_left, MINI_PLAYER.y + HAIRLINE, layout.room, MINI_PLAYER.h - 2 * HAIRLINE);
        canvas.clipped(clip.x, clip.y, clip.w, clip.h, |canvas| {
            canvas.text(Text::Value, layout.text_left - offset, title_base, &mini.title);
        });
    } else {
        canvas.text(Text::Value, layout.text_left, title_base, &mini.title);
    }
    if has_detail {
        let detail_base = below(Text::Caption, MINI_PLAYER.y + MINI_DETAIL_TOP);
        put(canvas, Text::Caption, layout.text_left, detail_base, layout.room, &mini.detail);
    }
    let open = Button::new(music::NOW_PLAYING.key, layout.label, Look::Wide(Tint::Plain), layout.button);
    button::draw(canvas, &open);
}

/// Whether only `mini_player` differs on a Music browsing panel.
pub(super) fn is_same_music_frame(before: &FilePanel, after: &FilePanel) -> bool {
    let FilePanel {
        item,
        can_go_up,
        primary,
        is_primary_on,
        status,
        status_tone,
        mini_player: _,
        acts,
        clipboard,
        is_searched,
        empty,
    } = before;
    acts.music_view().is_some()
        && item == &after.item
        && can_go_up == &after.can_go_up
        && primary == &after.primary
        && is_primary_on == &after.is_primary_on
        && status == &after.status
        && status_tone == &after.status_tone
        && acts == &after.acts
        && clipboard == &after.clipboard
        && is_searched == &after.is_searched
        && empty == &after.empty
}

/// Whether `flow` visibly changes the mini-player plaque.
pub(super) fn mini_player_flow_changes(
    file_panel: &FilePanel,
    language: Language,
    before: Option<Flowing>,
    after: Option<Flowing>,
) -> bool {
    if file_panel.acts.music_view().is_none() {
        return false;
    }
    let Some(mini) = &file_panel.mini_player else { return false };
    if mini.is_playing {
        let frame = |flow: Option<Flowing>| {
            flow.filter(|flow| flow.has_song).map(|flow| (flow.steps as usize) % ink::PLAYING_DANCE.len())
        };
        if frame(before) != frame(after) {
            return true;
        }
    }
    let title_w = Text::Value.width(&mini.title);
    let room = mini_player_layout(mini.is_resume, language).room;
    let offset = |flow: Option<Flowing>| {
        flow.filter(|flow| flow.has_marquee).map_or(0, |flow| marquee_offset(title_w, room, flow.marquee_steps))
    };
    offset(before) != offset(after)
}

/// Repaints `MINI_PLAYER` alone over the surface background.
pub(super) fn redraw_mini_player(canvas: &mut Canvas, file_panel: &FilePanel, flow: Option<Flowing>) {
    let area = MINI_PLAYER;
    let background = canvas.palette.surface;
    canvas.clipped(area.x, area.y, area.w, area.h, |canvas| {
        canvas.rect(area.x, area.y, area.w, area.h, background);
        if let Some(mini) = &file_panel.mini_player {
            mini_player(canvas, mini, flow);
        }
    });
}

fn view_chip_label(view: MusicView) -> Label {
    match view {
        MusicView::Folders => Label::ChipFolders,
        MusicView::Artists => Label::ChipArtists,
        MusicView::Albums => Label::ChipAlbums,
        MusicView::Playlists => Label::ChipPlaylists,
    }
}

/// The Music view chips strip, slid to show `view`.
fn music_chips(language: Language, view: MusicView) -> Strip<'static> {
    let labels: Vec<(usize, &'static str)> =
        MusicView::ALL.iter().enumerate().map(|(i, item)| (i, language.text(view_chip_label(*item)))).collect();
    let shift = chip_run((CARD.x, CARD.w), TIGHT_GAP, CHIP_PADDING, &labels).rest(view.index(), 0);
    Strip::slid((CARD.x, CARD.w), CHIPS_TOP, TIGHT_GAP, CHIP_PADDING, &labels, shift)
}

/// What the Y, X and SELECT slots do.
fn slot_bindings(acts: Acts) -> [Binding; 3] {
    if acts == Acts::Choose {
        [files::USE_FOLDER, files::NEW_FOLDER, files::CANCEL]
    } else {
        [files::VIEW, files::OPTIONS, files::SELECT]
    }
}

/// One row of controls under the Music view chips strip.
fn music_buttons(file_panel: &FilePanel, language: Language) -> Vec<Button<'_>> {
    let primary_label = file_panel.primary.as_deref().unwrap_or_else(|| language.text(files::OPEN.label));
    if file_panel.acts == Acts::SongsEmpty {
        let area = rect(MARGIN, ROW_TOP, CARD_WIDTH, CONTROL_HEIGHT);
        let primary = Button::new(files::PRIMARY, primary_label, Look::Wide(Tint::Primary), area)
            .enabled(file_panel.primary.is_some() && file_panel.is_primary_on);
        return vec![primary];
    }
    let plain = |binding: Binding, at: usize| {
        controls::plain_at(binding.key, language.text(binding.label), controls::slot(at, 5, ROW_TOP))
    };
    let primary =
        Button::new(files::PRIMARY, primary_label, Look::Control(Tint::Primary), controls::slot(2, 5, ROW_TOP))
            .enabled(file_panel.primary.is_some() && file_panel.is_primary_on);
    vec![
        plain(arrows::UP, 0),
        plain(arrows::DOWN, 1),
        primary,
        plain(files::OPTIONS, 3).enabled(file_panel.acts.has_options()),
        plain(music::SORT, 4).enabled(file_panel.acts.sorts()),
    ]
}

/// Options, the main action, and the view and select slots.
fn slots(file_panel: &FilePanel, language: Language) -> Vec<Button<'_>> {
    let [view, options, select] = slot_bindings(file_panel.acts);
    // Without an action, a dimmed Open.
    let primary = file_panel.primary.as_deref().unwrap_or_else(|| language.text(files::OPEN.label));
    let plain = |binding: Binding, area: Rect| controls::plain_at(binding.key, language.text(binding.label), area);
    let primary = Button::new(files::PRIMARY, primary, Look::Control(Tint::Primary), PRIMARY)
        .enabled(file_panel.primary.is_some() && file_panel.is_primary_on);
    vec![
        plain(options, OPTIONS).enabled(file_panel.acts.has_options()),
        primary,
        plain(view, VIEW).enabled(file_panel.acts.sorts()),
        plain(select, SELECT).enabled(file_panel.acts.sorts()),
    ]
}

impl Page for FilePanel {
    /// The item's name; the slots, then the arrows.
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let fallback = if self.acts.music_view().is_some() { Label::TabMusic } else { Label::HeadFiles };
        let (title, position) =
            self.item.as_ref().map_or((language.text(fallback), ""), |i| (i.name.as_str(), i.position.as_str()));
        let end = search::header_end(self.acts.searches());
        let header = Header::new(title, position).back(self.can_go_up).until(end).fit(Fit::Cut(Cut::Middle));
        let buttons = if self.acts.music_view().is_some() {
            music_buttons(self, language)
        } else {
            slots(self, language).into_iter().chain(controls::panel_arrows(language)).collect()
        };
        Shape::new(header, buttons)
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        card(canvas, self);
        status(canvas, self);
        if let Some(view) = self.acts.music_view() {
            music_chips(canvas.language, view).draw(canvas, Some(view.index()));
        }
        if self.acts.searches() {
            search::control(canvas, self.is_searched);
        }
    }

    fn flow(&self, canvas: &mut Canvas, flow: Option<Flowing>) {
        if self.acts.music_view().is_some()
            && let Some(mini) = &self.mini_player
        {
            mini_player(canvas, mini, flow);
        }
    }

    fn touch(&self, language: Language, x: i32, y: i32) -> Option<Touch> {
        if let Some(found) = search::touch(x, y).filter(|_| self.acts.searches()) {
            return Some(found);
        }
        if let Some(view) = self.acts.music_view() {
            if self.mini_player.is_some() && MINI_PLAYER.has(x, y) {
                return Some(Touch::Playing);
            }
            return music_chips(language, view).hit((MUSIC_CHIPS_HIT_TOP, ROW_TOP), x, y);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::pack;
    use crate::palette::{Theme, ThemePalette};

    #[test]
    fn marquee_holds_at_ends_scrolls_smoothly_and_stays_still_when_fitting() {
        assert_eq!((MARQUEE_HOLD_START, MARQUEE_HOLD_END), (25, 15));
        assert_eq!(marquee_offset(100, 180, 0), 0);
        assert_eq!(marquee_offset(180, 180, 40), 0);
        assert_eq!(marquee_offset(200, 0, 40), 0);
        // 41 px overflow: 25 start, 20 scroll, 15 end.
        for step in 0..=60 {
            let expected = if step < 25 || step == 60 {
                0
            } else if step < 45 {
                (step - 24) as i32 * 2
            } else {
                41
            };
            assert_eq!(marquee_offset(221, 180, step), expected, "41px step {step}");
        }
        // Tiny overflows advance cleanly with exact hold lengths.
        for (overflow, scroll) in [(1, 0), (2, 0), (3, 1), (4, 1)] {
            let cycle = 25 + scroll + 15;
            assert_eq!(marquee_offset(100 + overflow, 100, 24), 0, "overflow {overflow} last start");
            assert_eq!(
                marquee_offset(100 + overflow, 100, 25),
                if scroll == 0 { overflow } else { 2 },
                "overflow {overflow} first move"
            );
            assert_eq!(marquee_offset(100 + overflow, 100, 25 + scroll), overflow, "overflow {overflow} first end");
            assert_eq!(marquee_offset(100 + overflow, 100, cycle - 1), overflow, "overflow {overflow} last end");
            assert_eq!(marquee_offset(100 + overflow, 100, cycle), 0, "overflow {overflow} wrap");
        }
    }

    #[test]
    fn playing_dance_frames_are_all_distinct_and_visible() {
        for theme in Theme::ALL {
            let colors = theme.palette();
            let bg = pack(colors.panel);
            let mut frames = Vec::new();
            for (step, bars) in ink::PLAYING_DANCE.iter().enumerate() {
                let mut canvas = Canvas::new(MINI_ICON, MINI_ICON);
                canvas.set_palette(colors);
                canvas.clear(colors.panel);
                ink::icon(&mut canvas, bars, 0, 0, MINI_ICON, colors.activity_flow);
                let pixels = canvas.pixels().to_vec();
                assert!(pixels.iter().any(|pixel| *pixel != bg), "{theme:?} frame {step} drew nothing");
                assert!(!frames.contains(&pixels), "{theme:?} frame {step} duplicated earlier frame");
                frames.push(pixels);
            }
        }
    }
}
