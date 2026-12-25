//! `numericalTabs` (Plan 1.4b spec §5.5): the amount, its bounds,
//! `validationType`, `localePolicy`, and the text the tab's `value` is
//! answered as.
//!
//! An amount is a value of the document: no `Debug` here shows one, and an
//! error names the field, never its content.

use std::fmt;
use std::fmt::Write as _;

use super::{OptLen, present};

/// An amount in hundredths.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Amount(pub i64);

impl fmt::Debug for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Amount(..)")
    }
}

/// The smallest amount, and the default `minNumericalValue`: -999999999.99.
pub const MIN_AMOUNT: Amount = Amount(-99_999_999_999);

/// The largest amount, and the default `maxNumericalValue`: 999999999.99.
pub const MAX_AMOUNT: Amount = Amount(99_999_999_999);

/// The names the spec file lists for `currencyPositiveFormat`, `Default`
/// first.
pub const POSITIVE_FORMATS: [&str; 22] = [
    "Default",
    "CSym_1_Comma_234_Comma_567_Period_89",
    "CSym_Space_1_Period_234_Period_567_Comma_89",
    "Leading_1_Period_234_Period_567_Comma_89_Space_CSym",
    "Leading_1_Space_234_Space_567_Comma_89_Space_CSym",
    "CSym_Space_1_Quote_234_Quote_567_Period_89",
    "CSym_1_Comma_234_Comma_567",
    "CSym_Space_12_Comma_34_Comma_567_Period_89",
    "CSym_12_Comma_34_Comma_567_Period_89",
    "CSym_Space_1234_Comma_567_Period_89",
    "Leading_1_Space_234_Space_567_Period_89_Space_CSym",
    "CSym_Space_1_Space_234_Space_567_Comma_89",
    "CSym_Space_1_Space_234_Space_567_Period_89",
    "Leading_1_Space_234_Space_567_Comma_89_CSym",
    "CSym_1_Period_234_Period_567",
    "Leading_1_Comma_234_Comma_567_Period_89_Space_CSym",
    "CSym_Space_1_Comma_234_Comma_567_Period_89",
    "CSym_1_Period_234_Period_567_Comma_89",
    "Leading_1_Quote_234_Quote_567_Period_89_Space_CSym",
    "CSym_1234_Comma_567_Period_89",
    "Leading_1_Period_234_Period_567_Space_CSym",
    "CSym_1_Space_234_Space_567_Comma_89",
];

