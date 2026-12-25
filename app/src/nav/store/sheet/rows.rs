//! The rows of an install's question: one script of several, and add-ons.

use ui::Label;
use ui::model::{Choice, Key, PICK_KEY, Tone};

use crate::language;
use crate::nav::Keys;
use crate::nav::store::orders::{Offer, Offered, add_on};

/// What a row stands for; scripts by their place in the offer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// One of the scripts that install the app.
    Main(usize),
    /// None of them: the app stays as it is.
    NoMain,
    /// Goes with any of them, and with other add-ons.
    AddOn(usize),
}

impl Kind {
    fn script(self) -> Option<usize> {
        match self {
            Kind::Main(at) | Kind::AddOn(at) => Some(at),
            Kind::NoMain => None,
        }
    }

    fn is_add_on(self) -> bool {
        matches!(self, Kind::AddOn(_))
    }
}

struct Row {
    kind: Kind,
    is_on: bool,
    /// Its script runs here.
    is_open: bool,
}

/// What a press did to the rows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Steered {
    Nothing,
    /// The pad is on another row.
    Moved,
    /// Other scripts are chosen.
    Chosen,
}

/// The question's rows, and which are on.
#[derive(Default)]
pub struct Rows {
    rows: Vec<Row>,
    /// The row the pad is on.
    pub at: usize,
}

impl Rows {
    /// The rows of `offer`; an installed app may stay as it is.
    #[optimize(size)]
    pub fn of(offer: &Offer, is_installed: bool) -> Rows {
        let (first, scripts) = (offer.first(), &offer.scripts);
        let is_open = |at: usize| scripts[at].plan().is_some();
        let (add_ons, mains): (Vec<usize>, Vec<usize>) = (0..scripts.len()).partition(|at| scripts[*at].is_add_on());
        let may_stay = is_installed && !mains.is_empty() && !add_ons.is_empty();
        let main = |at| Row { kind: Kind::Main(at), is_on: at == first, is_open: is_open(at) };
        let stays = may_stay.then_some(Row { kind: Kind::NoMain, is_on: false, is_open: true });
        let add_on = |at| Row { kind: Kind::AddOn(at), is_on: false, is_open: is_open(at) };
        let rows: Vec<Row> = mains.into_iter().map(main).chain(stays).chain(add_ons.into_iter().map(add_on)).collect();
        let at = rows.iter().position(|row| row.is_on).unwrap_or(0);
        Rows { rows, at }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn has_add_ons(&self) -> bool {
        self.rows.iter().any(|row| row.kind.is_add_on())
    }

    /// The chosen scripts as they run: the app's own, then its add-ons.
    pub fn chosen(&self) -> impl Iterator<Item = usize> {
        self.rows.iter().filter(|row| row.is_on).filter_map(|row| row.kind.script())
    }

    /// Whether only add-ons are chosen from, or nothing yet.
    pub fn has_no_main(&self) -> bool {
        !self.rows.iter().any(|row| row.is_on && matches!(row.kind, Kind::Main(_)))
    }

    /// Whether the chosen rows can be installed together.
    pub fn is_complete(&self) -> bool {
        let has_mains = self.rows.iter().any(|row| !row.kind.is_add_on());
        let has_answer = self.rows.iter().any(|row| row.is_on && !row.kind.is_add_on());
        let mut chosen = self.rows.iter().filter(|row| row.is_on && row.kind != Kind::NoMain).peekable();
        chosen.peek().is_some() && chosen.all(|row| row.is_open) && (has_answer || !has_mains)
    }

    /// The refused script the pad is on, when the pad alone picks nothing.
    pub fn refused(&self) -> Option<usize> {
        self.rows.get(self.at).filter(|row| !row.is_open && !row.is_on).and_then(|row| row.kind.script())
    }

    /// Up and Down move; without add-ons they pick too.
    #[optimize(size)]
    pub fn steer(&mut self, keys: &Keys) -> Steered {
        let total = self.rows.len();
        if total == 0 {
            return Steered::Nothing;
        }
        let tapped = keys.row.filter(|row| *row < total);
        let at = tapped.unwrap_or((self.at as i32 + keys.up_down).rem_euclid(total as i32) as usize);
        let has_moved = std::mem::replace(&mut self.at, at) != at;
        let picks = if self.has_add_ons() { tapped.is_some() || keys.is_pressed(Key::A) } else { has_moved };
        match (picks && self.pick(at), has_moved) {
            (true, _) => Steered::Chosen,
            (false, true) => Steered::Moved,
            (false, false) => Steered::Nothing,
        }
    }

    /// Flips an add-on, or picks the row at `at` instead of its like.
    fn pick(&mut self, at: usize) -> bool {
        let is_mixed = self.has_add_ons();
        let Row { kind, is_on, is_open } = &mut self.rows[at];
        if is_mixed && !*is_open {
            return false;
        }
        if kind.is_add_on() {
            *is_on = !*is_on;
            return true;
        }
        let was_on = *is_on;
        for (own, row) in self.rows.iter_mut().enumerate().filter(|(_, row)| !row.kind.is_add_on()) {
            row.is_on = own == at;
        }
        !was_on
    }

    /// The rows as the question lists them.
    #[optimize(size)]
    pub fn choices(&self, scripts: &[Offered]) -> Vec<Choice> {
        let choice = |Row { kind, is_on, is_open }: &Row| {
            let script = kind.script().map(|at| &scripts[at].script);
            let name = script.map(|script| add_on(&script.name).unwrap_or(&script.name).to_string());
            let size = script.and_then(|script| script.size.clone()).unwrap_or_default();
            Choice {
                label: name.unwrap_or_else(|| language::string(Label::ValueAddOnsOnly)),
                value: if *is_open { size } else { language::string(Label::ValueNotOffered) },
                tone: Tone::Plain,
                is_on: *is_on,
                is_enabled: *is_open,
                key: (!kind.is_add_on()).then_some(PICK_KEY),
            }
        };
        self.rows.iter().map(choice).collect()
    }
}
