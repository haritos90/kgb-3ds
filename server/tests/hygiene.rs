//! No private detail reaches the public repository.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;

use std::collections::HashMap;
use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;

use source::{Source, root, tracked};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Rule {
    HomePath,
    Email,
    PrivateAddress,
    Conversation,
    LedgerId,
    Role,
    Secret,
}

/// Words that betray a private conversation.
const PHRASES: [&str; 2] = ["as discussed", "per our"];
/// Prefixes of private ledger ids, each followed by a number.
const LEDGER_PREFIXES: [&str; 3] = ["task", "decision", "doc"];
/// Folders whose next part names a person.
const HOME_ROOTS: [&str; 2] = ["/Users/", "/home/"];
/// Mail domains and the mailbox that name no person.
const MAIL_DOMAINS: [&str; 4] = ["example.com", "example.org", "example.invalid", "users.noreply.github.com"];
const MAIL_MAILBOX: &str = "noreply";
/// The one private network samples may name.
const SAMPLE_NETWORK: [u8; 3] = [192, 168, 1];
/// The longest group of digits in an octet.
const OCTET_DIGITS: usize = 3;
/// Words naming a person by role, in names too.
const ROLES: [&str; 19] = [
    "owner",
    "wife",
    "husband",
    "girlfriend",
    "boyfriend",
    "mother",
    "father",
    "mum",
    "mom",
    "dad",
    "son",
    "daughter",
    "brother",
    "sister",
    "colleague",
    "maintainer",
    "reviewer",
    "tester",
    "customer",
];
/// A private key's first line: the kind stands between these.
const KEY_HEADER: [&str; 2] = ["-----BEGIN ", "PRIVATE KEY"];
/// What the access tokens of common services start with.
const TOKEN_PREFIXES: [&str; 14] = [
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "npm_",
    "hf_",
    "sk-",
    "AKIA",
    "AIza",
];
/// Fewer letters after such a start make no token.
const MIN_TOKEN_REST: usize = 16;
/// Names a games table file to check names against.
const GAMES_TABLE: &str = "KGB_GAMES_TABLE";
/// Shorter names, or ones without small letters, read as words.
const MIN_GAME_NAME: usize = 6;
/// Test data besides `tests` folders and test modules.
const TEST_DATA: [&str; 2] = ["tools/test_", "tools/fixtures/"];

/// Where a rule does not apply: path prefix, rule, why.
const ALLOWED: &[(&str, Rule, &str)] = &[
    ("tools/credits/newlib.txt", Rule::Email, "third-party copyright lines, quoted as published"),
    ("server/tests/hygiene.rs", Rule::Conversation, "this test names the phrases it bans"),
    ("server/tests/hygiene.rs", Rule::Role, "this test names the roles it bans"),
    ("LICENSE", Rule::Role, "the licence's own text"),
    ("vendor/embedded-tls/LICENSE", Rule::Role, "the licence's own text"),
    ("vendor/lzma-rust2/LICENSE", Rule::Role, "the licence's own text"),
    ("vendor/p384/LICENSE-APACHE", Rule::Role, "the licence's own text"),
    ("vendor/p384/Cargo.toml", Rule::Email, "the crate's authors, as published"),
    ("vendor/pthread-3ds/LICENSE-APACHE", Rule::Role, "the licence's own text"),
    ("vendor/pthread-3ds/Cargo.toml", Rule::Email, "the crate's authors, as published"),
    ("vendor/rar-codec/LICENSE-APACHE", Rule::Role, "the licence's own text"),
    ("vendor/rar-codec/NOTICE", Rule::Email, "third-party notices, quoted as published"),
    ("vendor/rar-codec/Cargo.toml", Rule::Email, "the crate's authors, as published"),
    ("vendor/sevenz-rust2/LICENSE", Rule::Role, "the licence's own text"),
    ("tools/credits/", Rule::Role, "licences and notices that name rights holders"),
    ("tools/call_sites.py", Rule::Role, "a function of the standard library"),
];

fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn is_allowed(path: &str, rule: Rule) -> bool {
    ALLOWED.iter().any(|(prefix, allowed, _)| *allowed == rule && path.starts_with(prefix))
}

fn names_a_home(line: &str) -> bool {
    let after = |root: &str| line.match_indices(root).any(|(at, _)| line[at + root.len()..].starts_with(is_word_char));
    HOME_ROOTS.iter().any(|root| after(root)) || line.contains("C:\\Users\\")
}

