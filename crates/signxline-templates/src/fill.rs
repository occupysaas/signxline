use crate::*;
use serde::{Deserialize, Serialize};

pub type FilledBlock = Block<FilledInline>;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum FilledInline {
    Text { text: String, marks: Marks },
    Spot { attrs: Spot },
    HardBreak,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filled {
    #[serde(deserialize_with = "version")]
    version: u8,
    pub title: String,
    pub language: String,
    pub page: Page,
    pub footer: Footer,
    pub roles: Vec<Role>,
    pub body: Vec<FilledBlock>,
}

fn version<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    match u8::deserialize(d)? {
        1 => Ok(1),
        _ => Err(serde::de::Error::custom(
            "Unsupported filled document version.",
        )),
    }
}

#[derive(Debug, PartialEq)]
pub struct Draft {
    pub title: String,
    pub language: String,
    pub page: Page,
    pub footer: Footer,
    pub roles: Vec<Role>,
    pub body: Vec<FilledBlock>,
}

impl Template {
    /// Resolve the document for sending. Every required field needs a value.
    pub fn fill(&self, values: &Values) -> Result<Filled, Problems> {
        Ok(Filled {
            version: 1,
            title: self.title().into(),
            language: self.language().into(),
            page: self.page().clone(),
            footer: self.footer().clone(),
            roles: self.roles().to_vec(),
            body: self.expand(values, false)?,
        })
    }

    /// Show missing fields as bracketed labels, even for optional variables.
    pub fn preview(&self, values: &Values) -> Result<Draft, Problems> {
        Ok(Draft {
            title: self.title().into(),
            language: self.language().into(),
            page: self.page().clone(),
            footer: self.footer().clone(),
            roles: self.roles().to_vec(),
            body: self.expand(values, true)?,
        })
    }

    fn expand(&self, given: &Values, draft: bool) -> Result<Vec<FilledBlock>, Problems> {
        let values = self.resolve(given, draft)?;
        // Charge each occurrence before copying any of the resolved text.
        let mut remaining = 2 * 1024 * 1024usize;
        if let Err(id) = charge(self.body(), &values, &mut remaining) {
            let mut e = Problems::default();
            e.add(id, Code::Limit, "The filled text exceeds 2 MiB.");
            return Err(e);
        }
        Ok(blocks(self.body(), &values))
    }
}

fn charge<'a>(body: &'a [Block], values: &Values, left: &mut usize) -> Result<(), &'a str> {
    use Block::*;
    for b in body {
        match b {
            Paragraph { content, .. } | Heading { content, .. } => {
                for inline in content {
                    let (n, id) = match inline {
                        Inline::Text { text, .. } => (text.len(), "/body"),
                        Inline::Variable { attrs, .. } => (
                            values.get(&attrs.id).map_or(0, String::len),
                            attrs.id.as_str(),
                        ),
                        _ => continue,
                    };
                    *left = left.checked_sub(n).ok_or(id)?;
                }
            }
            BulletList { content }
            | OrderedList { content, .. }
            | ListItem { content }
            | Table { content }
            | TableRow { content }
            | TableHeader { content, .. }
            | TableCell { content, .. }
            | KeepTogether { content } => charge(content, values, left)?,
            PageBreak | HorizontalRule => (),
        }
    }
    Ok(())
}

fn inlines(src: &[Inline], values: &Values) -> Vec<FilledInline> {
    let mut out = vec![];
    for i in src {
        match i {
            Inline::Text { text, marks } => out.push(FilledInline::Text {
                text: text.clone(),
                marks: marks.clone(),
            }),
            Inline::HardBreak => out.push(FilledInline::HardBreak),
            Inline::Spot { attrs } => out.push(FilledInline::Spot {
                attrs: attrs.clone(),
            }),
            Inline::Variable { attrs, marks } => {
                let value = values.get(&attrs.id).map_or("", String::as_str);
                for (i, text) in value.split('\n').enumerate() {
                    if i > 0 {
                        out.push(FilledInline::HardBreak)
                    }
                    if !text.is_empty() {
                        out.push(FilledInline::Text {
                            text: text.into(),
                            marks: marks.clone(),
                        })
                    }
                }
            }
        }
    }
    out
}

fn blocks(src: &[Block], values: &Values) -> Vec<FilledBlock> {
    use Block::*;
    src.iter()
        .map(|b| match b {
            Paragraph { content, attrs } => Paragraph {
                content: inlines(content, values),
                attrs: attrs.clone(),
            },
            Heading { content, attrs } => Heading {
                content: inlines(content, values),
                attrs: attrs.clone(),
            },
            BulletList { content } => BulletList {
                content: blocks(content, values),
            },
            OrderedList { content, attrs } => OrderedList {
                content: blocks(content, values),
                attrs: attrs.clone(),
            },
            ListItem { content } => ListItem {
                content: blocks(content, values),
            },
            Table { content } => Table {
                content: blocks(content, values),
            },
            TableRow { content } => TableRow {
                content: blocks(content, values),
            },
            TableHeader { content, attrs } => TableHeader {
                content: blocks(content, values),
                attrs: attrs.clone(),
            },
            TableCell { content, attrs } => TableCell {
                content: blocks(content, values),
                attrs: attrs.clone(),
            },
            KeepTogether { content } => KeepTogether {
                content: blocks(content, values),
            },
            PageBreak => PageBreak,
            HorizontalRule => HorizontalRule,
        })
        .collect()
}
