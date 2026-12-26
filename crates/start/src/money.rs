//! One currency into another, however it is written: "29 usd to cad", "$29 to cad", "$100usd in euros",
//! "€50 to yen", "1.5k pounds = dollars". The rates come from outside; this only reads and works out.

use crate::search::plain_commas;
use crate::units::Answer;

/// A currency by its code, its name for one and for many, and what else it is called. A sign of money that
/// stands alone is one of the names.
type Coin = (&'static str, &'static str, &'static str, &'static str);

#[rustfmt::skip]
const COINS: &[Coin] = &[
    ("USD", "US dollar", "US dollars", "$|us$|usd$|dollar|dollars|buck|bucks|american dollar|american dollars|us dollar|us dollars|u.s. dollars"),
    ("EUR", "euro", "euros", "€|euro|euros"),
    ("GBP", "British pound", "British pounds", "£|pound|pounds|quid|sterling|pound sterling|pounds sterling|british pound|british pounds|uk pounds"),
    ("CAD", "Canadian dollar", "Canadian dollars", "c$|ca$|cad$|canadian|canadian dollar|canadian dollars|loonie|loonies"),
    ("AUD", "Australian dollar", "Australian dollars", "a$|au$|aud$|australian dollar|australian dollars"),
    ("NZD", "New Zealand dollar", "New Zealand dollars", "nz$|nzd$|kiwi dollars|new zealand dollar|new zealand dollars"),
    ("JPY", "Japanese yen", "Japanese yen", "¥|￥|yen|jp¥|japanese yen"),
    ("CNY", "Chinese yuan", "Chinese yuan", "cn¥|yuan|rmb|renminbi|元|chinese yuan"),
    ("CHF", "Swiss franc", "Swiss francs", "franc|francs|fr.|swiss franc|swiss francs"),
    ("INR", "Indian rupee", "Indian rupees", "₹|rs|rs.|rupee|rupees|indian rupee|indian rupees"),
    ("KRW", "South Korean won", "South Korean won", "₩|won|korean won|south korean won"),
    ("MXN", "Mexican peso", "Mexican pesos", "mx$|mex$|peso|pesos|mexican peso|mexican pesos"),
    ("BRL", "Brazilian real", "Brazilian reais", "r$|real|reais|brazilian real|brazilian reais"),
    ("SEK", "Swedish krona", "Swedish kronor", "kr|krona|kronor|swedish krona|swedish kronor|swedish crowns"),
    ("NOK", "Norwegian krone", "Norwegian kroner", "norwegian krone|norwegian kroner|norwegian crowns"),
    ("DKK", "Danish krone", "Danish kroner", "krone|kroner|danish krone|danish kroner|danish crowns"),
    ("ISK", "Icelandic króna", "Icelandic krónur", "icelandic krona|icelandic kronur"),
    ("PLN", "Polish zloty", "Polish zlotys", "zł|zl|zloty|zlotys|złoty|polish zloty|polish zlotys"),
    ("CZK", "Czech koruna", "Czech korunas", "kč|kc|koruna|korunas|czech koruna|czech korunas|czech crowns"),
    ("HUF", "Hungarian forint", "Hungarian forints", "forint|forints|hungarian forint|hungarian forints"),
    ("RON", "Romanian leu", "Romanian lei", "leu|lei|romanian leu|romanian lei"),
    ("BGN", "Bulgarian lev", "Bulgarian leva", "lev|leva|bulgarian lev|bulgarian leva"),
    ("RUB", "Russian ruble", "Russian rubles", "₽|ruble|rubles|rouble|roubles|russian ruble|russian rubles"),
    ("UAH", "Ukrainian hryvnia", "Ukrainian hryvnias", "₴|hryvnia|hryvnias|ukrainian hryvnia"),
    ("TRY", "Turkish lira", "Turkish liras", "₺|tl|lira|liras|turkish lira|turkish liras"),
    ("ILS", "Israeli shekel", "Israeli shekels", "₪|nis|shekel|shekels|israeli shekel|israeli shekels"),
    ("AED", "UAE dirham", "UAE dirhams", "dirham|dirhams|emirati dirham|emirati dirhams|uae dirham|uae dirhams"),
    ("SAR", "Saudi riyal", "Saudi riyals", "riyal|riyals|saudi riyal|saudi riyals"),
    ("QAR", "Qatari riyal", "Qatari riyals", "qatari riyal|qatari riyals"),
    ("KWD", "Kuwaiti dinar", "Kuwaiti dinars", "dinar|dinars|kuwaiti dinar|kuwaiti dinars"),
    ("BHD", "Bahraini dinar", "Bahraini dinars", "bahraini dinar|bahraini dinars"),
    ("JOD", "Jordanian dinar", "Jordanian dinars", "jordanian dinar|jordanian dinars"),
    ("OMR", "Omani rial", "Omani rials", "omani rial|omani rials"),
    ("IQD", "Iraqi dinar", "Iraqi dinars", "iraqi dinar|iraqi dinars"),
    ("IRR", "Iranian rial", "Iranian rials", "rial|rials|iranian rial|iranian rials"),
    ("LBP", "Lebanese pound", "Lebanese pounds", "lebanese pound|lebanese pounds|lebanese lira"),
    ("SYP", "Syrian pound", "Syrian pounds", "syrian pound|syrian pounds"),
    ("EGP", "Egyptian pound", "Egyptian pounds", "e£|egyptian pound|egyptian pounds"),
    ("MAD", "Moroccan dirham", "Moroccan dirhams", "moroccan dirham|moroccan dirhams"),
    ("DZD", "Algerian dinar", "Algerian dinars", "algerian dinar|algerian dinars"),
    ("TND", "Tunisian dinar", "Tunisian dinars", "tunisian dinar|tunisian dinars"),
    ("LYD", "Libyan dinar", "Libyan dinars", "libyan dinar|libyan dinars"),
    ("SDG", "Sudanese pound", "Sudanese pounds", "sudanese pound|sudanese pounds"),
    ("ZAR", "South African rand", "South African rand", "rand|rands|south african rand"),
    ("NGN", "Nigerian naira", "Nigerian naira", "₦|naira|nigerian naira"),
    ("GHS", "Ghanaian cedi", "Ghanaian cedis", "₵|cedi|cedis|ghanaian cedi|ghanaian cedis"),
    ("KES", "Kenyan shilling", "Kenyan shillings", "ksh|shilling|shillings|kenyan shilling|kenyan shillings"),
    ("UGX", "Ugandan shilling", "Ugandan shillings", "ugandan shilling|ugandan shillings"),
    ("TZS", "Tanzanian shilling", "Tanzanian shillings", "tanzanian shilling|tanzanian shillings"),
    ("ETB", "Ethiopian birr", "Ethiopian birr", "birr|ethiopian birr"),
    ("SOS", "Somali shilling", "Somali shillings", "somali shilling|somali shillings"),
    ("XOF", "West African franc", "West African francs", "cfa|cfa franc|cfa francs|west african franc|west african francs"),
    ("XAF", "Central African franc", "Central African francs", "central african franc|central african francs"),
    ("HKD", "Hong Kong dollar", "Hong Kong dollars", "hk$|hkd$|hong kong dollar|hong kong dollars"),
    ("SGD", "Singapore dollar", "Singapore dollars", "s$|sg$|sgd$|singapore dollar|singapore dollars"),
    ("TWD", "New Taiwan dollar", "New Taiwan dollars", "nt$|ntd|taiwan dollar|taiwan dollars|taiwanese dollars|new taiwan dollars"),
    ("THB", "Thai baht", "Thai baht", "฿|baht|thai baht"),
    ("VND", "Vietnamese dong", "Vietnamese dong", "₫|dong|vietnamese dong"),
    ("IDR", "Indonesian rupiah", "Indonesian rupiah", "rp|rupiah|indonesian rupiah"),
    ("MYR", "Malaysian ringgit", "Malaysian ringgit", "rm|ringgit|malaysian ringgit"),
    ("PHP", "Philippine peso", "Philippine pesos", "₱|philippine peso|philippine pesos|filipino pesos"),
    ("PKR", "Pakistani rupee", "Pakistani rupees", "pakistani rupee|pakistani rupees"),
    ("LKR", "Sri Lankan rupee", "Sri Lankan rupees", "sri lankan rupee|sri lankan rupees"),
    ("NPR", "Nepalese rupee", "Nepalese rupees", "nepalese rupee|nepalese rupees"),
    ("BDT", "Bangladeshi taka", "Bangladeshi taka", "৳|taka|bangladeshi taka"),
    ("KZT", "Kazakhstani tenge", "Kazakhstani tenge", "₸|tenge|kazakhstani tenge"),
    ("UZS", "Uzbekistani som", "Uzbekistani som", "uzbek som|uzbekistani som"),
    ("GEL", "Georgian lari", "Georgian lari", "₾|lari|georgian lari"),
    ("AMD", "Armenian dram", "Armenian dram", "֏|dram|armenian dram"),
    ("AZN", "Azerbaijani manat", "Azerbaijani manat", "₼|manat|azerbaijani manat"),
    ("AFN", "Afghan afghani", "Afghan afghanis", "؋|afghani|afghanis"),
    ("RSD", "Serbian dinar", "Serbian dinars", "serbian dinar|serbian dinars"),
    ("MKD", "Macedonian denar", "Macedonian denars", "denar|denars"),
    ("BAM", "Bosnian mark", "Bosnian marks", "bosnian mark|bosnian marks"),
    ("ALL", "Albanian lek", "Albanian lek", "lek|albanian lek"),
    ("MDL", "Moldovan leu", "Moldovan lei", "moldovan leu|moldovan lei"),
    ("BYN", "Belarusian ruble", "Belarusian rubles", "belarusian ruble|belarusian rubles"),
    ("ARS", "Argentine peso", "Argentine pesos", "ar$|argentine peso|argentine pesos|argentinian pesos"),
    ("CLP", "Chilean peso", "Chilean pesos", "clp$|chilean peso|chilean pesos"),
    ("COP", "Colombian peso", "Colombian pesos", "col$|cop$|colombian peso|colombian pesos"),
    ("PEN", "Peruvian sol", "Peruvian soles", "s/|soles|peruvian sol|peruvian soles"),
    ("UYU", "Uruguayan peso", "Uruguayan pesos", "uruguayan peso|uruguayan pesos"),
    ("PYG", "Paraguayan guaraní", "Paraguayan guaraníes", "₲|guarani|guaranies"),
    ("BOB", "Bolivian boliviano", "Bolivian bolivianos", "boliviano|bolivianos"),
    ("CRC", "Costa Rican colón", "Costa Rican colones", "₡|colon|colones"),
    ("GTQ", "Guatemalan quetzal", "Guatemalan quetzales", "quetzal|quetzales"),
    ("HNL", "Honduran lempira", "Honduran lempiras", "lempira|lempiras"),
    ("NIO", "Nicaraguan córdoba", "Nicaraguan córdobas", "cordoba|cordobas"),
    ("DOP", "Dominican peso", "Dominican pesos", "rd$|dominican peso|dominican pesos"),
    ("JMD", "Jamaican dollar", "Jamaican dollars", "j$|jamaican dollar|jamaican dollars"),
    ("TTD", "Trinidad and Tobago dollar", "Trinidad and Tobago dollars", "tt$|trinidad dollars"),
    ("BBD", "Barbadian dollar", "Barbadian dollars", "barbadian dollar|barbadian dollars"),
    ("BSD", "Bahamian dollar", "Bahamian dollars", "bahamian dollar|bahamian dollars"),
    ("HTG", "Haitian gourde", "Haitian gourdes", "gourde|gourdes"),
    ("FJD", "Fijian dollar", "Fijian dollars", "fijian dollar|fijian dollars"),
];

