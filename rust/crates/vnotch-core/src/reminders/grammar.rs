//! Reads a short reminder phrase in English or Brazilian Portuguese: the time part and the text to remind about.
//!
//! The time part may come first (`tomorrow at 9 call mom`) or last (`call mom tomorrow at 9`). Accepted time forms,
//! where `N` is a whole number and `T` a time of day:
//!
//! | Form | Examples |
//! |------|----------|
//! | Relative | `in 10 minutes`, `in an hour`, `in 2 h`, `daqui a 3 dias`, `em 2 horas`, `em uma hora` |
//! | Day, then time | `today 18:00`, `tomorrow at 9`, `tomorrow 9am`, `hoje 18h`, `amanhã às 9h`, `monday at 9` |
//! | Weekday, then time | `friday 14:00`, `on monday at 9`, `sexta 14:00`, `segunda-feira às 9h` |
//! | Keyword, then time | `at 15:30`, `at 3 pm`, `às 15h30`, `as 9` |
//! | Bare clock | `15:30`, `18h00`, `9am` (only with a colon, `h` or am/pm) |
//!
//! A time with no day means the next time it occurs. `today` with a time already past is an error, not a roll to
//! tomorrow. Words such as `remind me to` and `me lembre de` before the text are dropped.

use crate::civil::{SECONDS_PER_DAY, civil_from_days, weekday_from_days};

/// Longest relative delay accepted: 30 days.
const MAX_RELATIVE_SECS: i64 = 30 * SECONDS_PER_DAY;

/// The moment the phrase is read at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    /// Unix seconds now.
    pub now_unix: i64,
    /// Local time minus UTC, in seconds (for example `-10_800` in Brasília).
    pub offset_secs: i64,
}

/// A parsed reminder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// The text to remind about, as typed.
    pub text: String,
    /// Unix seconds when it is due.
    pub due_unix: i64,
}

/// Why a phrase was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// No time phrase was found.
    NoTime,
    /// A time was found but nothing is left to remind about.
    NoText,
    /// The time is already past (`today 06:00` at 07:00).
    Past,
}

/// The day a clock time refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day {
    Today,
    Tomorrow,
    /// A weekday, `0` Sunday through `6` Saturday.
    Weekday(i64),
}

/// A time phrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    /// Seconds from now.
    Relative(i64),
    /// A time of day, on `day` or on the next occurrence when `day` is `None`.
    Clock {
        day: Option<Day>,
        hour: i64,
        minute: i64,
    },
}

/// Reads `input` at `clock`.
///
/// # Errors
/// Returns [`ParseError::NoTime`] when no time phrase is found, [`ParseError::NoText`] when nothing is left to remind
/// about, and [`ParseError::Past`] for an explicit day and time already gone.
pub fn parse(input: &str, clock: Clock) -> Result<Parsed, ParseError> {
    let words: Vec<&str> = input.split_whitespace().collect();
    let folded: Vec<String> = words.iter().map(|w| fold(w)).collect();
    let refs: Vec<&str> = folded.iter().map(String::as_str).collect();
    let (when, span) = find_when(&refs).ok_or(ParseError::NoTime)?;
    let kept: Vec<&str> = words[..span.0]
        .iter()
        .chain(words[span.1..].iter())
        .copied()
        .collect();
    let text = strip_filler(kept);
    if text.is_empty() {
        return Err(ParseError::NoText);
    }
    let due_unix = resolve(when, clock)?;
    Ok(Parsed { text, due_unix })
}

/// Lower-cases a word, folds Portuguese accents and strips trailing punctuation, for matching only.
fn fold(word: &str) -> String {
    let lower = word.to_lowercase();
    let trimmed = lower.trim_end_matches([',', '.', ';', '!', '?']);
    let folded: String = trimmed
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect();
    match folded.strip_suffix("-feira") {
        Some(stem) => stem.to_owned(),
        None => folded,
    }
}

/// Finds the time phrase at the start or end of `words`, returning it with the span of words it used.
fn find_when(words: &[&str]) -> Option<(When, (usize, usize))> {
    for end in (1..=words.len()).rev() {
        if let Some(when) = when_exact(&words[..end]) {
            return Some((when, (0, end)));
        }
    }
    (0..words.len())
        .find_map(|start| when_exact(&words[start..]).map(|when| (when, (start, words.len()))))
}