/// The names the spec file lists for `currencyNegativeFormat`, `Default`
/// first.
pub const NEGATIVE_FORMATS: [&str; 51] = [
    "Default",
    "OPar_CSym_1_Comma_234_Comma_567_Period_89_CPar",
    "Minus_CSym_1_Comma_234_Comma_567_Period_89",
    "Minus_CSym_Space_1_Period_234_Period_567_Comma_89",
    "CSym_Space_Minus_1_Period_234_Period_567_Comma_89",
    "Minus_1_Period_234_Period_567_Comma_89_Space_CSym",
    "OPar_1_Space_234_Space_567_Comma_89_Space_CSym_CPar",
    "Minus_1_Space_234_Space_567_Comma_89_Space_CSym",
    "CSym_Minus_1_Quote_234_Quote_567_Period_89",
    "Minus_CSym_1_Period_234_Period_567_Comma_89",
    "Minus_CSym_1_Comma_234_Comma_567",
    "Minus_CSym_12_Comma_34_Comma_567_Period_89",
    "OPar_CSym_Space_1234_Comma_567_Period_89_CPar",
    "CSym_Space_Minus_12_Comma_34_Comma_567_Period_89",
    "CSym_Minus_12_Comma_34_Comma_567_Period_89",
    "CSym_Space_Minus_1_Space_234_Space_567_Comma_89",
    "CSym_Space_Minus_1_Space_234_Space_567_Period_89",
    "Minus_CSym_Space_1_Space_234_Space_567_Comma_89",
    "Minus_1_Space_234_Space_567_Comma_89_CSym",
    "Minus_1_Space_234_Space_567_Period_89_Space_CSym",
    "OPar_CSym_1_Period_234_Period_567_CPar",
    "OPar_CSym_1_Comma_234_Comma_567_CPar",
    "Minus_1_Comma_234_Comma_567_Period_89_Space_CSym",
    "Minus_CSym_Space_1_Comma_234_Comma_567_Period_89",
    "OPar_CSym_Space_1_Period_234_Period_567_Comma_89_CPar",
    "OPar_CSym_Space_1_Quote_234_Quote_567_Period_89_CPar",
    "OPar_CSym_Space_1_Space_234_Space_567_Comma_89_CPar",
    "OPar_CSym_Space_1_Space_234_Space_567_Period_89_CPar",
    "OPar_CSym_12_Comma_34_Comma_567_Period_89_CPar",
    "OPar_CSym_Space_12_Comma_34_Comma_567_Period_89_CPar",
    "OPar_1_Comma_234_Comma_567_Period_89_Space_CSym_CPar",
    "OPar_1_Period_234_Period_567_Comma_89_Space_CSym_CPar",
    "OPar_1_Space_234_Space_567_Comma_89_CSym_CPar",
    "OPar_1_Space_234_Space_567_Period_89_Space_CSym_CPar",
    "OPar_CSym_Space_1_Comma_234_Comma_567_Period_89_CPar",
    "Minus_CSym_1_Period_234_Period_567",
    "Minus_CSym_Space_1_Quote_234_Quote_567_Period_89",
    "Minus_CSym_Space_1_Space_234_Space_567_Period_89",
    "CSym_Minus_1_Comma_234_Comma_567",
    "CSym_Minus_1_Period_234_Period_567",
    "CSym_Space_Minus_1_Quote_234_Quote_567_Period_89",
    "CSym_Space_Minus_1_Comma_234_Comma_567_Period_89",
    "Minus_CSym_Space_12_Comma_34_Comma_567_Period_89",
    "Minus_1_Period_234_Period_567_Space_CSym",
    "CSym_Minus_1_Space_234_Space_567_Comma_89",
    "Minus_1_Quote_234_Quote_567_Period_89_Space_CSym",
    "CSym_1_Comma_234_Comma_567_Period_89_Minus",
    "CSym_Minus_1_Period_234_Period_567_Comma_89",
    "OPar_CSym_1_Period_234_Period_567_Comma_89_CPar",
    "Minus_CSym_1234_Comma_567_Period_89",
    "Minus_CSym_1_Space_234_Space_567_Comma_89",
];

/// The ISO 4217 codes the spec file lists for `currencyCode`.
pub const CURRENCY_CODES: [&str; 179] = [
    "AED", "AFN", "ALL", "AMD", "ANG", "AOA", "ARS", "AUD", "AWG", "AZN", "BAM", "BBD", "BDT",
    "BGN", "BHD", "BIF", "BMD", "BND", "BOB", "BOV", "BRL", "BSD", "BTN", "BWP", "BYN", "BYR",
    "BZD", "CAD", "CDF", "CHE", "CHF", "CHW", "CLF", "CLP", "CNY", "COP", "COU", "CRC", "CUC",
    "CUP", "CVE", "CZK", "DJF", "DKK", "DOP", "DZD", "EGP", "ERN", "ETB", "EUR", "FJD", "FKP",
    "GBP", "GEL", "GHS", "GIP", "GMD", "GNF", "GTQ", "GYD", "HKD", "HNL", "HRK", "HTG", "HUF",
    "IDR", "ILS", "INR", "IQD", "IRR", "ISK", "JMD", "JOD", "JPY", "KES", "KGS", "KHR", "KMF",
    "KPW", "KRW", "KWD", "KYD", "KZT", "LAK", "LBP", "LKR", "LRD", "LSL", "LYD", "MAD", "MDL",
    "MGA", "MKD", "MMK", "MNT", "MOP", "MRO", "MUR", "MVR", "MWK", "MXN", "MXV", "MYR", "MZN",
    "NAD", "NGN", "NIO", "NOK", "NPR", "NZD", "OMR", "PAB", "PEN", "PGK", "PHP", "PKR", "PLN",
    "PYG", "QAR", "RON", "RSD", "RUB", "RWF", "SAR", "SBD", "SCR", "SDG", "SEK", "SGD", "SHP",
    "SLL", "SOS", "SRD", "SSP", "STD", "SVC", "SYP", "SZL", "THB", "TJS", "TMT", "TND", "TOP",
    "TRY", "TTD", "TWD", "TZS", "UAH", "UGX", "USD", "USN", "UYI", "UYU", "UZS", "VEF", "VND",
    "VUV", "WST", "XAF", "XAG", "XAU", "XBA", "XBB", "XBC", "XBD", "XCD", "XDR", "XOF", "XPD",
    "XPF", "XPT", "XSU", "XTS", "XUA", "XXX", "YER", "ZAR", "ZMW", "ZWL",
];

