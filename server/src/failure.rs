//! The failures users meet, from `failures.tsv`, and what carries them.

use std::{error, fmt, io};

use lang::{Label, Language, capitalized};

use crate::json::Object;

include!(concat!(env!("OUT_DIR"), "/failures.rs"));

/// The detail of an expired PIN where NAND's is asked.
pub(crate) const NAND_PIN_FIELD: &str = "nand_pin";

impl Failure {
    /// The row's key, by which clients tell failures apart.
    pub fn key(self) -> &'static str {
        KEYS[self as usize]
    }

    /// The failure `key` names, as `key` writes it.
    pub fn of_key(key: &str) -> Option<Failure> {
        Failure::ALL.into_iter().find(|failure| failure.key() == key)
    }

    /// The HTTP status it answers with.
    pub fn status(self) -> u16 {
        STATUSES[self as usize]
    }

    /// The translation that names the cause.
    pub fn message_label(self) -> Label {
        MESSAGES[self as usize]
    }

    /// The translation that names the way out.
    pub fn fix_label(self) -> Label {
        FIXES[self as usize]
    }

    pub fn message(self, language: Language) -> &'static str {
        language.text(self.message_label())
    }

    /// The way out as it reads mid-sentence.
    pub fn fix(self, language: Language) -> &'static str {
        language.text(self.fix_label())
    }

    /// An `io::Error` of `kind` that carries this failure.
    pub fn io(self, kind: io::ErrorKind) -> io::Error {
        io::Error::new(kind, self)
    }

    /// Like `io`, for data that does not parse.
    pub fn invalid(self) -> io::Error {
        self.io(io::ErrorKind::InvalidData)
    }

    /// Like `io`, with what was seen.
    pub fn io_with(self, kind: io::ErrorKind, detail: String) -> io::Error {
        io::Error::new(kind, Detailed { failure: self, detail })
    }

    /// Like `io`, with `error`'s kind and system code.
    pub fn io_from(self, error: &io::Error) -> io::Error {
        let code = error.raw_os_error().unwrap_or_default();
        self.io_with(error.kind(), code.to_string())
    }

    #[inline(never)]
    pub fn carried(error: &io::Error) -> Option<Failure> {
        let inner = error.get_ref()?;
        let detailed = || inner.downcast_ref::<Detailed>().map(|found| found.failure);
        inner.downcast_ref::<Failure>().copied().or_else(detailed)
    }

    /// The failure `error` carries, else its kind's.
    #[inline(never)]
    pub fn of_io(error: &io::Error) -> Failure {
        Failure::carried(error).unwrap_or_else(|| Failure::of_kind(error.kind()))
    }

    /// The failure an error of `kind` stands for.
    pub fn of_kind(kind: io::ErrorKind) -> Failure {
        match kind {
            io::ErrorKind::NotFound => Failure::NotFound,
            io::ErrorKind::AlreadyExists => Failure::Exists,
            io::ErrorKind::PermissionDenied => Failure::AccessDenied,
            io::ErrorKind::StorageFull => Failure::StorageFull,
            io::ErrorKind::FileTooLarge => Failure::TooLarge,
            io::ErrorKind::InvalidInput => Failure::InvalidRequest,
            // The file system's answer to an over-long name or path.
            io::ErrorKind::InvalidFilename => Failure::PathTooLong,
            io::ErrorKind::InvalidData => Failure::InvalidData,
            io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::NotConnected => Failure::ConnectionClosed,
            io::ErrorKind::ConnectionRefused | io::ErrorKind::HostUnreachable | io::ErrorKind::NetworkUnreachable => {
                Failure::ConnectFailed
            }
            _ => Failure::Failed,
        }
    }
}

/// Its key; a person reads `Fault::line` instead.
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

impl error::Error for Failure {}

/// A failure and the raw facts behind it.
#[derive(Debug)]
pub struct Detailed {
    pub failure: Failure,
    pub detail: String,
}

impl fmt::Display for Detailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl error::Error for Detailed {}

pub type Result<T> = std::result::Result<T, Fault>;

/// A failure and its detail, kept typed until shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub failure: Failure,
    /// What the system said besides.
    pub detail: Option<String>,
}

impl Fault {
    pub fn cancelled() -> Self {
        Failure::Cancelled.into()
    }

    pub fn paused() -> Self {
        Failure::Paused.into()
    }

    pub fn resume_mismatch() -> Self {
        Failure::ResumeMismatch.into()
    }

    pub fn closing() -> Self {
        Failure::Closing.into()
    }

