use crate::{Code, Problems, Template, Variable, VariableType, parse::safe};
use std::collections::BTreeMap;
use time::Date;

pub type Values = BTreeMap<String, String>;

impl Template {
    pub(crate) fn resolve(&self, given: &Values, draft: bool) -> Result<Values, Problems> {
        let mut e = Problems::default();
        let mut result = Values::new();
        let mut remaining = 1024 * 1024usize;
        for name in given.keys() {
            if !self.variables().iter().any(|v| &v.id == name) {
                e.add(name, Code::Unknown, "This variable is not declared.")
            }
        }
        for v in self.variables() {
            let raw = given
                .get(&v.id)
                .filter(|s| !s.is_empty())
                .or(v.default.as_ref())
                .map_or("", String::as_str);
            let Some(left) = remaining.checked_sub(raw.len()) else {
                e.add(&v.id, Code::Limit, "Values exceed 1 MiB.");
                break;
            };
            remaining = left;
            let value = if raw.is_empty() {
                if draft {
                    format!("[{}]", v.label)
                } else {
                    if v.required {
                        e.add(&v.id, Code::Missing, "Supply a value for this field.")
                    }
                    String::new()
                }
            } else if raw.chars().count() > 10000 {
                e.add(&v.id, Code::Limit, "Use at most 10,000 characters.");
                continue;
            } else if let Some(value) = v.display(raw) {
                value
            } else {
                e.add(&v.id, Code::Invalid, "This value does not fit the field.");
                continue;
            };
            result.insert(v.id.clone(), value);
        }
        e.result()?;
        Ok(result)
    }
}

impl Variable {
    pub(crate) fn display(&self, s: &str) -> Option<String> {
        if !safe(s, self.kind == VariableType::Multiline) {
            return None;
        }
        match self.kind {
            VariableType::Date => date(s, self.format.as_deref().unwrap_or("YYYY-MM-DD")),
            VariableType::Number => number(s, self.format.as_deref() == Some("grouped")),
            VariableType::Choice => self.options.iter().find(|x| *x == s).cloned(),
            VariableType::Text => Some(s.into()),
            VariableType::Multiline => Some(s.replace("\r\n", "\n").replace('\r', "\n")),
        }
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn number(s: &str, grouped: bool) -> Option<String> {
    let unsigned = s.strip_prefix(['+', '-']).unwrap_or(s);
    let whole = if let Some((w, f)) = unsigned.split_once('.') {
        if !digits(f) {
            return None;
        }
        w
    } else {
        unsigned
    };
    if !digits(whole) {
        return None;
    }
    if !grouped {
        return Some(s.into());
    }
    let mut out = s[..s.len() - unsigned.len()].to_owned();
    for (i, c) in whole.char_indices() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',')
        }
        out.push(c)
    }
    out.push_str(&unsigned[whole.len()..]);
    Some(out)
}

fn date(s: &str, fmt: &str) -> Option<String> {
    let (y, md) = s.split_once('-')?;
    let (m, d) = md.split_once('-')?;
    if y.len() != 4
        || m.len() != 2
        || d.len() != 2
        || y == "0000"
        || ![y, m, d].into_iter().all(digits)
    {
        return None;
    }
    let date = Date::from_calendar_date(
        y.parse().ok()?,
        m.parse::<u8>().ok()?.try_into().ok()?,
        d.parse().ok()?,
    )
    .ok()?;
    Some(match fmt {
        "MM/DD/YYYY" => format!("{m}/{d}/{y}"),
        "DD/MM/YYYY" => format!("{d}/{m}/{y}"),
        "DD.MM.YYYY" => format!("{d}.{m}.{y}"),
        "MMMM D, YYYY" => format!("{} {}, {y}", date.month(), date.day()),
        "D MMMM YYYY" => format!("{} {} {y}", date.day(), date.month()),
        _ => s.into(),
    })
}