/// What else there are rates for, by code only.
const CODES: &str = "ANG AOA AWG BIF BMD BND BTN BWP BZD CDF CNH CUP CVE DJF ERN FKP GIP GMD GNF GYD KGS KHR KMF KYD LAK LRD LSL MGA MMK MNT MOP MRU MUR MVR MWK MZN NAD PAB PGK RWF SBD SCR SLE SRD SSP STN SZL TJS TMT TOP VES VUV WST XCD XPF YER ZMW";

const LINKS: [&str; 5] = ["to", "in", "into", "as", "="];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Number(f64),
    /// Its code, and whether a `$` or the like alone said it: a code after it knows better.
    Coin(&'static str, bool),
    Link,
}

fn coin(word: &str) -> Option<&'static str> {
    let named = COINS.iter().find(|c| c.0.eq_ignore_ascii_case(word) || c.3.split('|').any(|n| n == word));
    named.map(|c| c.0).or_else(|| CODES.split(' ').find(|c| c.eq_ignore_ascii_case(word)))
}

/// Numbers, words, and the signs between them, in lower case. "$100usd" is three.
fn words(q: &str) -> Vec<String> {
    let s: Vec<char> = q.to_lowercase().replace("->", " to ").replace('→', " to ").chars().collect();
    let digit = |i: usize| s.get(i).is_some_and(char::is_ascii_digit);
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let from = i;
        if s[i].is_whitespace() {
            i += 1;
            continue;
        }
        if digit(i) || s[i] == '.' && digit(i + 1) {
            while digit(i) || matches!(s.get(i), Some('.' | ',')) && digit(i + 1) {
                i += 1;
            }
        } else if s[i].is_alphabetic() {
            while s.get(i).is_some_and(|c| c.is_alphabetic() || *c == '.' && s.get(i + 1).is_some_and(|n| n.is_alphabetic())) {
                i += 1;
            }
            // "c$", "hk$", "s/": the sign belongs to the letters before it.
            let joined: String = s[from..(i + 1).min(s.len())].iter().collect();
            if s.get(i).is_some_and(|c| !c.is_whitespace()) && coin(&joined).is_some() {
                i += 1;
            }
        } else {
            i += 1;
        }
        out.push(s[from..i].iter().collect());
    }
    out
}