/// The formats of the `en` row, which also stands in for every culture
/// but `fr` (D-0145).
const EN_POSITIVE: &str = "CSym_1_Comma_234_Comma_567_Period_89";
const EN_NEGATIVE: &str = "OPar_CSym_1_Comma_234_Comma_567_Period_89_CPar";

/// The formats of the `fr` row (D-0145).
const FR_POSITIVE: &str = "Leading_1_Space_234_Space_567_Period_89_Space_CSym";
const FR_NEGATIVE: &str = "Minus_1_Space_234_Space_567_Period_89_Space_CSym";

/// The field names an error may name, below the tab.
const NUMERICAL_VALUE: &str = "numericalValue";
const MIN_VALUE: &str = "minNumericalValue";
const MAX_VALUE: &str = "maxNumericalValue";
const VALIDATION_TYPE: &str = "validationType";
const CURRENCY_CODE: &str = "localePolicy.currencyCode";
const POSITIVE_FORMAT: &str = "localePolicy.currencyPositiveFormat";
const NEGATIVE_FORMAT: &str = "localePolicy.currencyNegativeFormat";

/// Why a numerical tab was refused (`INVALID_REQUEST_PARAMETER`).
#[derive(thiserror::Error, Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumericalError {
    /// A text that is not an amount of the accepted shape.
    #[error("not an amount")]
    NotAnAmount,
    /// The named field, below the tab, is not valid.
    #[error("{0} is not valid")]
    Invalid(&'static str),
}

impl NumericalError {
    /// The field the error names, below the tab.
    pub fn field(self) -> &'static str {
        match self {
            Self::NotAnAmount => NUMERICAL_VALUE,
            Self::Invalid(field) => field,
        }
    }
}

/// `validationType`: `number` (the default) or `currency`, in any case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValidationType {
    #[default]
    Number,
    Currency,
}

impl ValidationType {
    /// The type with this name, in any ASCII case.
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "number" => Some(Self::Number),
            "currency" => Some(Self::Currency),
            _ => None,
        }
    }

    /// The name as the spec file lists it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Currency => "currency",
        }
    }
}

/// The fields of `localePolicy` that change a numerical value's text. Its
/// other fields (`addressFormat`, `dateFormat` …) are accepted and ignored.
/// As sent, or, in a [`Numerical`], as checked: codes and format names in
/// the spec file's spelling.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LocalePolicy {
    /// `cultureName`.
    pub culture: Option<String>,
    /// `currencyCode`.
    pub currency_code: Option<String>,
    /// `currencyPositiveFormat`.
    pub positive: Option<String>,
    /// `currencyNegativeFormat`.
    pub negative: Option<String>,
    /// `useLongCurrencyFormat`.
    pub long_currency: bool,
}

impl fmt::Debug for LocalePolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalePolicy")
            .field("culture", &OptLen(&self.culture))
            .field("currency_code", &OptLen(&self.currency_code))
            .field("positive", &OptLen(&self.positive))
            .field("negative", &OptLen(&self.negative))
            .field("long_currency", &self.long_currency)
            .finish()
    }
}

/// The numerical fields of a tab, as the request gave them.
#[derive(Clone, Default)]
pub struct NumericalInput {
    pub numerical_value: Option<String>,
    pub min_numerical_value: Option<String>,
    pub max_numerical_value: Option<String>,
    pub validation_type: Option<String>,
    pub locale_policy: LocalePolicy,
}

impl fmt::Debug for NumericalInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NumericalInput")
            .field("numerical_value", &OptLen(&self.numerical_value))
            .field("min_numerical_value", &OptLen(&self.min_numerical_value))
            .field("max_numerical_value", &OptLen(&self.max_numerical_value))
            .field("validation_type", &OptLen(&self.validation_type))
            .field("locale_policy", &self.locale_policy)
            .finish()
    }
}

