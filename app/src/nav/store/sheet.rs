//! The Store's questions: before a run or removal, and during.

mod asked;
mod every;
mod forget;
mod remove;
mod rows;
mod run;

use server::failure::Fault;
use server::store::note::Origin;
use server::store::sources::identity::StoreId;
use ui::Label;
use ui::lang::capitalized;
use ui::model::{CONFIRM_KEY, Command, FactGroup, Hint, Key, Line, Pair, Prompt, Tone, Top};

pub use self::asked::Asked;
pub use self::every::Every;
pub use self::forget::Forget;
pub use self::remove::Remove;
use self::rows::Steered;
use self::run::LEAVE_KEY;
pub use self::run::Run;
use super::details::Details;
use super::orders::{Leaves, Offer, Placing, Ready, Wanted};
use super::work::Work;
use crate::app::App;
use crate::language;
use crate::nav::Keys;
use crate::nav::fact_page::{fact, group};
use crate::nav::files::prompts;

/// What a sheet waits for a worker to read.
#[derive(Clone)]
pub enum Need {
    Offer(Box<Wanted>),
    Every(Vec<Wanted>),
    Leaves(Box<Wanted>),
}

/// What a worker read for a sheet.
pub enum Found {
    Offer(Result<Offer, Fault>),
    Every(Vec<Ready>),
    Leaves(Result<Leaves, Fault>),
}

/// What a sheet read, or why it could not.
#[derive(Default)]
enum Reading<T> {
    #[default]
    Waiting,
    Failed(Fault),
    Read(T),
}

impl<T> Reading<T> {
    fn of(found: Result<T, Fault>) -> Reading<T> {
        found.map_or_else(Reading::Failed, Reading::Read)
    }
}

/// What confirming or leaving a sheet does.
pub enum Outcome {
    /// It stays open.
    Stay,
    /// It stays, and now asks about another script.
    Moved,
    /// It stays, and tries its apps again as listed now.
    Again,
    Closed,
    /// It closes, as the answers leave nothing to do.
    Nothing,
    Install(Vec<Placing>),
    Remove(Box<Leaves>),
    /// Takes this added store off.
    Forget(StoreId),
}

/// The question a sheet asks.
pub enum Kind {
    Run(Run),
    Every(Every),
    Remove(Remove),
    Forget(Forget),
    Asked(Asked),
}

/// An open question, its facts on the top screen.
pub struct Sheet {
    /// Tells its reading from an earlier sheet's.
    pub number: u32,
    kind: Kind,
    page: Details,
    /// The page's facts are to be written again.
    is_moved: bool,
    /// Its apps wait to be looked up again.
    is_behind: bool,
}

/// Facts headed by the store `name`; empty means Homebrew.
pub(super) fn of_store(name: &str, facts: Vec<Pair>) -> FactGroup {
    let own = group(Label::GroupHomebrew, facts);
    if name.is_empty() { own } else { FactGroup { heading: name.into(), ..own } }
}

/// A fault's cause, then the way out.
fn failed(fault: &Fault) -> Vec<Line> {
    let advice = capitalized(fault.failure.fix(language::current()));
    vec![Line::alone(capitalized(&language::cause(fault)), Tone::Bad), Line::alone(advice, Tone::Muted)]
}

/// Why something is not offered, for the page.
fn refusal(fault: &Fault) -> FactGroup {
    let advice = capitalized(fault.failure.fix(language::current()));
    let cause = fact(Label::FactCause, capitalized(&fault.record(language::current())));
    group(Label::GroupNotOffered, vec![cause, fact(Label::FactAdvice, advice)])
}

/// How many of `count` come after the first `shown`.
fn more(count: usize, shown: usize) -> Option<String> {
    let rest = count.saturating_sub(shown);
    (rest > 0).then(|| language::fill(Label::ValueAndMore, &[&language::count(rest as u64)]))
}