/// The IPv4 addresses `line` spells.
fn addresses(line: &str) -> impl Iterator<Item = Ipv4Addr> + '_ {
    let runs = line.split(|character: char| !(character.is_ascii_digit() || character == '.'));
    runs.filter_map(|run| {
        let groups = run.trim_matches('.').split('.');
        let octets: Vec<u8> =
            groups.map(|group| group.parse().ok().filter(|_| group.len() <= OCTET_DIGITS)).collect::<Option<_>>()?;
        <[u8; 4]>::try_from(octets).ok().map(Ipv4Addr::from)
    })
}

/// Whether `line` holds a private address beyond the sample network.
fn names_a_private_address(line: &str) -> bool {
    addresses(line).any(|address| address.is_private() && address.octets()[..3] != SAMPLE_NETWORK)
}

fn is_private_mail(word: &str) -> bool {
    let word = word.trim_matches(|character: char| {
        !(is_word_char(character) || character == '@' || character == '.' || character == '-')
    });
    let Some((local, domain)) = word.split_once('@') else { return false };
    let domain = domain.trim_end_matches('.').to_lowercase();
    let is_name = |text: &str, extra: &[char]| {
        text.chars().all(|character| is_word_char(character) || extra.contains(&character))
    };
    let is_mail = !local.is_empty()
        && is_name(local, &['.', '+', '%', '-'])
        && domain.contains('.')
        && is_name(&domain, &['.', '-']);
    is_mail
        && local != MAIL_MAILBOX
        && !MAIL_DOMAINS.iter().any(|known| domain == *known || domain.ends_with(&format!(".{known}")))
}

fn names_a_ledger_id(line: &str) -> bool {
    let lower = line.to_lowercase();
    LEDGER_PREFIXES.iter().any(|prefix| {
        let key = format!("{prefix}-");
        lower.match_indices(&key).any(|(at, _)| {
            let before = lower[..at].chars().next_back();
            let digit = lower[at + key.len()..].starts_with(|character: char| character.is_ascii_digit());
            digit && !before.is_some_and(char::is_alphanumeric)
        })
    })
}

/// A name's parts: words split at `_` and at capitals.
fn name_parts(word: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for piece in word.split('_') {
        let characters: Vec<char> = piece.chars().collect();
        let mut part = String::new();
        for (at, character) in characters.iter().enumerate() {
            let before = at.checked_sub(1).map(|before| characters[before]);
            let is_next_small = characters.get(at + 1).is_some_and(|next| next.is_lowercase());
            let after_small = before.is_some_and(char::is_lowercase);
            let ends_capitals = before.is_some_and(char::is_uppercase) && is_next_small;
            if character.is_uppercase() && (after_small || ends_capitals) && !part.is_empty() {
                parts.push(std::mem::take(&mut part).to_lowercase());
            }
            part.push(*character);
        }
        parts.extend((!part.is_empty()).then(|| part.to_lowercase()));
    }
    parts
}

/// Whether `line` holds a role, alone or within a name.
fn names_a_role(line: &str) -> bool {
    let words = line.split(|character: char| !is_word_char(character));
    let names = words.filter(|word| !word.is_empty() && !word.contains(|character: char| character.is_ascii_digit()));
    let is_role =
        |part: &String| [part.as_str(), part.strip_suffix('s').unwrap_or(part)].iter().any(|word| ROLES.contains(word));
    names.flat_map(name_parts).any(|part| is_role(&part))
}

fn opens_a_private_key(line: &str) -> bool {
    let [start, end] = KEY_HEADER;
    let is_kind = |kind: &str| kind.chars().all(|letter| letter.is_ascii_uppercase() || letter == ' ');
    line.split(start).skip(1).filter_map(|rest| rest.split_once(end)).any(|(kind, _)| is_kind(kind))
}

/// Whether `line` holds a private key or an access token.
fn holds_a_secret(line: &str) -> bool {
    let is_token_char = |character: char| character.is_ascii_alphanumeric() || character == '_' || character == '-';
    let is_token = |word: &str| {
        let rests = TOKEN_PREFIXES.iter().filter_map(|prefix| word.strip_prefix(prefix));
        rests.map(str::len).any(|length| length >= MIN_TOKEN_REST)
    };
    opens_a_private_key(line) || line.split(|letter| !is_token_char(letter)).any(is_token)
}

/// The rules a line breaks.
fn broken(line: &str) -> Vec<Rule> {
    let lower = line.to_lowercase();
    let checks = [
        (Rule::HomePath, names_a_home(line)),
        (Rule::Email, line.split_whitespace().any(is_private_mail)),
        (Rule::PrivateAddress, names_a_private_address(line)),
        (Rule::Conversation, PHRASES.iter().any(|phrase| lower.contains(phrase))),
        (Rule::LedgerId, names_a_ledger_id(line)),
        (Rule::Role, names_a_role(line)),
        (Rule::Secret, holds_a_secret(line)),
    ];
    checks.into_iter().filter(|(_, hit)| *hit).map(|(rule, _)| rule).collect()
}