/// A checked numerical tab: the amount, its bounds, its type, the policy
/// as checked, and what the policy resolves to (the culture's defaults
/// where a field is missing or `Default`).
#[derive(Clone, PartialEq, Eq)]
pub struct Numerical {
    /// `numericalValue`; `None` when none was sent.
    pub value: Option<Amount>,
    pub min: Amount,
    pub max: Amount,
    pub validation_type: ValidationType,
    pub policy: LocalePolicy,
    /// The currency code in force.
    pub currency_code: &'static str,
    /// The positive format in force (never `Default`).
    pub positive_format: &'static str,
    /// The negative format in force (never `Default`).
    pub negative_format: &'static str,
}

impl fmt::Debug for Numerical {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Numerical")
            .field("value", &self.value)
            .field("min", &self.min)
            .field("max", &self.max)
            .field("validation_type", &self.validation_type)
            .field("policy", &self.policy)
            .field("currency_code", &self.currency_code)
            .field("positive_format", &self.positive_format)
            .field("negative_format", &self.negative_format)
            .finish()
    }
}

/// Reads an amount: an optional `-`, digits plain or in comma groups of
/// three, and an optional `.` with one or two digits (spec §5.5).
pub fn parse_amount(s: &str) -> Result<Amount, NumericalError> {
    amount(s).ok_or(NumericalError::NotAnAmount)
}

fn amount(s: &str) -> Option<Amount> {
    let (negative, rest) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (whole, fraction) = match rest.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (rest, None),
    };
    fn digits(p: &str) -> bool {
        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())
    }
    let groups: Vec<&str> = whole.split(',').collect();
    let (&first, others) = groups.split_first()?;
    if !digits(first) {
        return None;
    }
    let bad_group = |g: &&str| g.len() != 3 || !digits(g);
    if !others.is_empty() && (first.len() > 3 || others.iter().any(bad_group)) {
        return None;
    }
    let mut units: i64 = 0;
    for b in groups.iter().flat_map(|g| g.bytes()) {
        units = units.checked_mul(10)?.checked_add(i64::from(b - b'0'))?;
    }
    let cents = match fraction {
        None => 0,
        Some(f) if (1..=2).contains(&f.len()) && digits(f) => {
            let mut cents = 0;
            for (i, b) in f.bytes().enumerate() {
                let place = if i == 0 { 10 } else { 1 };
                cents += i64::from(b - b'0') * place;
            }
            cents
        }
        Some(_) => return None,
    };
    let total = units.checked_mul(100)?.checked_add(cents)?;
    Some(Amount(if negative { -total } else { total }))
}

/// Checks the numerical fields of a tab (spec §5.5): the bounds within
/// [`MIN_AMOUNT`] and [`MAX_AMOUNT`] and not crossed, the value within the
/// bounds, `validationType`, the currency code, the two formats and that
/// they agree on their separators.
pub fn check_numerical(input: &NumericalInput) -> Result<Numerical, NumericalError> {
    let outer = MIN_AMOUNT..=MAX_AMOUNT;
    let bound = |raw: &Option<String>, default: Amount, field: &'static str| match present(raw) {
        None => Ok(default),
        Some(s) => amount(s)
            .filter(|a| outer.contains(a))
            .ok_or(NumericalError::Invalid(field)),
    };
    let min = bound(&input.min_numerical_value, MIN_AMOUNT, MIN_VALUE)?;
    let max = bound(&input.max_numerical_value, MAX_AMOUNT, MAX_VALUE)?;
    if min > max {
        return Err(NumericalError::Invalid(MIN_VALUE));
    }
    let value = match present(&input.numerical_value) {
        None => None,
        Some(s) => Some(
            amount(s)
                .filter(|a| (min..=max).contains(a))
                .ok_or(NumericalError::Invalid(NUMERICAL_VALUE))?,
        ),
    };
    let validation_type = match present(&input.validation_type).map(ValidationType::parse) {
        None => ValidationType::default(),
        Some(Some(t)) => t,
        Some(None) => return Err(NumericalError::Invalid(VALIDATION_TYPE)),
    };

    let sent = &input.locale_policy;
    let culture = present(&sent.culture);
    let fr = culture.is_some_and(|c| c.eq_ignore_ascii_case("fr"));
    let (culture_positive, culture_negative, culture_code) = if fr {
        (FR_POSITIVE, FR_NEGATIVE, "EUR")
    } else {
        (EN_POSITIVE, EN_NEGATIVE, "USD")
    };
    let code = listed(&sent.currency_code, &CURRENCY_CODES, CURRENCY_CODE)?;
    let positive = listed(&sent.positive, &POSITIVE_FORMATS, POSITIVE_FORMAT)?;
    let negative = listed(&sent.negative, &NEGATIVE_FORMATS, NEGATIVE_FORMAT)?;
    let explicit = |name: Option<&'static str>| name.filter(|n| *n != "Default");
    let positive_format = explicit(positive).unwrap_or(culture_positive);
    let negative_format = explicit(negative).unwrap_or(culture_negative);
    if !agree(positive_format, negative_format) {
        // Name the format the caller set; the negative one when both are.
        let field = if explicit(negative).is_none() && explicit(positive).is_some() {
            POSITIVE_FORMAT
        } else {
            NEGATIVE_FORMAT
        };
        return Err(NumericalError::Invalid(field));
    }

    Ok(Numerical {
        value,
        min,
        max,
        validation_type,
        policy: LocalePolicy {
            culture: culture.map(str::to_owned),
            currency_code: code.map(str::to_owned),
            positive: positive.map(str::to_owned),
            negative: negative.map(str::to_owned),
            long_currency: sent.long_currency,
        },
        currency_code: code.unwrap_or(culture_code),
        positive_format,
        negative_format,
    })
}

