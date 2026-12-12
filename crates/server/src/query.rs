// SPDX-License-Identifier: AGPL-3.0-or-later

//! The part of the Lucene query syntax Heron's searches use: `field:word`,
//! `field:"phrase"` with `\` escapes, `field:(a OR b)`, `AND`, `OR`, `NOT`
//! after `AND`, and parentheses. Anything else is refused, and the search
//! answers 501.

/// A parsed query.
#[derive(Debug, PartialEq)]
pub enum Query {
    /// `field:value`.
    Field(String, Value),
    /// Clauses joined by `AND`; `NOT` ones must not match.
    And(Vec<(bool, Query)>),
    /// Clauses joined by `OR`.
    Or(Vec<Query>),
}

/// What a field is asked to match.
#[derive(Debug, PartialEq)]
pub enum Value {
    Word(String),
    Phrase(String),
    /// `(a OR b …)`.
    Any(Vec<Value>),
}

pub fn parse(text: &str) -> Option<Query> {
    let text = text.trim();
    let mut p = Parser {
        s: text.as_bytes(),
        at: 0,
        text,
        depth: 0,
    };
    let q = p.query()?;
    p.space();
    (p.at == p.s.len()).then_some(q)
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
    text: &'a str,
    /// Parentheses open around the clause being read.
    depth: usize,
}

/// Heron nests at most 3 levels; the parser recurses once per level.
const MAX_DEPTH: usize = 8;

impl Parser<'_> {
    fn space(&mut self) {
        while self.s.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    /// Takes `word` followed by a space, when it is next.
    fn keyword(&mut self, word: &str) -> bool {
        self.space();
        let end = self.at + word.len();
        if self.s.get(self.at..end) == Some(word.as_bytes())
            && self.s.get(end).is_some_and(u8::is_ascii_whitespace)
        {
            self.at = end;
            return true;
        }
        false
    }

    fn eat(&mut self, c: u8) -> bool {
        self.space();
        if self.s.get(self.at) == Some(&c) {
            self.at += 1;
            return true;
        }
        false
    }

    fn query(&mut self) -> Option<Query> {
        let first = self.clause()?;
        let (mut and, mut or) = (Vec::new(), Vec::new());
        loop {
            if self.keyword("AND") {
                let not = self.keyword("NOT");
                and.push((not, self.clause()?));
            } else if self.keyword("OR") {
                or.push(self.clause()?);
            } else {
                break;
            }
        }
        // Lucene's precedence for mixed AND and OR is surprising: Heron
        // always groups with parentheses, so a mix is refused.
        match (and.is_empty(), or.is_empty()) {
            (true, true) => Some(first),
            (false, true) => {
                and.insert(0, (false, first));
                Some(Query::And(and))
            }
            (true, false) => {
                or.insert(0, first);
                Some(Query::Or(or))
            }
            (false, false) => None,
        }
    }

    fn clause(&mut self) -> Option<Query> {
        if self.eat(b'(') {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return None;
            }
            let q = self.query()?;
            self.depth -= 1;
            return self.eat(b')').then_some(q);
        }
        self.space();
        let start = self.at;
        while self
            .s
            .get(self.at)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
        {
            self.at += 1;
        }
        let field = self.text.get(start..self.at)?.to_owned();
        if field.is_empty() || self.s.get(self.at) != Some(&b':') {
            return None;
        }
        self.at += 1;
        Some(Query::Field(field, self.value()?))
    }

    fn value(&mut self) -> Option<Value> {
        match self.s.get(self.at) {
            Some(b'"') => {
                self.at += 1;
                let mut phrase = Vec::new();
                loop {
                    match *self.s.get(self.at)? {
                        b'"' => break,
                        b'\\' => {
                            self.at += 1;
                            phrase.push(*self.s.get(self.at)?);
                        }
                        c => phrase.push(c),
                    }
                    self.at += 1;
                }
                self.at += 1;
                String::from_utf8(phrase).ok().map(Value::Phrase)
            }
            Some(b'(') => {
                self.at += 1;
                let mut any = vec![self.word()?];
                while self.keyword("OR") {
                    any.push(self.word()?);
                }
                self.eat(b')').then_some(Value::Any(any))
            }
            _ => self.word(),
        }
    }

    fn word(&mut self) -> Option<Value> {
        self.space();
        let start = self.at;
        while self
            .s
            .get(self.at)
            .is_some_and(|c| !c.is_ascii_whitespace() && !b"()\"\\:".contains(c))
        {
            self.at += 1;
        }
        let word = self.text.get(start..self.at)?;
        (!word.is_empty() && !["AND", "OR", "NOT"].contains(&word))
            .then(|| Value::Word(word.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(field: &str, v: Value) -> Query {
        Query::Field(field.into(), v)
    }
    fn w(s: &str) -> Value {
        Value::Word(s.into())
    }
    fn p(s: &str) -> Value {
        Value::Phrase(s.into())
    }

    #[test]
    fn parses_herons_queries() {
        assert_eq!(parse("  recording:a "), Some(f("recording", w("a"))));
        assert_eq!(
            parse(r#"release:"OK \"Computer\" \\ 2" AND artist:"Björk""#),
            Some(Query::And(vec![
                (false, f("release", p(r#"OK "Computer" \ 2"#))),
                (false, f("artist", p("Björk"))),
            ]))
        );
        assert_eq!(
            parse(
                r#"recording:"Army of Me" AND artist:"Björk" AND status:official AND primarytype:(album OR single OR ep) AND NOT comment:live AND release:"Post""#
            ),
            Some(Query::And(vec![
                (false, f("recording", p("Army of Me"))),
                (false, f("artist", p("Björk"))),
                (false, f("status", w("official"))),
                (
                    false,
                    f(
                        "primarytype",
                        Value::Any(vec![w("album"), w("single"), w("ep")])
                    )
                ),
                (true, f("comment", w("live"))),
                (false, f("release", p("Post"))),
            ]))
        );
        let id = "b1392450-e666-3926-a536-22c65f834433";
        assert_eq!(
            parse(&format!(
                "(rgid:{id} OR reid:{id}) AND recording:\"Airbag\""
            )),
            Some(Query::And(vec![
                (false, Query::Or(vec![f("rgid", w(id)), f("reid", w(id))])),
                (false, f("recording", p("Airbag"))),
            ]))
        );
        assert_eq!(parse(&format!("rgid:{id}")), Some(f("rgid", w(id))));
    }

    #[test]
    fn refuses_what_heron_never_sends() {
        for q in [
            "",
            "Karma Police",
            "recording:",
            r#"recording:"open"#,
            "a:b AND c:d OR e:f",
            "NOT comment:live",
            "(a:b",
            "a:b c:d",
            "a:(b AND c)",
            &format!("{}a:b{}", "(".repeat(100_000), ")".repeat(100_000)),
        ] {
            assert_eq!(parse(q), None, "{q}");
        }
    }
}