    /// The failure `error` stands for, with its raw text.
    #[inline(never)]
    pub fn of_io(error: &io::Error) -> Self {
        let detail = match error.get_ref().and_then(|inner| inner.downcast_ref::<Detailed>()) {
            Some(detailed) => Some(detailed.detail.clone()),
            None => Failure::carried(error).is_none().then(|| error.to_string()),
        };
        Self { failure: Failure::of_io(error), detail }
    }

    /// The HTTP status it answers with.
    pub fn status(&self) -> u16 {
        self.failure.status()
    }

    /// True for the fault a cancel ends with.
    pub fn is_cancelled(&self) -> bool {
        self.failure == Failure::Cancelled
    }

    /// True for an upload that can resume.
    pub fn is_paused(&self) -> bool {
        self.failure == Failure::Paused
    }

    /// An error `status` from `who`, if known.
    pub fn answered(who: Option<&str>, status: u32) -> Self {
        let detail = who.map_or_else(|| status.to_string(), |who| format!("{status} {who}"));
        // A gone page is not retried.
        let failure = if matches!(status, 404 | 410) { Failure::SiteMissing } else { Failure::SiteAnswered };
        Self { failure, detail: Some(detail) }
    }

    /// Whether the detail holds who answered and the status.
    fn is_answered(&self) -> bool {
        matches!(self.failure, Failure::SiteAnswered | Failure::SiteMissing)
    }

    /// The cause mid-sentence; an answered error names who and status.
    pub fn cause(&self, language: Language) -> String {
        if !self.is_answered() {
            return self.failure.message(language).to_string();
        }
        let detail = self.detail.as_deref().unwrap_or_default();
        let (status, who) = detail.split_once(' ').unwrap_or((detail, ""));
        let who = if who.is_empty() { language.text(Label::SiteUnnamed) } else { who };
        language.fill(Label::ErrorSiteAnswered, &[who, status])
    }

    /// What the system said besides, unless the cause holds it.
    fn besides(&self) -> Option<&str> {
        self.detail.as_deref().filter(|_| !self.is_answered())
    }

    /// Whether it asks for the NAND PIN.
    pub(crate) fn asks_nand_pin(&self) -> bool {
        match self.failure {
            Failure::NandPinNeeded => true,
            Failure::PinExpired => self.detail.as_deref() == Some(NAND_PIN_FIELD),
            _ => false,
        }
    }

    /// The way out mid-sentence: no app password opens NAND.
    fn fix(&self, language: Language) -> &'static str {
        let failure = if self.asks_nand_pin() { Failure::NandPinNeeded } else { self.failure };
        failure.fix(language)
    }

    /// Cause, way out and detail, as a person reads it.
    pub fn line(&self, language: Language) -> String {
        let (cause, fix) = (self.cause(language), self.fix(language));
        capitalized(&match self.besides() {
            Some(detail) => language.fill(Label::FaultLineDetailed, &[&cause, fix, detail]),
            None => language.fill(Label::FaultLine, &[&cause, fix]),
        })
    }

    /// Cause and detail, as a log line keeps them.
    pub fn record(&self, language: Language) -> String {
        let cause = self.cause(language);
        self.besides()
            .map_or_else(|| cause.clone(), |detail| language.fill(Label::FaultRecordDetailed, &[&cause, detail]))
    }

    /// `obj` with the key, cause, way out and any detail.
    pub fn json(&self, obj: Object, language: Language) -> Object {
        let obj = obj.string("code", self.failure.key());
        let obj = obj.string("error", &capitalized(&self.cause(language)));
        let obj = obj.string("fix", &capitalized(self.fix(language)));
        match self.besides() {
            Some(detail) => obj.string("detail", detail),
            None => obj,
        }
    }
}

impl From<Failure> for Fault {
    fn from(failure: Failure) -> Self {
        Self { failure, detail: None }
    }
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::of_io(&error)
    }
}