/// A sent name of a list, in any ASCII case, as the list spells it;
/// `None` when not sent.
fn listed(
    raw: &Option<String>,
    list: &[&'static str],
    field: &'static str,
) -> Result<Option<&'static str>, NumericalError> {
    match present(raw) {
        None => Ok(None),
        Some(s) => list
            .iter()
            .copied()
            .find(|name| name.eq_ignore_ascii_case(s))
            .map(Some)
            .ok_or(NumericalError::Invalid(field)),
    }
}

/// Whether two formats agree: each separator is the same in both where
/// both name one (plan reading 12).
fn agree(a: &'static str, b: &'static str) -> bool {
    let (a, b) = (layout(a), layout(b));
    let same = |x: Option<&str>, y: Option<&str>| x.zip(y).is_none_or(|(x, y)| x == y);
    same(a.thousands, b.thousands) && same(a.decimal, b.decimal)
}

/// The text a numerical tab's `value` is answered as: the amount in the
/// format in force for its sign, with the currency symbol for `currency`
/// (and the code after a space, with `useLongCurrencyFormat`), without the
/// symbol and a space next to it for `number`. Empty when no amount was
/// sent.
pub fn display(n: &Numerical) -> String {
    let Some(value) = n.value else {
        return String::new();
    };
    let format = if value.0 < 0 {
        n.negative_format
    } else {
        n.positive_format
    };
    let mut l = layout(format);
    let currency = n.validation_type == ValidationType::Currency;
    if !currency {
        l.drop_symbol();
    }
    let mut out = render(&l, value.0.unsigned_abs(), symbol(n.currency_code));
    if currency && n.policy.long_currency {
        out.push(' ');
        out.push_str(n.currency_code);
    }
    out
}

/// An amount as it is stored and answered as `numericalValue`: comma
/// thousands separators and two decimals, whatever the locale
/// (`-50,000.00`).
pub fn stored_text(a: Amount) -> String {
    let mut l = layout(EN_POSITIVE);
    l.drop_symbol();
    let text = render(&l, a.0.unsigned_abs(), "");
    if a.0 < 0 { format!("-{text}") } else { text }
}

/// The symbol of a currency code: `$`, `€`, `£`, `¥` for four codes, the
/// code itself for any other.
fn symbol(code: &'static str) -> &'static str {
    match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        other => other,
    }
}

/// A format name read as its layout: the tokens before and after the
/// number, the separators, and the group sizes.
struct Layout {
    before: Vec<&'static str>,
    after: Vec<&'static str>,
    /// The token of the thousands separator, if the number is grouped.
    thousands: Option<&'static str>,
    /// The token of the decimal separator; `None` shows no decimals.
    decimal: Option<&'static str>,
    /// The size of the last group of the whole part.
    last: usize,
    /// The size of every group before it; `None`: one group takes the rest.
    repeat: Option<usize>,
}

