//! Answers to what is typed into a search box: sums, and one unit into another ("5 ft 11 in cm").
//! Currencies are in `money`: their rates come from outside.

use crate::search;

/// A question and what it comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// What was typed.
    pub asked: String,
    /// The units' names, over the two numbers; empty for a sum.
    pub from: String,
    pub to: String,
    pub left: String,
    /// The result, which is what is copied.
    pub right: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Length,
    Weight,
    Temperature,
    Volume,
    Speed,
    Area,
    Data,
    Time,
}

struct Unit {
    kind: Kind,
    /// How many of the kind's base one of it is. Temperatures go by their own formulas.
    size: f64,
    one: &'static str,
    many: &'static str,
    names: &'static str,
}

const fn u(kind: Kind, size: f64, one: &'static str, many: &'static str, names: &'static str) -> Unit {
    Unit { kind, size, one, many, names }
}

const KIB: f64 = 1024.0;

#[rustfmt::skip]
const UNITS: &[Unit] = &[
    u(Kind::Length, 0.001, "millimeter", "millimeters", "mm millimeter millimeters millimetre millimetres"),
    u(Kind::Length, 0.01, "centimeter", "centimeters", "cm centimeter centimeters centimetre centimetres"),
    u(Kind::Length, 1.0, "meter", "meters", "m meter meters metre metres"),
    u(Kind::Length, 1000.0, "kilometer", "kilometers", "km kms kilometer kilometers kilometre kilometres"),
    u(Kind::Length, 0.0254, "inch", "inches", "in inch inches \""),
    u(Kind::Length, 0.3048, "foot", "feet", "ft foot feet '"),
    u(Kind::Length, 0.9144, "yard", "yards", "yd yds yard yards"),
    u(Kind::Length, 1609.344, "mile", "miles", "mi mile miles"),
    u(Kind::Length, 1852.0, "nautical mile", "nautical miles", "nmi"),
    u(Kind::Weight, 0.000_001, "milligram", "milligrams", "mg milligram milligrams"),
    u(Kind::Weight, 0.001, "gram", "grams", "g gram grams"),
    u(Kind::Weight, 1.0, "kilogram", "kilograms", "kg kgs kilo kilos kilogram kilograms"),
    u(Kind::Weight, 1000.0, "tonne", "tonnes", "t tonne tonnes"),
    u(Kind::Weight, 0.453_592_37, "pound", "pounds", "lb lbs pound pounds"),
    u(Kind::Weight, 0.028_349_523_125, "ounce", "ounces", "oz ounce ounces"),
    u(Kind::Weight, 6.350_293_18, "stone", "stone", "st stone stones"),
    u(Kind::Temperature, 0.0, "degrees Celsius", "degrees Celsius", "c °c celsius centigrade"),
    u(Kind::Temperature, 0.0, "degrees Fahrenheit", "degrees Fahrenheit", "f °f fahrenheit"),
    u(Kind::Temperature, 0.0, "kelvin", "kelvin", "k kelvin"),
    u(Kind::Volume, 0.001, "milliliter", "milliliters", "ml milliliter milliliters millilitre millilitres"),
    u(Kind::Volume, 0.01, "centiliter", "centiliters", "cl"),
    u(Kind::Volume, 1.0, "liter", "liters", "l liter liters litre litres"),
    u(Kind::Volume, 3.785_411_784, "US gallon", "US gallons", "gal gallon gallons"),
    u(Kind::Volume, 0.946_352_946, "US quart", "US quarts", "qt quart quarts"),
    u(Kind::Volume, 0.473_176_473, "US pint", "US pints", "pt pint pints"),
    u(Kind::Volume, 0.236_588_236_5, "cup", "cups", "cup cups"),
    u(Kind::Volume, 0.029_573_529_562_5, "fluid ounce", "fluid ounces", "floz"),
    u(Kind::Volume, 0.014_786_764_781_25, "tablespoon", "tablespoons", "tbsp tablespoon tablespoons"),
    u(Kind::Volume, 0.004_928_921_593_75, "teaspoon", "teaspoons", "tsp teaspoon teaspoons"),
    u(Kind::Volume, 1000.0, "cubic meter", "cubic meters", "m3 m³"),
    u(Kind::Speed, 1.0, "meter per second", "meters per second", "m/s mps"),
    u(Kind::Speed, 1.0 / 3.6, "kilometer per hour", "kilometers per hour", "km/h kmh kph"),
    u(Kind::Speed, 0.447_04, "mile per hour", "miles per hour", "mph mi/h"),
    u(Kind::Speed, 1852.0 / 3600.0, "knot", "knots", "kn kt knot knots"),
    u(Kind::Speed, 0.3048, "foot per second", "feet per second", "ft/s fps"),
    u(Kind::Area, 0.000_001, "square millimeter", "square millimeters", "mm2 mm²"),
    u(Kind::Area, 0.000_1, "square centimeter", "square centimeters", "cm2 cm²"),
    u(Kind::Area, 1.0, "square meter", "square meters", "m2 m² sqm"),
    u(Kind::Area, 1_000_000.0, "square kilometer", "square kilometers", "km2 km² sqkm"),
    u(Kind::Area, 10_000.0, "hectare", "hectares", "ha hectare hectares"),
    u(Kind::Area, 4_046.856_422_4, "acre", "acres", "acre acres"),
    u(Kind::Area, 0.092_903_04, "square foot", "square feet", "ft2 ft² sqft"),
    u(Kind::Area, 2_589_988.110_336, "square mile", "square miles", "mi2 mi² sqmi"),
    u(Kind::Data, 0.125, "bit", "bits", "bit bits"),
    u(Kind::Data, 1.0, "byte", "bytes", "b byte bytes"),
    u(Kind::Data, 125.0, "kilobit", "kilobits", "kbit"),
    u(Kind::Data, 125_000.0, "megabit", "megabits", "mbit megabit megabits"),
    u(Kind::Data, 125_000_000.0, "gigabit", "gigabits", "gbit gigabit gigabits"),
    u(Kind::Data, KIB, "KB", "KB", "kb kib kilobyte kilobytes"),
    u(Kind::Data, KIB * KIB, "MB", "MB", "mb mib megabyte megabytes"),
    u(Kind::Data, KIB * KIB * KIB, "GB", "GB", "gb gib gigabyte gigabytes"),
    u(Kind::Data, KIB * KIB * KIB * KIB, "TB", "TB", "tb tib terabyte terabytes"),
    u(Kind::Data, KIB * KIB * KIB * KIB * KIB, "PB", "PB", "pb petabyte petabytes"),
    u(Kind::Time, 0.001, "millisecond", "milliseconds", "ms millisecond milliseconds"),
    u(Kind::Time, 1.0, "second", "seconds", "s sec secs second seconds"),
    u(Kind::Time, 60.0, "minute", "minutes", "min mins minute minutes"),
    u(Kind::Time, 3600.0, "hour", "hours", "h hr hrs hour hours"),
    u(Kind::Time, 86_400.0, "day", "days", "d day days"),
    u(Kind::Time, 604_800.0, "week", "weeks", "wk week weeks"),
    u(Kind::Time, 2_629_746.0, "month", "months", "month months"),
    u(Kind::Time, 31_556_952.0, "year", "years", "yr year years"),
];

