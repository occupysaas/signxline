//! Reads a mail back, by the RFCs and not with the library that wrote it.

#![allow(dead_code)]

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

pub struct Eml {
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Eml {
    pub fn parse(raw: &str) -> Eml {
        let (head, body) = raw.split_once("\r\n\r\n").expect("an empty line");
        let mut headers: Vec<(String, String)> = Vec::new();
        for line in head.split("\r\n") {
            if line.starts_with([' ', '\t']) {
                headers.last_mut().expect("a header").1.push_str(line);
            } else {
                let (name, value) = line.split_once(':').expect("a header");
                headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
            }
        }
        Eml {
            headers,
            body: body.to_owned(),
        }
    }

    /// The decoded value of a header that is there exactly once.
    pub fn header(&self, name: &str) -> String {
        let found: Vec<_> = self.headers.iter().filter(|(n, _)| n == name).collect();
        assert_eq!(found.len(), 1, "{name}: {:?}", self.headers);
        decode_words(&found[0].1)
    }

    pub fn has(&self, name: &str) -> bool {
        self.headers.iter().any(|(n, _)| n == name)
    }

    /// The decoded text of the part of this type, with `\n` line ends.
    pub fn part(&self, content_type: &str) -> String {
        let kind = self.header("content-type");
        let boundary = kind.split("boundary=\"").nth(1).expect("a boundary");
        let boundary = format!("--{}", boundary.split('"').next().unwrap());
        let part = self
            .body
            .split(&boundary)
            .skip(1)
            .filter(|part| !part.starts_with("--"))
            .map(|part| Eml::parse(part.strip_prefix("\r\n").unwrap()))
            .find(|part| part.header("content-type").starts_with(content_type))
            .expect("the part");
        let bytes = match part.header("content-transfer-encoding").as_str() {
            "7bit" => part.body.into_bytes(),
            "base64" => STANDARD.decode(part.body.replace("\r\n", "")).unwrap(),
            "quoted-printable" => quoted(&part.body.replace("=\r\n", ""), false),
            other => panic!("{other}"),
        };
        String::from_utf8(bytes).unwrap().replace("\r\n", "\n")
    }
}

/// `=XX`, and in a header `_` for a space.
fn quoted(text: &str, header: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'=' => {
                let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
            }
            b'_' if header => b' ',
            other => other,
        });
    }
    out
}

/// RFC 2047. White space between two encoded words is not part of the text.
fn decode_words(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    let mut after_word = false;
    while let Some(start) = rest.find("=?") {
        let between = &rest[..start];
        if !(after_word && between.trim().is_empty()) {
            out.push_str(between);
        }
        let mut fields = rest[start + 2..].splitn(4, '?');
        let (charset, encoding) = (fields.next().unwrap(), fields.next().unwrap());
        let text = fields.next().unwrap();
        rest = fields.next().unwrap().strip_prefix('=').unwrap();
        assert!(charset.eq_ignore_ascii_case("utf-8"));
        let bytes = match encoding.to_ascii_lowercase().as_str() {
            "b" => STANDARD.decode(text).unwrap(),
            "q" => quoted(text, true),
            other => panic!("{other}"),
        };
        out.push_str(&String::from_utf8(bytes).unwrap());
        after_word = true;
    }
    out + rest
}