fn parts(q: &str) -> Option<Vec<Part>> {
    let mut words = words(q);
    while words.last().is_some_and(|w| ["?", "=", "."].contains(&w.as_str())) {
        words.pop();
    }
    let mut w = words.as_slice();
    for ask in [&["how", "much", "is"] as &[&str], &["how", "much", "are"], &["what", "is"], &["what", "'", "s"], &["whats"], &["what", "are"], &["convert"], &["exchange"]] {
        if let Some(rest) = w.get(ask.len()..).filter(|_| w.iter().zip(ask).all(|(a, b)| a == b)) {
            w = rest;
            break;
        }
    }
    let mut out = Vec::new();
    while let Some(first) = w.first() {
        // The longest name that fits.
        let named = (1..=3.min(w.len())).rev().find_map(|n| Some((n, coin(&w[..n].join(" "))?)));
        if first.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            let mut v: f64 = plain_commas(first).parse().ok()?;
            w = &w[1..];
            // "1.5k", "2 million"; not where the letter begins a currency.
            let times = w.first().and_then(|t| Some(match t.as_str() {
                "k" | "thousand" => 1e3,
                "m" | "mil" | "mio" | "million" => 1e6,
                "b" | "bn" | "billion" => 1e9,
                _ => return None,
            }));
            if let Some(t) = times {
                (v, w) = (v * t, &w[1..]);
            }
            out.push(Part::Number(v));
        } else if let Some((n, code)) = named {
            out.push(Part::Coin(code, n == 1 && !first.chars().any(char::is_alphabetic)));
            w = &w[n..];
        } else if LINKS.contains(&first.as_str()) {
            out.push(Part::Link);
            w = &w[1..];
        } else {
            return None;
        }
    }
    Some(out)
}