fn unit(word: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|u| u.names.split(' ').any(|n| n == word))
}

#[derive(Debug)]
enum Token {
    Number(f64),
    Word(String),
}

/// Numbers and words; "5ft" is two.
fn tokens(q: &str) -> Option<Vec<Token>> {
    let low = q.to_lowercase().replace("fl oz", "floz").replace("sq ft", "sqft").replace("sq m ", "sqm ").replace("->", " to ").replace('=', " to ");
    let s: Vec<char> = low.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let starts = c.is_ascii_digit() || matches!(c, '-' | '.') && s.get(i + 1).is_some_and(char::is_ascii_digit) && out.is_empty();
        if c.is_whitespace() {
            i += 1;
        } else if starts {
            let from = i;
            i += 1;
            while i < s.len() && (s[i].is_ascii_digit() || matches!(s[i], '.' | ',')) {
                i += 1;
            }
            out.push(Token::Number(search::plain_commas(&s[from..i].iter().collect::<String>()).parse().ok()?));
        } else if matches!(c, '"' | '\'') {
            out.push(Token::Word(c.into()));
            i += 1;
        } else {
            let from = i;
            while i < s.len() && !s[i].is_whitespace() && !matches!(s[i], '"' | '\'') && (!s[i].is_ascii_digit() || i > from) {
                i += 1;
            }
            out.push(Token::Word(s[from..i].iter().collect()));
        }
    }
    Some(out)
}

/// Up to four decimals for what is large, six digits for what is small.
fn number(v: f64) -> String {
    let places = if v.abs() >= 1000.0 {
        2
    } else if v.abs() >= 1.0 {
        4
    } else if v == 0.0 {
        0
    } else {
        (5 - v.abs().log10().floor() as i32).clamp(0, 12) as usize
    };
    let mut s = format!("{v:.places$}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if s == "-0" { "0".into() } else { s }
}

fn named(u: &Unit, v: f64) -> &'static str {
    if v == 1.0 { u.one } else { u.many }
}

fn degrees(v: f64, from: &Unit, to: &Unit) -> f64 {
    let c = match from.names.as_bytes()[0] {
        b'f' => (v - 32.0) * 5.0 / 9.0,
        b'k' => v - 273.15,
        _ => v,
    };
    match to.names.as_bytes()[0] {
        b'f' => c * 9.0 / 5.0 + 32.0,
        b'k' => c + 273.15,
        _ => c,
    }
}

