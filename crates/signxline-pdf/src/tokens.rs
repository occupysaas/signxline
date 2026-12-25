//! Reads content by the letter of the standard, and refuses what viewers take apart in
//! different ways. hayro reads `-EMC` as a number and the operator that ends marked content.
//! Ghostscript finds no such operator there, and hides all that follows.

use hayro_syntax::content::Instruction;
use hayro_syntax::object as syntax;

use crate::colors::Spaces;
use crate::rewrite::{is_default_space, require};
use crate::{PdfError, inline};

/// The operands of each operator of ISO 32000-1: a number `n`, a name `/`, a string `(`, a
/// list `[`, properties `<`, or the parts of a colour `c`, perhaps with a pattern `p`. `None`
/// for all other operators, also where the content says that viewers may ignore them.
fn operands_of(operator: &[u8]) -> Option<&'static [u8]> {
    Some(match operator {
        b"b" | b"B" | b"b*" | b"B*" | b"BI" | b"BT" | b"BX" | b"EMC" | b"ET" | b"EX" | b"f"
        | b"F" | b"f*" | b"h" | b"n" | b"q" | b"Q" | b"s" | b"S" | b"T*" | b"W" | b"W*" => b"",
        b"G" | b"g" | b"i" | b"j" | b"J" | b"M" | b"Tc" | b"TL" | b"Tr" | b"Ts" | b"Tw" | b"Tz"
        | b"w" => b"n",
        b"d0" | b"l" | b"m" | b"Td" | b"TD" => b"nn",
        b"RG" | b"rg" => b"nnn",
        b"K" | b"k" | b"re" | b"v" | b"y" => b"nnnn",
        b"c" | b"cm" | b"d1" | b"Tm" => b"nnnnnn",
        b"BMC" | b"CS" | b"cs" | b"Do" | b"gs" | b"MP" | b"ri" | b"sh" => b"/",
        b"BDC" | b"DP" => b"/<",
        b"Tf" => b"/n",
        b"Tj" | b"'" => b"(",
        b"\"" => b"nn(",
        b"TJ" => b"[",
        b"d" => b"[n",
        b"SC" | b"sc" => b"c",
        b"SCN" | b"scn" => b"p",
        _ => return None,
    })
}

/// Whether an operator has its operands. Poppler stops reading at one with too few, and hayro
/// at a path with wrong ones. All viewers take the last ones if there are more.
fn has_operands(found: &Instruction<'_, '_>, needed: &[u8]) -> bool {
    use syntax::Object::{Array, Dict, Name, Number, String};
    let count = found.operands().count();
    if let [kind @ (b'c' | b'p')] = needed {
        let is_part = |(at, object): (usize, &syntax::Object<'_>)| match object {
            Number(_) => true,
            Name(_) => *kind == b'p' && at + 1 == count,
            _ => false,
        };
        return count > 0 && found.operands().enumerate().all(is_part);
    }
    let is_right = |(kind, object): (&u8, &syntax::Object<'_>)| {
        matches!(
            (kind, object),
            (b'n', Number(_))
                | (b'/', Name(_))
                | (b'(', String(_))
                | (b'[', Array(_))
                | (b'<', Name(_) | Dict(_))
        )
    };
    let extra = count.checked_sub(needed.len());
    extra.is_some_and(|extra| {
        needed
            .iter()
            .zip(found.operands().skip(extra))
            .all(is_right)
    })
}

pub(crate) struct Tokens<'a> {
    content: &'a [u8],
    at: usize,
    /// How many operands the last word had.
    operands: usize,
    /// An operator that isn't in the standard, and shows where the content ends.
    end: &'static [u8],
    /// Where two streams are joined, in order.
    gaps: &'a [usize],
}

impl<'a> Tokens<'a> {
    pub(crate) fn new(content: &'a [u8], end: &'static [u8], gaps: &'a [usize]) -> Self {
        Tokens {
            content,
            at: 0,
            operands: 0,
            end,
            gaps,
        }
    }

    /// The next operator, which must be the one that hayro has found, with its operands.
    pub(crate) fn expect(&mut self, found: &Instruction<'_, '_>) -> Result<(), PdfError> {
        let operator: &[u8] = found.operator;
        require(self.next_word()? == Some(operator))?;
        if operator == self.end {
            return Ok(());
        }
        let needed = operands_of(operator).ok_or(PdfError::CannotRewrite)?;
        require(has_operands(found, needed))?;
        // `flatten` removes these, and viewers show different colours then.
        let space = found.operands().last();
        let is_default =
            matches!(space, Some(syntax::Object::Name(name)) if is_default_space(name));
        require(!(is_default && matches!(operator, b"cs" | b"CS")))
    }

