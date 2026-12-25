//! The controls a page names on the top screen's strip.

use std::slice;

use ui::Label;
use ui::model::{Binding, Bottom, BottomScreen, Command, Held, Hint, Key, Keyboard, Prompt, TopScreen};

use crate::language;

#[cfg(test)]
mod tests;

/// A control's name: a table label or a fixed word.
#[derive(Clone, Copy)]
enum Name {
    Label(Label),
    Fixed(&'static str),
}

/// One control of a page, with its keys.
#[derive(Clone, Copy)]
pub struct Control {
    keys: &'static [Key],
    name: Name,
    /// Named on the top screen whatever its keys.
    is_listed: bool,
    /// Keys pressed together, shown in one `+` pill.
    is_chord: bool,
}

impl Control {
    /// Named on the top screen by a label.
    pub const fn named(keys: &'static [Key], label: Label) -> Control {
        Control { keys, name: Name::Label(label), is_listed: false, is_chord: false }
    }

    /// Keys pressed together, shown in one `+` pill.
    pub const fn chord(keys: &'static [Key], label: Label) -> Control {
        Control { keys, name: Name::Label(label), is_listed: false, is_chord: true }
    }

    /// Named on the top screen; its key shows nowhere else.
    pub const fn listed(keys: &'static [Key], label: Label) -> Control {
        Control { keys, name: Name::Label(label), is_listed: true, is_chord: false }
    }

    /// A page's declared control, named by its label.
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "its key is borrowed for good")]
    pub const fn bound(binding: &'static Binding) -> Control {
        Control::named(slice::from_ref(&binding.key), binding.label)
    }

    /// Named on the top screen by a fixed word.
    pub const fn hint(keys: &'static [Key], label: &'static str) -> Control {
        Control { keys, name: Name::Fixed(label), is_listed: false, is_chord: false }
    }

    fn label(self) -> &'static str {
        match self.name {
            Name::Label(label) => language::text(label),
            Name::Fixed(word) => word,
        }
    }
}

/// The strip along the bottom of the top screen.
pub fn hints(controls: &[Control]) -> Vec<Hint> {
    let named = |control: &&Control| control.is_listed || control.keys.iter().any(|key| key.is_general());
    let to_hint = |control: &Control| {
        if control.is_chord {
            Hint::fixed_chord(control.keys, control.label())
        } else {
            Hint::fixed(control.keys, control.label())
        }
    };
    controls.iter().filter(named).map(to_hint).collect()
}

/// A prompt's keys; with `short` confirm, A alone ticks.
pub fn prompt_hints(prompt: &Prompt, short: Option<Label>) -> Vec<Hint> {
    let cancel = Hint::new(vec![prompt.cancel.key], prompt.cancel.label.clone());
    let tick_key = prompt.tick_key().filter(|_| short.is_none()).map(|own: &Command| own.key);
    let keys: Vec<Key> = [Key::A].into_iter().chain(tick_key).collect();
    // A also presses the button the pad has lit.
    let open = !prompt.is_picked_by_pad() && prompt.choices.iter().any(|choice| choice.is_enabled);
    let tick = open.then(|| Hint::new(keys, language::string(Label::ButtonSelect)));
    // Keyed buttons show their own keys; A and B stay.
    [cancel].into_iter().chain(tick).collect()
}

/// Lights what `held` acts through on both screens.
pub fn light(held: Option<Held>, (top, bottom): (TopScreen, BottomScreen)) -> (TopScreen, BottomScreen) {
    // General keys act only where the bottom line names them.
    let held = held.filter(|held| held.key().is_none_or(|key| !key.is_general() || top.names(key)));
    // Under Options or a question the list lights nothing.
    let is_covered = bottom.prompt.is_some() || matches!(bottom.body, Bottom::Grid(_));
    let key = held.and_then(Held::key).filter(|_| !is_covered);
    let (held, bottom) = pressed(held, bottom);
    (TopScreen { held: key, ..top }, BottomScreen { held, ..bottom })
}

/// A touched spot lights through the keyboard alone.
fn pressed(held: Option<Held>, bottom: BottomScreen) -> (Option<Held>, BottomScreen) {
    let Some(Held::Spot(at)) = held else { return (held, bottom) };
    match bottom.body {
        Bottom::Keyboard(board) if bottom.prompt.is_none() => {
            let pressed = board.spots().get(at).copied();
            (held, BottomScreen { body: Bottom::Keyboard(Keyboard { pressed, ..board }), ..bottom })
        }
        body => (None, BottomScreen { body, ..bottom }),
    }
}