/// How much, from which currency and into which, if `q` asks for that.
pub fn asked(q: &str) -> Option<(f64, &'static str, &'static str)> {
    use Part::{Coin, Link, Number};
    let p = parts(q.trim())?;
    let (v, from, to) = match *p.as_slice() {
        // "$100 usd to cad", "usd $100 to cad"
        [Coin(_, true), Number(v), Coin(a, _), Link, Coin(b, _)] | [Coin(a, false), Coin(_, true), Number(v), Link, Coin(b, _)] => (v, a, b),
        [Coin(_, true), Number(v), Coin(a, false), Coin(b, _)] => (v, a, b),
        [Number(v), Coin(_, true), Coin(a, false), Link, Coin(b, _)] => (v, a, b),
        [Number(v), Coin(a, _), Link, Coin(b, _)] | [Coin(a, _), Number(v), Link, Coin(b, _)] => (v, a, b),
        [Number(v), Coin(a, _), Coin(b, _)] => (v, a, b),
        // "$29 cad" is one sum of money; "usd 29 cad" asks for another.
        [Coin(a, weak), Number(v), Coin(b, _)] if !weak || a != "USD" => (v, a, b),
        [Coin(a, _), Link, Coin(b, _)] => (1.0, a, b),
        _ => return None,
    };
    (from != to).then_some((v, from, to))
}

/// Whether a currency is named with an amount or a link: it may become such a question.
pub fn begun(q: &str) -> bool {
    parts(q.trim()).is_some_and(|p| p.len() > 1 && p.iter().any(|p| matches!(p, Part::Coin(..))))
}

/// All codes that are known.
pub fn codes() -> impl Iterator<Item = &'static str> {
    COINS.iter().map(|c| c.0).chain(CODES.split(' '))
}

/// What it comes to. `rate`: how many of it one US dollar is.
pub fn answer(q: &str, rate: impl Fn(&str) -> Option<f64>) -> Option<Answer> {
    let (v, from, to) = asked(q)?;
    let got = v / rate(from).filter(|r| *r > 0.0)? * rate(to)?;
    if !got.is_finite() {
        return None;
    }
    let right = sum(got);
    Some(Answer { asked: q.trim().into(), from: name(from, v), to: name(to, right.parse().unwrap_or(0.0)), left: whole(v), right })
}

