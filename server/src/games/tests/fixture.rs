//! A made-up games table: invented names in several scripts.

use std::fmt::Write as _;

/// Rows of the generated table.
pub const ROWS: usize = 360;
/// The header without the last column, the product code's.
pub const PLAIN_HEADER: &str =
    "title\tkind\tupdate\tdlc\treleased\tgenres\tfeatures\tlanguages\tplatform\tname\tpublisher";
pub const HEADER: &str =
    "title\tkind\tupdate\tdlc\treleased\tgenres\tfeatures\tlanguages\tplatform\tname\tpublisher\tproduct";

const FIRST: [&str; 8] = ["Zorbel", "Quintaro", "Mivvik", "Plodra", "Vespin", "Granolt", "Ebbrix", "Tolvane"];
const SECOND: [&str; 6] = ["Fennick", "Ruvalo", "Skerra", "Doumet", "Pallix", "Wendro"];
const ACCENTED: [&str; 4] = ["Straßvink", "Écrelune", "Brûmolt", "Ñavarel"];
const OTHER: [&str; 8] = [
    "ほしのかけら",
    "ヨルノミチ",
    "Тихая звезда",
    "ЛЕСНОЙ ДОМ",
    "별빛 정원",
    "바다 마을",
    "Σοφία λίμνη",
    "ΠΕΤΡΙΝΟ ΦΩΣ",
];
const PUBLISHERS: [&str; 7] =
    ["Brindle Works", "Owlfeather", "kettle & pike", "ミズキ堂", "Northcape Ltd", "Вереск", ""];
const GENRES: [&str; 8] = ["action", "puzzle", "rpg", "adventure", "simulation", "sports", "racing", "music"];
const GAME_PLATFORMS: [&str; 4] = ["card_download", "download", "card", ""];
const OLD_PLATFORMS: [&str; 4] = ["nes", "game_boy", "snes", "game_gear"];
const REGIONS: [u8; 4] = *b"EJPV";

/// Names as lists order them, marks leading some; two alike.
pub const MARKED: [&str; 16] = [
    "***",
    "...7 Skerra",
    "80 Vespin",
    "(Doumet A) Fennick",
    "Doumet Isle",
    "Ebbrix",
    "Écrelune",
    "“Edge” Wendro",
    "¿Mivvik?",
    "\"Plodra\" Nights",
    "(Quintaro",
    "Quintaro",
    "Zorbel",
    "Zorbel",
    "★★",
    "【ヨル】ノミチ",
];

/// Row `n` of `marked_table`.
pub fn marked_id(n: usize) -> u64 {
    0x0004_0000_0020_0000 | (n as u64) << 8
}

/// A table of `MARKED`, the last name first.
pub fn marked_table() -> String {
    let row = |(n, name)| format!("{:016X}\tgame\t\t\t\t\t\t\t\t{name}\t\n", marked_id(n));
    let rows: String = MARKED.iter().rev().enumerate().map(row).collect();
    format!("{PLAIN_HEADER}\n{rows}")
}

/// What row `n` is sold as.
pub fn kind(n: usize) -> &'static str {
    match n % 10 {
        0..=4 => "game",
        5 | 6 => "dsiware",
        7 => "demo",
        8 => "virtual_console",
        _ if n % 30 == 9 => "addon",
        _ => "game",
    }
}

pub fn id(n: usize) -> u64 {
    let low = 0x0010_0000 | (n as u64) << 8;
    match kind(n) {
        "dsiware" => {
            let letter = |value: usize| u64::from(b'A' + (value % 26) as u8);
            let code = u64::from(b'K') << 24 | letter(n) << 16 | letter(n / 26) << 8 | u64::from(REGIONS[n % 4]);
            0x0004_8004_0000_0000 | code
        }
        "demo" => 0x0004_0002_0000_0000 | low,
        "addon" => 0x0004_000E_0000_0000 | low,
        _ => 0x0004_0000_0000_0000 | low,
    }
}

pub fn name(n: usize) -> String {
    let plain = format!("{} {}", FIRST[n / 3 % 8], SECOND[n / 5 % 6]);
    match n % 4 {
        _ if n % 97 == 50 => String::new(),
        0 => format!("{} {}", OTHER[n / 4 % 8], n / 32),
        1 => format!("{} {}", ACCENTED[n / 4 % 4], FIRST[n / 3 % 8]),
        _ if n % 10 == 2 => plain.to_uppercase(),
        _ => plain,
    }
}

pub fn publisher(n: usize) -> &'static str {
    PUBLISHERS[n * 5 % 7]
}

/// Days from 1970; none for every ninth row.
pub fn released(n: usize) -> Option<u16> {
    (n % 9 != 4).then_some(15000 + (n * 37 % 3000) as u16)
}

fn platform(n: usize) -> &'static str {
    match kind(n) {
        "game" => GAME_PLATFORMS[n / 10 % 4],
        "virtual_console" => OLD_PLATFORMS[n / 10 % 4],
        "demo" => "download",
        _ => "",
    }
}

fn genres(n: usize) -> String {
    let count = n % 3 + 1;
    let keys: Vec<&str> = (0..count).map(|offset| GENRES[(n + offset * 3) % 8]).collect();
    keys.join("|")
}

/// Row `n` as a table line without its product code.
fn plain_line(n: usize) -> String {
    let update = if n % 5 == 0 { "1.2.0" } else { "" };
    let dlc = if n % 11 == 0 { "0.1.0" } else { "" };
    let release = released(n).map_or_default(|count| count.to_string());
    let features = if n % 6 == 0 { "online|hovercraft|local" } else { "streetpass" };
    let languages = if n % 2 == 0 { "en|ja" } else { "fr|de" };
    let mut line = format!("{:016X}\t{}\t{update}\t{dlc}\t{release}\t{}\t", id(n), kind(n), genres(n));
    writeln!(line, "{features}\t{languages}\t{}\t{}\t{}", platform(n), name(n), publisher(n)).unwrap();
    line
}

/// Row `n`'s product code; each three rows share a game.
pub fn product(n: usize) -> String {
    if kind(n) == "addon" {
        return String::new();
    }
    let letter = |value: usize| char::from(b'A' + (value % 26) as u8);
    let game = n / 3;
    format!("CTR-P-{}{}{}{}", letter(game / 676), letter(game / 26), letter(game), ['J', 'E', 'P'][n % 3])
}

/// The region row `n`'s product code names.
pub fn region(n: usize) -> Option<&'static str> {
    (kind(n) != "addon").then_some(["JPN", "USA", "EUR"][n % 3])
}

/// Row `n` as a table line, its line end included.
pub fn line(n: usize) -> String {
    format!("{}\t{}\n", plain_line(n).trim_end_matches('\n'), product(n))
}

/// The whole table, header first.
pub fn table() -> String {
    let mut text = format!("{HEADER}\n");
    (0..ROWS).for_each(|n| text.push_str(&line(n)));
    text
}

/// The table lacking its product column.
pub fn table_without_products() -> String {
    let mut text = format!("{PLAIN_HEADER}\n");
    (0..ROWS).for_each(|n| text.push_str(&plain_line(n)));
    text
}