/// "1 mile to km", "70 f in c", "5 ft 11 in cm".
fn convert(q: &str) -> Option<Answer> {
    let t = tokens(q)?;
    let mut parts: Vec<(f64, &Unit)> = Vec::new();
    let mut i = 0;
    while let (Some(Token::Number(v)), Some(Token::Word(w))) = (t.get(i), t.get(i + 1)) {
        parts.push((*v, unit(w)?));
        i += 2;
    }
    let to = match &t[i..] {
        [Token::Word(w)] => unit(w)?,
        [Token::Word(link), Token::Word(w)] if ["to", "in", "as", "into"].contains(&link.as_str()) => unit(w)?,
        _ => return None,
    };
    let (first, from) = *parts.first()?;
    // Several are one thing in smaller and smaller parts.
    let whole = parts.windows(2).all(|p| p[0].1.kind == p[1].1.kind && p[0].1.size > p[1].1.size && p[0].1.kind != Kind::Temperature);
    if from.kind != to.kind || !whole {
        return None;
    }
    let value = if from.kind == Kind::Temperature { degrees(first, from, to) } else { parts.iter().map(|(v, u)| v * u.size).sum::<f64>() / to.size };
    if !value.is_finite() {
        return None;
    }
    let right = number(value);
    let (left, name) = match parts.as_slice() {
        [(v, u)] => (number(*v), named(u, *v).to_string()),
        _ => (parts.iter().map(|(v, u)| format!("{} {}", number(*v), u.names.split(' ').next().unwrap_or(""))).collect::<Vec<_>>().join(" "), parts.iter().map(|p| p.1.many).collect::<Vec<_>>().join(" and ")),
    };
    Some(Answer { asked: q.into(), from: name, to: named(to, right.parse().unwrap_or(0.0)).into(), left, right })
}

/// What a typed line comes to, if it asks for something we can work out.
pub fn answer(q: &str) -> Option<Answer> {
    let q = q.trim();
    if let Some(a) = convert(q) {
        return Some(a);
    }
    let v = search::calc(q)?;
    let left = q.trim_start_matches('=').trim_end_matches('=').trim().to_string();
    Some(Answer { asked: q.into(), from: String::new(), to: String::new(), left, right: search::format_number(v, false) })
}

/// Whether more letters may still make `q` a question, so that the last answer may stay meanwhile.
pub fn unfinished(q: &str, last: &Answer) -> bool {
    q.strip_prefix(last.asked.as_str()).is_some_and(|more| more.chars().count() <= 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(q: &str) -> String {
        answer(q).map_or_else(String::new, |a| format!("{} {} = {} {}", a.left, a.from, a.right, a.to).split_whitespace().collect::<Vec<_>>().join(" "))
    }

    #[test]
    fn units() {
        assert_eq!(says("1 mile to km"), "1 mile = 1.6093 kilometers");
        assert_eq!(says("70 f in c"), "70 degrees Fahrenheit = 21.1111 degrees Celsius");
        assert_eq!(says("-40 c to f"), "-40 degrees Celsius = -40 degrees Fahrenheit");
        assert_eq!(says("5 ft 11 in cm"), "5 ft 11 in feet and inches = 180.34 centimeters");
        assert_eq!(says("5 ft in cm"), "5 feet = 152.4 centimeters");
        assert_eq!(says("5'11\" in cm"), "5 ft 11 in feet and inches = 180.34 centimeters");
        assert_eq!(says("2 gb to mb"), "2 GB = 2048 MB");
        assert_eq!(says("3 h in min"), "3 hours = 180 minutes");
        assert_eq!(says("100km/h to mph"), "100 kilometers per hour = 62.1371 miles per hour");
        assert_eq!(says("1 acre in m2"), "1 acre = 4046.86 square meters");
        assert_eq!(says("2,5 kg to lb"), "2.5 kilograms = 5.5116 pounds");
        assert_eq!(says("1,000 m to km"), "1000 meters = 1 kilometer");
        assert_eq!(says("1 mm to km"), "1 millimeter = 0.000001 kilometers");
        for no in ["5 km", "5 km to kg", "2 in 1", "7 zip", "3d paint", "windows 11", "1 m 2 km to cm", "10 usd to eur"] {
            assert_eq!(answer(no), None, "{no}");
        }
    }

    #[test]
    fn sums() {
        assert_eq!(says("12% of 1137"), "12% of 1137 = 136.44");
        assert_eq!(says("15% off 80"), "15% off 80 = 68");
        assert_eq!(says("(12/100)*1137"), "(12/100)*1137 = 136.44");
        assert_eq!(says("sqrt(16)+1"), "sqrt(16)+1 = 5");
        assert_eq!(says("sqrt 2"), "sqrt 2 = 1.41421356237");
        assert_eq!(says("2^10 ="), "2^10 = 1024");
        let a = answer("12*3").unwrap();
        assert!(unfinished("12*3+", &a) && !unfinished("12*3 apples", &a) && !unfinished("12", &a));
    }
}