/// A sheet while its reading lasts, or after it failed.
#[optimize(size)]
fn unread<T>(asked: Prompt, reading: &Reading<T>) -> Prompt {
    match reading {
        Reading::Failed(fault) => {
            let again = Some(Command::new(CONFIRM_KEY, language::string(Label::ButtonTryAgain)));
            Prompt { lines: failed(fault), confirm: again, ..asked }
        }
        _ => Prompt { lines: vec![Line::new(language::string(Label::EmptyLoading), Tone::Muted)], ..asked },
    }
}

/// An empty question, which B leaves by `cancel`.
fn asking(title: &str, name: &str, cancel: Label) -> Prompt {
    let cancel = Command::new(Key::B, language::string(cancel));
    Prompt { cancel, ..prompts::base(title, name, Vec::new()) }
}

fn confirm(label: Label) -> Command {
    Command::new(CONFIRM_KEY, language::string(label))
}

impl Sheet {
    pub fn new(number: u32, kind: Kind) -> Box<Sheet> {
        Box::new(Sheet { number, kind, page: Details::default(), is_moved: true, is_behind: false })
    }

    #[optimize(size)]
    pub fn prompt(&self) -> Prompt {
        match &self.kind {
            Kind::Run(run) => run.prompt(),
            Kind::Every(every) => every.prompt(),
            Kind::Remove(remove) => remove.prompt(),
            Kind::Forget(forget) => forget.prompt(),
            Kind::Asked(asked) => asked.prompt(),
        }
    }

    #[optimize(size)]
    fn groups(&self) -> Vec<FactGroup> {
        match &self.kind {
            Kind::Run(run) => run.groups(),
            Kind::Every(every) => every.groups(),
            Kind::Remove(remove) => remove.groups(),
            Kind::Forget(forget) => forget.groups(),
            Kind::Asked(asked) => asked.groups(),
        }
    }

    /// A sheet that still loads.
    #[cfg(test)]
    pub fn for_hint_test() -> Box<Sheet> {
        Sheet::new(0, Kind::Every(Every::new(Vec::new())))
    }

    /// Whether only the console may answer: others' files may change.
    #[optimize(size)]
    pub fn is_for_console(&self) -> bool {
        match &self.kind {
            Kind::Run(run) => run.is_for_console(),
            Kind::Every(every) => every.is_for_console(),
            Kind::Remove(_) | Kind::Forget(_) => true,
            Kind::Asked(asked) => asked.is_for_console(),
        }
    }

    /// Whether B says a No that no page may.
    pub fn asks_console(&self) -> bool {
        match &self.kind {
            Kind::Asked(asked) => asked.is_for_console(),
            Kind::Run(run) => run.is_asking() && run.is_for_console(),
            _ => false,
        }
    }

    /// The row the pad is on.
    pub fn row(&self) -> usize {
        if let Kind::Run(run) = &self.kind { run.row() } else { 0 }
    }

    /// What it still waits for.
    #[optimize(size)]
    pub fn need(&self) -> Option<Need> {
        match &self.kind {
            _ if self.is_behind => None,
            Kind::Run(run) => run.need(),
            Kind::Every(every) => every.need(),
            Kind::Remove(remove) => remove.need(),
            Kind::Forget(_) | Kind::Asked(_) => None,
        }
    }

    /// Takes what a worker `found` for it.
    #[optimize(size)]
    pub fn show(&mut self, found: Found) {
        match (&mut self.kind, found) {
            (Kind::Run(run), Found::Offer(offer)) => run.show(offer),
            (Kind::Every(every), Found::Every(ready)) => every.show(ready),
            (Kind::Remove(remove), Found::Leaves(leaves)) => remove.show(leaves),
            _ => {}
        }
        self.is_moved = true;
    }

    /// Whether it waits for the list before it reads again.
    pub fn is_behind(&self) -> bool {
        self.is_behind
    }