/// The time phrase `words` is exactly, if it is one.
fn when_exact(words: &[&str]) -> Option<When> {
    let first = *words.first()?;
    if matches!(first, "in" | "em") {
        return relative(&words[1..]);
    }
    if first == "daqui" && words.get(1) == Some(&"a") {
        return relative(&words[2..]);
    }
    if let Some(day) = day_word(first) {
        let rest = skip_keyword(&words[1..]);
        let (hour, minute, used) = clock_time(rest, true)?;
        return (used == rest.len()).then_some(When::Clock {
            day: Some(day),
            hour,
            minute,
        });
    }
    if is_keyword(first) && words.get(1).is_some_and(|w| day_word(w).is_some()) {
        return when_exact(&words[1..]);
    }
    if is_keyword(first) {
        let rest = &words[1..];
        let (hour, minute, used) = clock_time(rest, true)?;
        return (used == rest.len()).then_some(When::Clock {
            day: None,
            hour,
            minute,
        });
    }
    let (hour, minute, used) = clock_time(words, false)?;
    (used == words.len()).then_some(When::Clock {
        day: None,
        hour,
        minute,
    })
}

/// `N unit` after `in`, `em` or `daqui a`: the whole slice must be the delay.
fn relative(words: &[&str]) -> Option<When> {
    let [count, unit] = words else {
        return None;
    };
    let count: i64 = match *count {
        "a" | "an" | "um" | "uma" => 1,
        digits => digits.parse().ok().filter(|n| (1..=100_000).contains(n))?,
    };
    let unit_secs = match *unit {
        "s" | "sec" | "secs" | "second" | "seconds" | "segundo" | "segundos" => 1,
        "min" | "mins" | "minute" | "minutes" | "minuto" | "minutos" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" | "hora" | "horas" => 3_600,
        "d" | "day" | "days" | "dia" | "dias" => SECONDS_PER_DAY,
        _ => return None,
    };
    let secs = count.checked_mul(unit_secs)?;
    (secs <= MAX_RELATIVE_SECS).then_some(When::Relative(secs))
}

fn day_word(word: &str) -> Option<Day> {
    match word {
        "today" | "hoje" => Some(Day::Today),
        "tomorrow" | "amanha" => Some(Day::Tomorrow),
        other => weekday(other).map(Day::Weekday),
    }
}

fn weekday(word: &str) -> Option<i64> {
    Some(match word {
        "sunday" | "domingo" => 0,
        "monday" | "segunda" => 1,
        "tuesday" | "terca" => 2,
        "wednesday" | "quarta" => 3,
        "thursday" | "quinta" => 4,
        "friday" | "sexta" => 5,
        "saturday" | "sabado" => 6,
        _ => return None,
    })
}

fn is_keyword(word: &str) -> bool {
    matches!(word, "at" | "as" | "on" | "na" | "no")
}

/// Drops one keyword such as `at`, `as` or `on` in front of a time.
fn skip_keyword<'a, 'b>(words: &'a [&'b str]) -> &'a [&'b str] {
    match words.first() {
        Some(first) if is_keyword(first) => &words[1..],
        _ => words,
    }
}

/// Reads a time of day from the start of `words`. Returns the hour, minute and words used. A bare hour such as `9`
/// is accepted only when `bare_ok` (after a keyword or a day).
fn clock_time(words: &[&str], bare_ok: bool) -> Option<(i64, i64, usize)> {
    let first = *words.first()?;
    let (body, meridiem) = split_meridiem(first);
    let mut used = 1;
    let mut meridiem = meridiem;
    if meridiem.is_none()
        && let Some(next) = words.get(1)
        && matches!(*next, "am" | "pm")
    {
        meridiem = Some(*next == "pm");
        used = 2;
    }
    let (mut hour, minute, bare) = split_clock(body)?;
    if bare && meridiem.is_none() && !bare_ok {
        return None;
    }
    match meridiem {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(true) if hour < 12 => hour += 12,
        Some(false) if hour == 12 => hour = 0,
        _ => {}
    }
    (hour < 24 && minute < 60).then_some((hour, minute, used))
}

/// Splits a trailing `am` or `pm` off a token: `(rest, Some(is_pm))`.
fn split_meridiem(token: &str) -> (&str, Option<bool>) {
    for (suffix, pm) in [("am", false), ("pm", true)] {
        if let Some(body) = token.strip_suffix(suffix)
            && !body.is_empty()
        {
            return (body, Some(pm));
        }
    }
    (token, None)
}

