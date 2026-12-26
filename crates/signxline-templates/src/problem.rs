#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Invalid,
    Unknown,
    Duplicate,
    Limit,
    Reference,
    Newer,
    Missing,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Unknown => "unknown",
            Self::Duplicate => "duplicate",
            Self::Limit => "limit",
            Self::Reference => "reference",
            Self::Newer => "newer",
            Self::Missing => "missing",
        }
    }
}

#[derive(Debug)]
pub struct Problem {
    pub place: String,
    pub code: Code,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Problems {
    pub first: Vec<Problem>,
    pub more: usize,
}

impl Problems {
    pub(crate) fn add(&mut self, path: &str, code: Code, msg: &str) {
        if self.first.len() < 100 {
            self.first.push(Problem {
                place: path.into(),
                code,
                text: msg.into(),
            })
        } else {
            self.more += 1
        }
    }
    pub(crate) fn result(self) -> Result<(), Self> {
        if self.first.is_empty() {
            Ok(())
        } else {
            Err(self)
        }
    }
}

pub(crate) fn child(path: &str, key: &str) -> String {
    format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"))
}

// JSON maps may sort their keys. Retain source positions so even the cutoff
// at 100 refers to the first errors in the file.
#[derive(Default)]
pub(crate) struct Diagnostics {
    positions: std::collections::BTreeMap<String, usize>,
    problems: Problems,
}

impl Diagnostics {
    pub fn record(&mut self, path: &str) {
        let position = self.positions.len();
        self.positions.entry(path.to_owned()).or_insert(position);
    }

    fn position(&self, mut path: &str) -> usize {
        while !path.is_empty() {
            if let Some(n) = self.positions.get(path) {
                return *n;
            }
            let Some((parent, _)) = path.rsplit_once('/') else {
                break;
            };
            path = parent;
        }
        0
    }

    pub fn add(&mut self, path: &str, code: Code, msg: &str) {
        let position = self.position(path);
        let index = self
            .problems
            .first
            .partition_point(|p| self.position(&p.place) <= position);
        if self.problems.first.len() == 100 {
            self.problems.more += 1;
            if index == 100 {
                return;
            }
            self.problems.first.pop();
        }
        self.problems.first.insert(
            index,
            Problem {
                place: path.into(),
                code,
                text: msg.into(),
            },
        );
    }

    pub fn take_result(&mut self) -> Result<(), Problems> {
        std::mem::take(&mut self.problems).result()
    }
}