impl From<&io::Error> for Fault {
    fn from(error: &io::Error) -> Self {
        Self::of_io(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_is_an_error_with_message_and_fix() {
        for failure in Failure::ALL {
            assert!(failure.status() >= 400, "{failure:?}");
            assert!(!failure.message(Language::DEFAULT).is_empty() && !failure.fix(Language::DEFAULT).is_empty());
        }
    }

    #[test]
    fn ways_out_read_mid_sentence_in_the_default_language() {
        let capital = Failure::ALL
            .iter()
            .map(|failure| failure.fix(Language::DEFAULT))
            .find(|fix| fix.starts_with(char::is_uppercase));
        assert_eq!(capital, None, "a way out starts with a capital; write it as mid-sentence");
        let named = Fault::from(Failure::NandPinNeeded).line(Language::DEFAULT);
        assert_eq!(named, "NAND PIN needed, enter the NAND PIN shown now");
    }

    #[test]
    fn an_expired_pin_names_the_way_into_its_own_realm() {
        let told = |detail: Option<&str>| {
            let fault = Fault { failure: Failure::PinExpired, detail: detail.map(str::to_string) };
            (fault.line(Language::DEFAULT), fault.json(Object::new(), Language::DEFAULT).end())
        };
        let (line, json) = told(None);
        assert_eq!(line, "PIN expired, enter the PIN shown now, or use the app password");
        assert!(json.contains("\"fix\":\"Enter the PIN shown now, or use the app password\""), "{json}");
        let (line, json) = told(Some(NAND_PIN_FIELD));
        assert!(line.starts_with("PIN expired, enter the NAND PIN shown now") && !line.contains("app"), "{line}");
        assert!(json.contains("\"fix\":\"Enter the NAND PIN shown now\"") && json.contains("pin_expired"), "{json}");
    }

    #[test]
    fn keys_are_the_table_names() {
        assert_eq!((Failure::NotFound.key(), Failure::StorageFull.key()), ("not_found", "storage_full"));
        assert_eq!(Failure::SdFull.io(io::ErrorKind::StorageFull).to_string(), "sd_full");
        let mut keys: Vec<_> = Failure::ALL.iter().map(|failure| failure.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), Failure::ALL.len());
    }

    #[test]
    fn every_error_and_fix_translation_is_used() {
        let used = |label: Label| {
            Failure::ALL.iter().any(|failure| failure.message_label() == label || failure.fix_label() == label)
        };
        for label in Label::ALL
            .iter()
            .filter(|candidate| candidate.key().starts_with("error_") || candidate.key().starts_with("fix_"))
        {
            assert!(used(*label), "{} is unused", label.key());
        }
    }

    #[test]
    fn io_errors_keep_their_failure_or_use_their_kind() {
        let carried = Failure::NandReadOnly.io(io::ErrorKind::PermissionDenied);
        assert_eq!(Failure::of_io(&carried), Failure::NandReadOnly);
        assert_eq!(Failure::of_io(&io::Error::from(io::ErrorKind::NotFound)), Failure::NotFound);
        assert_eq!(Failure::of_io(&io::Error::other("rc 1")), Failure::Failed);
        assert_eq!(Failure::of_kind(io::ErrorKind::BrokenPipe), Failure::ConnectionClosed);
        assert_eq!(Failure::of_kind(io::ErrorKind::ConnectionRefused), Failure::ConnectFailed);
        let too_long = Fault::from(io::Error::from(io::ErrorKind::InvalidFilename));
        assert_eq!((too_long.failure, too_long.status()), (Failure::PathTooLong, 400));
        let detailed = Failure::TooLarge.io_with(io::ErrorKind::InvalidData, "at 0x8".into());
        assert_eq!((Failure::of_io(&detailed), detailed.to_string().as_str()), (Failure::TooLarge, "at 0x8"));
    }

    #[test]
    fn a_line_names_cause_way_out_and_raw_detail() {
        let raw = Fault::from(io::Error::new(io::ErrorKind::NotFound, "error C8804478 (fs)"));
        assert_eq!(
            (raw.status(), raw.line(Language::DEFAULT)),
            (404, "Not found, check the path (error C8804478 (fs))".into())
        );
        let known = Fault::from(Failure::Exists.io(io::ErrorKind::AlreadyExists));
        assert_eq!(
            (known.status(), known.line(Language::DEFAULT)),
            (409, "Exists already, choose another name".into())
        );
        let detailed = Fault::from(Failure::TooLarge.io_with(io::ErrorKind::InvalidData, "at 0x8".into()));
        assert_eq!(detailed, Fault { failure: Failure::TooLarge, detail: Some("at 0x8".into()) });
    }

    #[test]
    fn json_names_the_failure_by_its_key() {
        let raw = Fault::from(io::Error::new(io::ErrorKind::NotFound, "rc 1"));
        let body = raw.json(Object::new(), Language::DEFAULT).end();
        assert_eq!(
            body,
            "{\"code\":\"not_found\",\"error\":\"Not found\",\"fix\":\"Check the path\",\"detail\":\"rc 1\"}"
        );
        let known = Fault::from(Failure::StorageFull).json(Object::new(), Language::DEFAULT).end();
        assert!(known.starts_with("{\"code\":\"storage_full\",") && !known.contains("detail"), "{known}");
    }
}