/// Splits `15:30`, `9h`, `18h00` or `9` into hour and minute. The flag is true when only a bare hour was written.
fn split_clock(token: &str) -> Option<(i64, i64, bool)> {
    if let Some((h, m)) = token.split_once(':') {
        return Some((digits(h)?, digits(m)?, false));
    }
    if let Some((h, m)) = token.split_once('h') {
        let minute = if m.is_empty() { 0 } else { digits(m)? };
        return Some((digits(h)?, minute, false));
    }
    Some((digits(token)?, 0, true))
}

/// A non-empty run of ASCII digits as a number, up to two digits.
fn digits(text: &str) -> Option<i64> {
    if text.is_empty() || text.len() > 2 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Removes the filler words that introduce a reminder (`remind me to`, `me lembre de`) and any connector left at
/// either end, then joins what is left as typed.
fn strip_filler(mut kept: Vec<&str>) -> String {
    const LEADING: [&str; 7] = ["remind", "me", "to", "lembrar", "lembre", "de", "para"];
    const TRAILING: [&str; 3] = ["to", "para", "-"];
    while kept.len() > 1
        && kept
            .first()
            .is_some_and(|w| LEADING.contains(&fold(w).as_str()))
    {
        kept.remove(0);
    }
    while kept.len() > 1
        && kept
            .last()
            .is_some_and(|w| TRAILING.contains(&fold(w).as_str()))
    {
        kept.pop();
    }
    if kept.len() == 1 && LEADING.contains(&fold(kept[0]).as_str()) {
        return String::new();
    }
    kept.join(" ")
}

/// The due time of `when` as unix seconds, or [`ParseError::Past`] for an explicit day and time already gone.
fn resolve(when: When, clock: Clock) -> Result<i64, ParseError> {
    let (day, hour, minute) = match when {
        When::Relative(secs) => return Ok(clock.now_unix + secs),
        When::Clock { day, hour, minute } => (day, hour, minute),
    };
    let local_now = clock.now_unix + clock.offset_secs;
    let today = local_now.div_euclid(SECONDS_PER_DAY);
    let time_of_day = hour * 3_600 + minute * 60;
    let local_due = |days: i64| days * SECONDS_PER_DAY + time_of_day;
    let due = |days: i64| local_due(days) - clock.offset_secs;
    let future = |days: i64| due(days) > clock.now_unix;
    match day {
        Some(Day::Today) => {
            if future(today) {
                Ok(due(today))
            } else {
                Err(ParseError::Past)
            }
        }
        Some(Day::Tomorrow) => Ok(due(today + 1)),
        Some(Day::Weekday(wd)) => {
            let ahead = (wd - weekday_from_days(today)).rem_euclid(7);
            let days = if ahead == 0 && !future(today) {
                today + 7
            } else {
                today + ahead
            };
            Ok(due(days))
        }
        None => Ok(if future(today) {
            due(today)
        } else {
            due(today + 1)
        }),
    }
}

/// The local `(year, month, day)` of `clock`.
#[must_use]
pub fn local_date(clock: Clock) -> (i64, i64, i64) {
    civil_from_days((clock.now_unix + clock.offset_secs).div_euclid(SECONDS_PER_DAY))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::civil::days_from_civil;

    /// Friday 2026-12-04 07:00 in Brasília (UTC-3).
    const OFFSET: i64 = -3 * 3_600;

    fn friday_seven() -> Clock {
        let local = days_from_civil(2026, 12, 4) * SECONDS_PER_DAY + 7 * 3_600;
        Clock {
            now_unix: local - OFFSET,
            offset_secs: OFFSET,
        }
    }

    /// Unix seconds of a Brasília wall-clock time on the given day.
    #[allow(
        clippy::too_many_arguments,
        reason = "a wall-clock date and time in one call reads best"
    )]
    fn at(year: i64, month: i64, day: i64, hour: i64, minute: i64) -> i64 {
        days_from_civil(year, month, day) * SECONDS_PER_DAY + hour * 3_600 + minute * 60 - OFFSET
    }

    fn ok(input: &str) -> Parsed {
        parse(input, friday_seven()).unwrap_or_else(|e| panic!("{input:?} -> {e:?}"))
    }

    #[test]
    fn relative_phrases_in_english_and_portuguese() {
        let now = friday_seven().now_unix;
        assert_eq!(ok("in 10 minutes call mom").due_unix, now + 600);
        assert_eq!(ok("call mom in 10 minutes").text, "call mom");
        assert_eq!(ok("in an hour stretch").due_unix, now + 3_600);
        assert_eq!(ok("in 2 hours water").due_unix, now + 7_200);
        assert_eq!(ok("em 2 horas revisar").due_unix, now + 7_200);
        assert_eq!(ok("em uma hora beber agua").due_unix, now + 3_600);
        assert_eq!(
            ok("daqui a 3 dias pagar").due_unix,
            now + 3 * SECONDS_PER_DAY
        );
        assert_eq!(ok("in 30 seconds check").due_unix, now + 30);
    }

    #[test]
    fn day_then_time_in_both_languages() {
        assert_eq!(
            ok("tomorrow at 9 call dentist").due_unix,
            at(2026, 12, 5, 9, 0)
        );
        assert_eq!(ok("amanhã às 9h ligar").due_unix, at(2026, 12, 5, 9, 0));
        assert_eq!(ok("amanha 9h ligar").due_unix, at(2026, 12, 5, 9, 0));
        assert_eq!(ok("today 18:00 gym").due_unix, at(2026, 12, 4, 18, 0));
        assert_eq!(ok("hoje 18h academia").due_unix, at(2026, 12, 4, 18, 0));
        assert_eq!(ok("tomorrow 9am pay rent").due_unix, at(2026, 12, 5, 9, 0));
        assert_eq!(
            ok("tomorrow at 12am pay rent").due_unix,
            at(2026, 12, 5, 0, 0)
        );
    }

    #[test]
    fn weekdays_pick_the_next_occurrence() {
        assert_eq!(ok("monday at 9 standup").due_unix, at(2026, 12, 7, 9, 0));
        assert_eq!(ok("on monday at 9 standup").due_unix, at(2026, 12, 7, 9, 0));
        assert_eq!(
            ok("segunda-feira às 9h reunião").due_unix,
            at(2026, 12, 7, 9, 0)
        );
        assert_eq!(ok("sexta 14:00 entregar").due_unix, at(2026, 12, 4, 14, 0));
        assert_eq!(ok("friday 6:00 wake").due_unix, at(2026, 12, 11, 6, 0));
    }

    #[test]
    fn bare_clock_times_roll_to_tomorrow_when_past() {
        assert_eq!(ok("at 15:30 standup").due_unix, at(2026, 12, 4, 15, 30));
        assert_eq!(ok("at 6 am wake").due_unix, at(2026, 12, 5, 6, 0));
        assert_eq!(ok("às 15h30 ligar").due_unix, at(2026, 12, 4, 15, 30));
        assert_eq!(ok("15:30 meeting").due_unix, at(2026, 12, 4, 15, 30));
        assert_eq!(ok("meeting 18h00").due_unix, at(2026, 12, 4, 18, 0));
        assert_eq!(ok("at 3 pm feed cat").due_unix, at(2026, 12, 4, 15, 0));
        assert_eq!(ok("at 12 pm lunch").due_unix, at(2026, 12, 4, 12, 0));
    }

    #[test]
    fn today_with_a_past_time_is_an_error() {
        assert_eq!(
            parse("today 06:00 wake", friday_seven()),
            Err(ParseError::Past)
        );
    }

    #[test]
    fn filler_words_are_dropped_from_the_text() {
        assert_eq!(ok("remind me to call mom in 10 minutes").text, "call mom");
        assert_eq!(
            ok("me lembre de ligar para a mae amanhã às 8").text,
            "ligar para a mae"
        );
        assert_eq!(ok("buy 2 eggs at 9").text, "buy 2 eggs");
    }

    #[test]
    fn rejected_phrases_say_why() {
        assert_eq!(parse("buy milk", friday_seven()), Err(ParseError::NoTime));
        assert_eq!(
            parse("9 wash the car", friday_seven()),
            Err(ParseError::NoTime)
        );
        assert_eq!(
            parse("in 10 minutes", friday_seven()),
            Err(ParseError::NoText)
        );
        assert_eq!(
            parse("tomorrow at 9", friday_seven()),
            Err(ParseError::NoText)
        );
        assert_eq!(
            parse("in 31 days run", friday_seven()),
            Err(ParseError::NoTime)
        );
        assert_eq!(
            parse("at 25:00 nope", friday_seven()),
            Err(ParseError::NoTime)
        );
        assert_eq!(
            parse("at 9:61 nope", friday_seven()),
            Err(ParseError::NoTime)
        );
        assert_eq!(parse("", friday_seven()), Err(ParseError::NoTime));
    }

    #[test]
    fn utc_clock_has_no_offset_effect_on_relative_delays() {
        let utc = Clock {
            now_unix: 1_000_000,
            offset_secs: 0,
        };
        assert_eq!(parse("in 5 min x", utc).unwrap().due_unix, 1_000_300);
        assert_eq!(local_date(friday_seven()), (2026, 12, 4));
    }
}