fn name(code: &str, v: f64) -> String {
    COINS.iter().find(|c| c.0 == code).map_or(code, |c| if v == 1.0 { c.1 } else { c.2 }).into()
}

/// As it was typed: with cents only where there are some.
fn whole(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { sum(v) }
}

/// Two decimals; three digits of what is less than a cent or so.
fn sum(v: f64) -> String {
    if v != 0.0 && v.abs() < 0.1 {
        let places = (2 - v.abs().log10().floor() as i32).clamp(2, 12) as usize;
        return format!("{v:.places$}").trim_end_matches('0').into();
    }
    format!("{v:.2}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(code: &str) -> Option<f64> {
        Some(match code {
            "USD" => 1.0,
            "CAD" => 1.4,
            "EUR" => 0.8,
            "GBP" => 0.75,
            "JPY" => 150.0,
            "MXN" => 20.0,
            "VND" => 25_000.0,
            _ => return None,
        })
    }

    #[test]
    fn however_it_is_written() {
        for q in ["29 usd to cad", "$29 to cad", "$29usd to cad", "$29 usd in cad", "29$ to cad", "29usd cad", "29 usd cad", "usd 29 cad", "usd 29 to cad", "$29 -> cad", "$29 = cad", "$29=c$", "29 dollars to canadian dollars", "29 bucks in canadian", "US$29 to CA$", "how much is $29 in cad?", "what's 29 usd in cad", "convert 29 US dollars into Canadian dollars", "29.00 USD TO CAD", "$ 29 to cad", "29 $ usd to cad", "usd $29 to cad", "$29 usd cad"] {
            assert_eq!(asked(q), Some((29.0, "USD", "CAD")), "{q}");
        }
        assert_eq!(asked("€50 to yen"), Some((50.0, "EUR", "JPY")));
        assert_eq!(asked("£1,250.50 in euros"), Some((1250.5, "GBP", "EUR")));
        assert_eq!(asked("1.5k eur to usd"), Some((1500.0, "EUR", "USD")));
        assert_eq!(asked("$2 million to pounds"), Some((2e6, "USD", "GBP")));
        assert_eq!(asked("$2m to pounds"), Some((2e6, "USD", "GBP")));
        assert_eq!(asked("c$20 to $"), Some((20.0, "CAD", "USD")));
        assert_eq!(asked("hk$20 to nt$"), Some((20.0, "HKD", "TWD")));
        assert_eq!(asked("$100 cad to usd"), Some((100.0, "CAD", "USD")));
        assert_eq!(asked("€50 usd"), Some((50.0, "EUR", "USD")));
        assert_eq!(asked("usd to cad"), Some((1.0, "USD", "CAD")));
        assert_eq!(asked("100 new zealand dollars to swiss francs"), Some((100.0, "NZD", "CHF")));
        assert_eq!(asked("5000 zmw to usd"), Some((5000.0, "ZMW", "USD")));
        assert_eq!(asked("100 kr in kč"), Some((100.0, "SEK", "CZK")));
    }

    #[test]
    fn other_words_are_left_alone() {
        for q in ["", "$", "29", "29 usd", "$29 cad", "$29", "usd", "usd cad", "29 usd to usd", "29 to cad", "to cad", "29 usd to", "29 usd to ca", "windows 11", "all in one", "real estate", "photos to pdf", "5 pounds to kg", "3 usd to cad to eur", "won", "100 in usd"] {
            assert_eq!(asked(q), None, "{q}");
        }
    }

    #[test]
    fn what_it_comes_to() {
        let says = |q: &str| answer(q, rate).map(|a| format!("{} {} = {} {}", a.left, a.from, a.right, a.to));
        assert_eq!(says("$29 to cad").as_deref(), Some("29 US dollars = 40.60 Canadian dollars"));
        assert_eq!(says("€1 to usd").as_deref(), Some("1 euro = 1.25 US dollars"));
        assert_eq!(says("1 vnd to usd").as_deref(), Some("1 Vietnamese dong = 0.00004 US dollars"));
        assert_eq!(says("9.99 usd to yen").as_deref(), Some("9.99 US dollars = 1498.50 Japanese yen"));
        assert_eq!(says("0 usd to cad").as_deref(), Some("0 US dollars = 0.00 Canadian dollars"));
        // No rate, no answer.
        assert_eq!(says("5 usd to kwd"), None);
    }

    #[test]
    fn no_name_means_two_currencies() {
        let mut all: Vec<&str> = COINS.iter().flat_map(|c| c.3.split('|')).collect();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n);
        assert!(COINS.iter().all(|c| !CODES.contains(c.0)));
    }
}
