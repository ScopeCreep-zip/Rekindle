//! A small TypeScript tokenizer for `check-e2e-parity`: string, template
//! and identifier tokens and single-character punctuation, with comments
//! and regular-expression literals skipped, so a bracket inside a string
//! or a regex (`/[\w-]+/`) never counts as one in code.
//!
//! A template literal is one [`Tok::Str`] whose value holds [`HOLE`] where
//! each `${…}` stood; the hole's own tokens follow the string, so an
//! `invoke(` or `[` written inside a hole is still seen.

/// What a `${…}` hole reads as inside a template's value.
pub(crate) const HOLE: char = '\u{0}';

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Tok {
    /// A string or template literal's value (escapes kept as written,
    /// holes as [`HOLE`]).
    Str(String),
    Ident(String),
    Punct(char),
}

/// One token and the 1-based line it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) tok: Tok,
    pub(crate) line: usize,
}

impl Token {
    pub(crate) fn str(&self) -> Option<&str> {
        match &self.tok {
            Tok::Str(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn ident(&self) -> Option<&str> {
        match &self.tok {
            Tok::Ident(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn is(&self, c: char) -> bool {
        self.tok == Tok::Punct(c)
    }
}

struct Lexer {
    chars: Vec<char>,
    at: usize,
    line: usize,
    out: Vec<Token>,
}

/// Every token of `src`.
pub(crate) fn tokens(src: &str) -> Vec<Token> {
    let mut lx = Lexer {
        chars: src.chars().collect(),
        at: 0,
        line: 1,
        out: Vec::new(),
    };
    lx.run(None);
    lx.out
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.at).copied()?;
        self.at += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn push(&mut self, tok: Tok, line: usize) {
        self.out.push(Token { tok, line });
    }

    /// Whether a `/` here starts a regex: it cannot follow a value.
    fn regex_allowed(&self) -> bool {
        match self.out.last().map(|t| &t.tok) {
            None => true,
            Some(Tok::Str(_)) => false,
            Some(Tok::Ident(w)) => matches!(
                w.as_str(),
                "return" | "typeof" | "case" | "in" | "of" | "new" | "delete" | "void" | "throw"
            ),
            Some(Tok::Punct(c)) => !matches!(c, ')' | ']' | '}'),
        }
    }

    /// Tokenize until the end, or (inside a template hole) until the `}`
    /// closing it at depth 0.
    fn run(&mut self, hole: Option<()>) {
        let mut depth = 0usize;
        while let Some(c) = self.peek(0) {
            let line = self.line;
            match c {
                '/' if self.peek(1) == Some('/') => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.bump();
                    }
                }
                '/' if self.peek(1) == Some('*') => {
                    self.bump();
                    self.bump();
                    while self.peek(0).is_some()
                        && !(self.peek(0) == Some('*') && self.peek(1) == Some('/'))
                    {
                        self.bump();
                    }
                    self.bump();
                    self.bump();
                }
                '/' if self.regex_allowed() => self.regex(),
                '"' | '\'' => {
                    let s = self.quoted(c);
                    self.push(Tok::Str(s), line);
                }
                '`' => self.template(),
                c if c.is_alphabetic() || c == '_' || c == '$' => {
                    let mut w = String::new();
                    while let Some(c) = self
                        .peek(0)
                        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                    {
                        w.push(c);
                        self.bump();
                    }
                    self.push(Tok::Ident(w), line);
                }
                c if c.is_ascii_digit() => {
                    while self
                        .peek(0)
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
                    {
                        self.bump();
                    }
                    self.push(Tok::Ident("0".into()), line);
                }
                c if c.is_whitespace() => {
                    self.bump();
                }
                '{' => {
                    depth += 1;
                    self.bump();
                    self.push(Tok::Punct('{'), line);
                }
                '}' => {
                    self.bump();
                    if hole.is_some() && depth == 0 {
                        return;
                    }
                    depth = depth.saturating_sub(1);
                    self.push(Tok::Punct('}'), line);
                }
                c => {
                    self.bump();
                    self.push(Tok::Punct(c), line);
                }
            }
        }
    }

    fn quoted(&mut self, q: char) -> String {
        self.bump();
        let mut s = String::new();
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    if let Some(n) = self.bump() {
                        s.push('\\');
                        s.push(n);
                    }
                }
                c if c == q => break,
                '\n' => break,
                c => s.push(c),
            }
        }
        s
    }

    fn template(&mut self) {
        let line = self.line;
        self.bump();
        let mut s = String::new();
        let mut holes: Vec<Token> = Vec::new();
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    if let Some(n) = self.bump() {
                        s.push('\\');
                        s.push(n);
                    }
                }
                '`' => break,
                '$' if self.peek(0) == Some('{') => {
                    self.bump();
                    s.push(HOLE);
                    let outer = std::mem::take(&mut self.out);
                    self.run(Some(()));
                    holes.extend(std::mem::replace(&mut self.out, outer));
                }
                c => s.push(c),
            }
        }
        self.push(Tok::Str(s), line);
        self.out.extend(holes);
    }

    fn regex(&mut self) {
        self.bump();
        let mut class = false;
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    self.bump();
                }
                '[' => class = true,
                ']' => class = false,
                '/' if !class => break,
                '\n' => break,
                _ => {}
            }
        }
        while self.peek(0).is_some_and(|c| c.is_ascii_alphabetic()) {
            self.bump();
        }
        // A regex is a value: a following `/` divides.
        self.push(Tok::Str(String::new()), self.line);
    }
}

/// The index of the `close` matching the `open` at `from`, counting
/// nesting; `None` when unbalanced.
pub(crate) fn matching(toks: &[Token], from: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate().skip(from) {
        if t.is(open) {
            depth += 1;
        } else if t.is(close) {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "e2e_parity_lex_tests.rs"]
mod tests;
