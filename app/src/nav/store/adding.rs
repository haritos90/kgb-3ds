//! Adding a store: its link, the question, or why not.

use server::failure::{Failure, Fault};
use server::install::link::Address;
use server::state::Reach;
use server::store::sources::called;
use server::store::sources::identity::{StoreId, address, shown};
use ui::Label;
use ui::model::{Command, Key, Line, Prompt, Tone};

use super::State;
use crate::app::App;
use crate::language;
use crate::nav::files::prompts;
use crate::nav::{Ask, link};

/// The questions before a store joins the others.
pub enum Adding {
    /// Scan a code, or type a link.
    From,
    /// Whether the store at this address joins.
    This(String),
    /// `name` is the store or the link that cannot.
    Refused { name: String, fault: Fault },
}

/// A refused link, named by its store if listed.
fn refused(app: &App, text: &str, fault: Fault) -> Adding {
    let listed = app.stores.list();
    let own = address(text).ok().map(|link| StoreId::of(&link)).filter(|_| fault.failure == Failure::StoreListed);
    let source = own.and_then(|id| listed.iter().find(|source| source.id == id));
    let name = source.map_or_else(|| shown(text.trim()), |source| called(&listed, source));
    Adding::Refused { name, fault }
}

/// A typed or scanned link: the question, or why not.
pub fn entry(app: &App, text: &str) -> Ask {
    Ask::AddStore(match app.stores.check(text) {
        Ok(link) => Adding::This(link),
        Err(fault) => refused(app, text, fault),
    })
}

/// The link's host, then its file, without its query.
fn parts(link: &str) -> Line {
    let host = Address::parse(link).map_or_default(|address| address.host);
    let place = shown(link);
    let file = place.trim_end_matches('/').rsplit_once('/').map_or("", |(_, file)| file);
    Line::link(host, file)
}

impl Adding {
    #[optimize(size)]
    pub fn prompt(&self) -> Prompt {
        let muted = |text: String| Line::alone(text, Tone::Muted);
        let asked = |title: Label, name: &str, lines, no: Label| Prompt {
            cancel: Command::new(Key::B, language::string(no)),
            ..prompts::base(language::text(title), name, lines)
        };
        match self {
            Adding::From => {
                let lines = vec![muted(language::string(Label::AddStoreAuthor))];
                let choices = vec![
                    link::button(link::SCAN, Label::ButtonScanCode, true),
                    link::button(link::TYPE, Label::ButtonTypeLink, true),
                ];
                Prompt { choices, ..asked(Label::PromptAddStore, "", lines, Label::ButtonCancel) }
            }
            Adding::This(link) => {
                let confirm = Some(Command::new(Key::A, language::string(Label::ButtonAdd)));
                Prompt { confirm, ..asked(Label::PromptAddThis, "", vec![parts(link)], Label::ButtonCancel) }
            }
            Adding::Refused { name, fault } => {
                let cause = Line::alone(language::cause(fault), Tone::Plain);
                // The other causes say by themselves what to do.
                let helps = matches!(fault.failure, Failure::LinkNotEncrypted | Failure::StoresFull);
                let advice = helps.then(|| muted(language::advice(fault.failure)));
                let lines = [cause].into_iter().chain(advice).collect();
                asked(Label::PromptCannotAdd, name, lines, Label::ButtonBack)
            }
        }
    }
}

impl State {
    /// Adds the store at `link` and opens its section.
    pub(in crate::nav) fn add(&mut self, app: &App, link: &str) -> Option<Ask> {
        match app.stores.add(link, Reach::Anywhere) {
            Ok(id) => {
                app.work_stores();
                self.open_added(id);
                None
            }
            Err(fault) => Some(Ask::AddStore(refused(app, link, fault))),
        }
    }
}