    /// Takes its apps as `listed` finds them; false without any.
    pub fn relist(&mut self, listed: impl Fn(&Wanted) -> Option<Wanted>) -> bool {
        (self.is_behind, self.is_moved) = (false, true);
        match &mut self.kind {
            Kind::Run(run) => run.relist(listed),
            Kind::Every(every) => every.relist(listed),
            Kind::Remove(_) | Kind::Forget(_) | Kind::Asked(_) => true,
        }
    }

    /// Follows the runs; false once its own store is gone.
    pub fn follow(&mut self, app: &App, work: &Work) -> bool {
        let sources = app.stores.list();
        let is_listed =
            |origin: &Origin| origin.is_signed() || sources.iter().any(|source| source.id.origin() == *origin);
        match &mut self.kind {
            Kind::Run(run) => is_listed(run.origin()),
            Kind::Every(every) => every.origin().is_none_or(is_listed),
            Kind::Forget(forget) => {
                self.is_moved |= forget.follow(app, work);
                sources.iter().any(|source| forget.is_of(source.id))
            }
            // What was placed can go without its store.
            Kind::Remove(_) | Kind::Asked(_) => true,
        }
    }

    /// Whether the run it asks for no longer waits.
    pub fn is_over(&self) -> bool {
        matches!(&self.kind, Kind::Asked(asked) if asked.is_over())
    }

    /// Whether B says No, and another key leaves.
    fn is_asking(&self) -> bool {
        matches!(&self.kind, Kind::Run(run) if run.is_asking())
    }

    /// The pad picks or scrolls; Y and B answer.
    #[optimize(size)]
    pub fn input(&mut self, keys: &Keys, is_guarded: bool) -> Outcome {
        let has_rows = matches!(&self.kind, Kind::Run(run) if run.has_rows());
        if has_rows {
            self.page.turn(keys);
        } else {
            self.page.input(keys);
        }
        if keys.is_pressed(CONFIRM_KEY) && !is_guarded {
            return self.confirmed();
        }
        if keys.is_pressed(Key::B) {
            return self.left(is_guarded);
        }
        if keys.is_pressed(LEAVE_KEY) && self.is_asking() {
            return Outcome::Closed;
        }
        let Kind::Run(run) = &mut self.kind else { return Outcome::Stay };
        let steered = run.steer(keys);
        self.is_moved |= steered != Steered::Nothing;
        if steered != Steered::Chosen {
            return Outcome::Stay;
        }
        self.page.open();
        Outcome::Moved
    }

    #[optimize(size)]
    fn confirmed(&mut self) -> Outcome {
        self.is_moved = true;
        let outcome = match &mut self.kind {
            Kind::Run(run) => run.confirmed(),
            Kind::Every(every) => every.confirmed(),
            Kind::Remove(remove) => remove.confirmed(),
            Kind::Forget(forget) => forget.confirmed(),
            Kind::Asked(asked) => asked.answer(true),
        };
        self.is_behind = matches!(outcome, Outcome::Again);
        self.page.open();
        outcome
    }

    /// B answers a question No, unless it was held.
    fn left(&mut self, is_guarded: bool) -> Outcome {
        match &mut self.kind {
            Kind::Asked(_) if is_guarded => Outcome::Stay,
            Kind::Asked(asked) => asked.answer(false),
            Kind::Run(run) if run.is_asking() && is_guarded => Outcome::Stay,
            Kind::Run(run) if run.is_asking() => {
                self.is_moved = true;
                self.page.open();
                run.answer(false)
            }
            _ => Outcome::Closed,
        }
    }

    /// Writes the page's facts again once they moved.
    pub fn fit(&mut self) {
        if std::mem::take(&mut self.is_moved) {
            self.page.fit(self.groups());
        }
    }

    pub fn top(&self) -> Top {
        self.page.top()
    }

    /// The keys that scroll a page past the screen.
    pub fn scroll_hint(&self) -> Option<Hint> {
        let label = language::text(Label::ControlScroll);
        self.page.is_long().then(|| Hint::fixed(&[Key::Left, Key::Right], label))
    }
}