    /// Whether nothing is left.
    pub(crate) fn is_at_end(&mut self) -> Result<bool, PdfError> {
        Ok(self.next_word()?.is_none())
    }

    /// Goes to the end of an inline image, after its `BI`. What is decompressed to find it
    /// counts towards what is `left`.
    pub(crate) fn skip_image(
        &mut self,
        image: &syntax::Stream<'_>,
        spaces: Option<&mut Spaces<'_>>,
        left: &mut usize,
    ) -> Result<(), PdfError> {
        require(self.next_word()? == Some(b"ID"))?;
        let operands = self.operands;
        // One white space, and then the data.
        let has_two = self.content[self.at..].starts_with(b"\r\n");
        let start = self.at + if has_two { 2 } else { 1 };
        let data = image.raw_data();
        let end = start + data.len();
        require(self.content.get(end..end + 2) == Some(b"EI"))?;
        self.at = end + 2;
        require(self.peek().is_none_or(is_white_space))?;
        require(inline::is_certain(
            image.dict(),
            operands,
            has_two,
            &data,
            spaces,
            left,
        )?)
    }

    fn peek(&self) -> Option<u8> {
        self.content.get(self.at).copied()
    }

    /// The next word that isn't an operand.
    fn next_word(&mut self) -> Result<Option<&'a [u8]>, PdfError> {
        let mut open: Vec<u8> = Vec::new();
        self.operands = 0;
        while let Some(byte) = self.peek() {
            let start = self.at;
            let is_outside = open.is_empty();
            self.at += 1;
            match byte {
                _ if is_white_space(byte) => continue,
                b'%' => {
                    self.skip_while(|byte| !matches!(byte, b'\r' | b'\n'));
                    require(!self.hides_content(start))?;
                    continue;
                }
                b'(' => self.skip_string()?,
                b'/' => self.skip_while(is_regular),
                b'[' => open.push(byte),
                b']' => require(open.pop() == Some(b'['))?,
                b'<' if self.peek() == Some(b'<') => {
                    self.at += 1;
                    open.push(byte);
                }
                b'<' => {
                    self.skip_while(|byte| byte.is_ascii_hexdigit() || is_white_space(byte));
                    require(self.peek() == Some(b'>'))?;
                    self.at += 1;
                }
                b'>' => {
                    require(self.peek() == Some(b'>') && open.pop() == Some(b'<'))?;
                    self.at += 1;
                }
                b')' | b'{' | b'}' => return Err(PdfError::CannotRewrite),
                _ => {
                    self.skip_while(is_regular);
                    let word = &self.content[start..self.at];
                    let is_number = word
                        .iter()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.'));
                    if !is_number && !matches!(word, b"true" | b"false" | b"null") {
                        require(open.is_empty())?;
                        return Ok(Some(word));
                    }
                }
            }
            self.operands += usize::from(is_outside);
        }
        require(open.is_empty())?;
        Ok(None)
    }

    /// Whether the comment that began at `start` goes on into another stream, with more than
    /// comments. A viewer that joins streams with a line break finds operators there.
    fn hides_content(&self, start: usize) -> bool {
        let first = self.gaps.partition_point(|gap| *gap < start);
        let gaps = self.gaps[first..].iter().take_while(|gap| **gap < self.at);
        let mut parts = gaps.enumerate().map(|(at, gap)| {
            let next = self.gaps.get(first + at + 1).copied().unwrap_or(self.at);
            &self.content[gap + 1..next.min(self.at)]
        });
        parts.any(|part| {
            let mut bytes = part.iter().filter(|byte| !is_white_space(**byte));
            bytes.next().is_some_and(|byte| *byte != b'%')
        })
    }

    fn skip_while(&mut self, is_part: impl Fn(u8) -> bool) {
        while self.peek().is_some_and(&is_part) {
            self.at += 1;
        }
    }

    fn skip_string(&mut self) -> Result<(), PdfError> {
        let mut depth = 1;
        while depth > 0 {
            match self.peek() {
                Some(b'\\') => self.at += 1,
                Some(b'(') => depth += 1,
                Some(b')') => depth -= 1,
                Some(_) => {}
                None => return Err(PdfError::CannotRewrite),
            }
            self.at += 1;
        }
        Ok(())
    }
}

/// How many operands there are where no operator may be.
pub(crate) fn count_operands(content: &[u8]) -> Result<usize, PdfError> {
    let mut tokens = Tokens::new(content, b"", &[]);
    require(tokens.is_at_end()?)?;
    Ok(tokens.operands)
}

pub(crate) fn is_white_space(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

fn is_regular(byte: u8) -> bool {
    let is_delimiter = b"()<>[]{}/%".contains(&byte);
    !is_white_space(byte) && !is_delimiter
}