fn faults(path: &str, text: &str) -> Vec<String> {
    let lines = text.lines().enumerate();
    let found = lines.flat_map(|(at, line)| broken(line).into_iter().map(move |rule| (at, line, rule)));
    found
        .filter(|(_, _, rule)| !is_allowed(path, *rule))
        .map(|(at, line, rule)| format!("{path}:{}: {rule:?}: {}", at + 1, line.trim()))
        .collect()
}

#[test]
fn tracked_files_hold_no_private_detail() {
    let root = root();
    let found: Vec<String> = tracked()
        .iter()
        .filter_map(|path| Some((path, fs::read_to_string(root.join(path)).ok()?)))
        .flat_map(|(path, text)| faults(path, &text))
        .collect();
    assert!(found.is_empty(), "private detail in tracked files:\n{}", found.join("\n"));
}

#[test]
fn file_names_name_no_role() {
    let found: Vec<String> = tracked().into_iter().filter(|path| names_a_role(path)).collect();
    assert!(found.is_empty(), "file names that name a role: {found:#?}");
}

/// Catalogued names that are not plain words, by first word.
fn game_names(table: &str) -> HashMap<&str, Vec<&str>> {
    let mut names: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut lines = table.lines();
    let column = lines.next().and_then(|header| header.split('\t').position(|name| name == "name")).unwrap();
    let rows = lines.filter_map(|row| row.split('\t').nth(column));
    let is_name = |name: &&str| {
        name.chars().count() >= MIN_GAME_NAME && name.contains(|letter: char| letter.is_ascii_lowercase())
    };
    for name in rows.filter(is_name) {
        let first = name.split(|character: char| !character.is_alphanumeric()).next().unwrap_or_default();
        if !first.is_empty() {
            names.entry(first).or_default().push(name);
        }
    }
    names.values_mut().for_each(|same| {
        same.sort_unstable();
        same.dedup();
    });
    names
}

/// Test data: a whole test file, else its test modules.
fn test_data(path: &str, text: String) -> Option<String> {
    let source = Source { path: path.to_string(), text };
    if source.is_test() || TEST_DATA.iter().any(|place| path.starts_with(place)) {
        return Some(source.text);
    }
    let tests = &source.text[source.shipped().len()..];
    let is_rust = Path::new(path).extension().is_some_and(|extension| extension == "rs");
    (is_rust && !tests.is_empty()).then(|| tests.to_string())
}

/// The catalogued names `text` spells, whole, with their lines.
fn borrowed<'a>(text: &str, names: &HashMap<&str, Vec<&'a str>>) -> Vec<(usize, &'a str)> {
    let is_letter = |at: usize| text[at..].starts_with(char::is_alphanumeric);
    let starts = text
        .char_indices()
        .filter(|(at, character)| character.is_alphanumeric() && !text[..*at].ends_with(char::is_alphanumeric));
    let mut found = Vec::new();
    for (at, _) in starts {
        let word = text[at..].split(|character: char| !character.is_alphanumeric()).next().unwrap_or_default();
        let whole = |name: &&&str| {
            text[at..].starts_with(**name) && (at + name.len() == text.len() || !is_letter(at + name.len()))
        };
        let line = || text[..at].matches('\n').count() + 1;
        found.extend(names.get(word).into_iter().flatten().filter(whole).map(|name| (line(), *name)));
    }
    found
}

#[test]
fn test_data_borrows_no_catalogued_game_name() {
    let sample = "a [\"Sample Quest\", \"Lone Patch\"] here";
    let crafted = HashMap::from([("Sample", vec!["Sample Quest", "Sample"]), ("Lone", vec!["Lone Patches"])]);
    assert_eq!(borrowed(sample, &crafted), [(1, "Sample Quest"), (1, "Sample")]);
    assert_eq!(game_names("title\tname\tpublisher\n1\tSample Quest\tOwlfeather\n")["Sample"], ["Sample Quest"]);
    // Without the published table, the matcher alone is tested.
    let Some(path) = std::env::var_os(GAMES_TABLE) else {
        assert!(std::env::var_os("CI").is_none(), "set {GAMES_TABLE} to the path of a games table file");
        return;
    };
    let (root, table) = (root(), fs::read_to_string(path).unwrap());
    let names = game_names(&table);
    let found: Vec<String> = tracked()
        .iter()
        .filter_map(|path| Some((path, test_data(path, fs::read_to_string(root.join(path)).ok()?)?)))
        .flat_map(|(path, text)| {
            borrowed(&text, &names).into_iter().map(move |(line, name)| format!("{path}:{line}: {name}"))
        })
        .collect();
    assert!(found.is_empty(), "test data naming catalogued games; invent a name: {found:#?}");
}