impl Layout {
    /// Leaves out the currency symbol and a space next to it.
    fn drop_symbol(&mut self) {
        for tokens in [&mut self.before, &mut self.after] {
            let Some(i) = tokens.iter().position(|t| *t == "CSym") else {
                continue;
            };
            tokens.remove(i);
            if tokens.get(i) == Some(&"Space") {
                tokens.remove(i);
            } else if i > 0 && tokens[i - 1] == "Space" {
                tokens.remove(i - 1);
            }
        }
    }
}

/// Reads a format name. Digit tokens are the groups of the number; the
/// tokens between them its separators. A last group `89` after another
/// group is the decimal part. With three or more whole groups the last
/// one's size is the last group's and the one before it repeats; with two,
/// the leading group takes every remaining digit.
fn layout(format: &'static str) -> Layout {
    let tokens: Vec<&'static str> = format.split('_').collect();
    let is_group = |t: &&str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let (Some(first), Some(last)) = (
        tokens.iter().position(is_group),
        tokens.iter().rposition(is_group),
    ) else {
        return Layout {
            before: tokens,
            after: Vec::new(),
            thousands: None,
            decimal: None,
            last: 0,
            repeat: None,
        };
    };
    let number = &tokens[first..=last];
    let mut groups: Vec<&str> = number.iter().step_by(2).copied().collect();
    let separators: Vec<&'static str> = number.iter().skip(1).step_by(2).copied().collect();
    let decimal = if groups.len() >= 2 && groups.last() == Some(&"89") {
        groups.pop();
        separators.last().copied()
    } else {
        None
    };
    let n = groups.len();
    let thousands = if n >= 2 {
        separators.first().copied()
    } else {
        None
    };
    Layout {
        before: tokens[..first].to_vec(),
        after: tokens[last + 1..].to_vec(),
        thousands,
        decimal,
        last: if n >= 2 { groups[n - 1].len() } else { 0 },
        repeat: if n >= 3 {
            Some(groups[n - 2].len())
        } else {
            None
        },
    }
}

/// Writes an amount (in hundredths, without its sign) in a layout. Without
/// a decimal part the amount is rounded half away from zero.
fn render(layout: &Layout, hundredths: u64, symbol: &str) -> String {
    let mut out = String::new();
    for t in &layout.before {
        out.push_str(literal(t, symbol));
    }
    match layout.decimal {
        Some(decimal) => {
            out.push_str(&grouped(hundredths / 100, layout));
            out.push_str(separator(decimal));
            // Writing to a `String` cannot fail.
            let _ = write!(out, "{:02}", hundredths % 100);
        }
        None => out.push_str(&grouped(hundredths.saturating_add(50) / 100, layout)),
    }
    for t in &layout.after {
        out.push_str(literal(t, symbol));
    }
    out
}

/// The whole part with the layout's thousands separators.
fn grouped(whole: u64, layout: &Layout) -> String {
    let digits = whole.to_string();
    let Some(sep) = layout.thousands.map(separator) else {
        return digits;
    };
    let mut parts = Vec::new();
    let mut rest = digits.as_str();
    let mut size = layout.last;
    loop {
        if rest.len() <= size || size == 0 {
            parts.push(rest);
            break;
        }
        let (head, tail) = rest.split_at(rest.len() - size);
        parts.push(tail);
        rest = head;
        match layout.repeat {
            Some(r) => size = r,
            None => {
                parts.push(rest);
                break;
            }
        }
    }
    parts.reverse();
    parts.join(sep)
}

/// The text of a token before or after the number.
fn literal<'a>(token: &str, symbol: &'a str) -> &'a str {
    match token {
        "CSym" => symbol,
        "Space" => " ",
        "Minus" => "-",
        "OPar" => "(",
        "CPar" => ")",
        // `Leading` only marks a symbol that follows the number.
        _ => "",
    }
}

/// The text of a separator token.
fn separator(token: &str) -> &'static str {
    match token {
        "Comma" => ",",
        "Period" => ".",
        "Quote" => "'",
        "Space" => " ",
        _ => "",
    }
}