/// A line built from parts, clear of the rules.
fn join(parts: &[&str]) -> String {
    parts.concat()
}

/// An address from its octets, so this file spells none.
fn dotted(octets: [u8; 4]) -> String {
    octets.map(|octet| octet.to_string()).join(".")
}

#[test]
fn each_rule_catches_its_kind_of_line() {
    let cases = [
        (join(&["cd ", "/Users/", "pat/code"]), Rule::HomePath),
        (join(&["cd ", "/home/", "pat/code"]), Rule::HomePath),
        (join(&["C:", "\\Users\\", "pat"]), Rule::HomePath),
        (join(&["mail pat", "@", "mail.test"]), Rule::Email),
        (format!("host {}", dotted([192, 168, 2, 20])), Rule::PrivateAddress),
        (join(&["asked ", "the ", "owner", " first"]), Rule::Role),
        (join(&["As ", "discussed", " before"]), Rule::Conversation),
        (join(&["see ", "per ", "our", " call"]), Rule::Conversation),
        (join(&["fixes ", "task", "-12"]), Rule::LedgerId),
        (join(&["per ", "Decision", "-7"]), Rule::LedgerId),
        (join(&["in ", "doc", "-3", " now"]), Rule::LedgerId),
        (join(&["fn ", "owner", "s_card()"]), Rule::Role),
        (join(&["let ", "dad", "Pick = 1;"]), Rule::Role),
        (join(&["the ", "MAINTAINER", "_NOTE"]), Rule::Role),
        (join(&["-----BEGIN ", "PRIVATE KEY-----"]), Rule::Secret),
        (join(&["key = \"-----BEGIN ENCRYPTED ", "PRIVATE KEY-----\\n"]), Rule::Secret),
        (format!("token: {}{}", "ghp_", "a1B2".repeat(9)), Rule::Secret),
        (format!("https://x:{}{}@host", "github_pat_", "a1B2_".repeat(9)), Rule::Secret),
        (format!("\"{}{}\"", "AKIA", "A1B2".repeat(4)), Rule::Secret),
    ];
    for (line, rule) in cases {
        assert_eq!(broken(&line), [rule], "{line}");
    }
}

#[test]
fn a_private_address_must_be_in_the_sample_network() {
    let caught = [
        [192, 168, 2, 20],
        [192, 168, 0, 1],
        [192, 168, 255, 255],
        [10, 0, 0, 0],
        [10, 255, 255, 255],
        [172, 16, 0, 1],
        [172, 31, 255, 254],
    ];
    for octets in caught {
        let address = dotted(octets);
        for line in [format!("host {address} up"), format!("http://{address}:8080/x"), format!("({address}/24)")] {
            assert_eq!(broken(&line), [Rule::PrivateAddress], "{line}");
        }
    }
    let passed = [
        [192, 168, 1, 0],
        [192, 168, 1, 255],
        [127, 0, 0, 1],
        [0, 0, 0, 0],
        [255, 255, 255, 254],
        [172, 15, 255, 255],
        [172, 32, 0, 1],
        [11, 0, 0, 1],
        [192, 169, 0, 1],
        [8, 8, 8, 8],
    ];
    for octets in passed {
        let line = format!("host {} up", dotted(octets));
        assert_eq!(broken(&line), [], "{line}");
    }
    let not_addresses = [format!("version {}.7", dotted([10, 0, 0, 1])), "10.0.0".into(), "10.0.0.256".into()];
    for line in not_addresses {
        assert_eq!(broken(&line), [], "{line}");
    }
}

#[test]
fn neutral_lines_pass() {
    let user = join(&["user", "@", "example.com"]);
    let bot = join(&["noreply", "@", "anthropic.test"]);
    let github = join(&["1+pat", "@", "users.noreply.github.com"]);
    let lines = [
        user.as_str(),
        bot.as_str(),
        github.as_str(),
        "a path like /home or /Users alone",
        "192.168.1.20 and 192.0.2.7",
        "a subtask-list and a doc comment, doc-comment",
        "the copyright holder",
        "let reason = json(person, ownership, 0x005DAD, soundtrack);",
        "-----BEGIN PUBLIC KEY-----",
        "a private key, ghp_ and a task-list-of-many-long-words",
    ];
    for line in lines {
        assert_eq!(broken(line), [], "{line}");
    }
}

#[test]
fn an_allowed_place_skips_only_its_rule() {
    let line = join(&["pat", "@", "mail.test and ", "/Users/", "pat/x"]);
    assert_eq!(faults("tools/credits/newlib.txt", &line).len(), 1);
    assert_eq!(faults("src/a.rs", &line).len(), 2);
}
