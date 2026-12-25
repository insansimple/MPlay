use super::math_symbols::{cmd_glyph, op_glyph};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum MathNode {
    Row(Vec<MathNode>),
    Lines(Vec<MathNode>),
    Symbol {
        text: String,
        italic: bool,
        big_op: bool,
    },
    Space(f64),
    Frac {
        num: Box<MathNode>,
        den: Box<MathNode>,
    },
    Sqrt {
        idx: Option<Box<MathNode>>,
        body: Box<MathNode>,
    },
    Script {
        base: Box<MathNode>,
        sub: Option<Box<MathNode>>,
        sup: Option<Box<MathNode>>,
    },
    Paren {
        left: String,
        right: String,
        body: Box<MathNode>,
    },
    Matrix {
        delim: MatrixDelim,
        rows: Vec<Vec<MathNode>>,
    },
    Accent {
        kind: AccentKind,
        body: Box<MathNode>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MatrixDelim {
    None,
    Paren,
    Bracket,
    Pipe,
    Cases,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AccentKind {
    Overline,
    Bar,
    Hat,
    VecArrow,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(String),
    Ident(String),
    Cmd(String),
    Op(char),
    LBrace,
    RBrace,
    LBrack,
    RBrack,
    Sup,
    Sub,
    Amp,
    NewLine,
}

pub(super) fn parse_latex(input: &str) -> MathNode {
    let toks = tokenize(input);
    let mut parser = Parser {
        toks: &toks,
        pos: 0,
    };
    parser.parse_top()
}

fn tokenize(input: &str) -> Vec<Tok> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '\\' {
            i = push_backslash_tok(&chars, i + 1, &mut out);
            continue;
        }
        match ch {
            '{' => out.push(Tok::LBrace),
            '}' => out.push(Tok::RBrace),
            '[' => out.push(Tok::LBrack),
            ']' => out.push(Tok::RBrack),
            '^' => out.push(Tok::Sup),
            '_' => out.push(Tok::Sub),
            '&' => out.push(Tok::Amp),
            '0'..='9' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                out.push(Tok::Num(chars[start..i].iter().collect()));
                continue;
            }
            c if c.is_ascii_alphabetic() => out.push(Tok::Ident(c.to_string())),
            c => out.push(Tok::Op(c)),
        }
        i += 1;
    }
    out
}

fn push_backslash_tok(chars: &[char], i: usize, out: &mut Vec<Tok>) -> usize {
    if i >= chars.len() {
        return i;
    }
    let ch = chars[i];
    if ch == '\\' {
        out.push(Tok::NewLine);
        return i + 1;
    }
    if !ch.is_ascii_alphabetic() {
        out.push(Tok::Cmd(ch.to_string()));
        return i + 1;
    }
    let start = i;
    let mut j = i;
    while j < chars.len() && chars[j].is_ascii_alphabetic() {
        j += 1;
    }
    let cmd: String = chars[start..j].iter().collect();
    if matches!(cmd.as_str(), "text" | "mathrm" | "mathbf" | "operatorname") {
        let mut k = j;
        while k < chars.len() && chars[k].is_whitespace() {
            k += 1;
        }
        if k < chars.len() && chars[k] == '{' {
            let (txt, next_i) = read_braced_raw(chars, k + 1);
            out.push(Tok::Cmd(format!("{cmd}:{txt}")));
            return next_i;
        }
    }
    out.push(Tok::Cmd(cmd));
    j
}

fn read_braced_raw(chars: &[char], mut i: usize) -> (String, usize) {
    let mut depth = 1usize;
    let mut s = String::new();
    while i < chars.len() && depth > 0 {
        match chars[i] {
            '{' => {
                depth += 1;
                s.push('{');
            }
            '}' => {
                depth -= 1;
                if depth > 0 {
                    s.push('}');
                }
            }
            c => s.push(c),
        }
        i += 1;
    }
    (s, i)
}

struct Parser<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse_top(&mut self) -> MathNode {
        let mut lines = Vec::new();
        loop {
            lines.push(self.parse_sequence(&[]));
            if self.peek() == Some(&Tok::NewLine) {
                self.pos += 1;
            } else {
                break;
            }
        }
        if lines.len() <= 1 {
            lines.pop().unwrap_or_else(|| MathNode::Row(Vec::new()))
        } else {
            MathNode::Lines(lines)
        }
    }

    fn parse_sequence(&mut self, stop_cmds: &[&str]) -> MathNode {
        let mut items = Vec::new();
        while let Some(tok) = self.peek().cloned() {
            match &tok {
                Tok::RBrace | Tok::Amp | Tok::NewLine => break,
                Tok::Cmd(c) if stop_cmds.contains(&c.as_str()) => break,
                Tok::Cmd(c) if c == "end" => break,
                _ => {
                    if let Some(atom) = self.parse_scripted() {
                        items.push(atom);
                    }
                }
            }
        }
        MathNode::Row(items)
    }

    fn parse_scripted(&mut self) -> Option<MathNode> {
        let base = self.parse_atom()?;
        let mut sub = None;
        let mut sup = None;
        loop {
            match self.peek() {
                Some(Tok::Sub) if sub.is_none() => {
                    self.pos += 1;
                    sub = Some(Box::new(self.parse_single_arg()));
                }
                Some(Tok::Sup) if sup.is_none() => {
                    self.pos += 1;
                    sup = Some(Box::new(self.parse_single_arg()));
                }
                _ => break,
            }
        }
        if sub.is_none() && sup.is_none() {
            Some(base)
        } else {
            Some(MathNode::Script {
                base: Box::new(base),
                sub,
                sup,
            })
        }
    }

    fn parse_single_arg(&mut self) -> MathNode {
        if self.peek() == Some(&Tok::LBrace) {
            self.pos += 1;
            let node = self.parse_sequence(&[]);
            if self.peek() == Some(&Tok::RBrace) {
                self.pos += 1;
            }
            return node;
        }
        self.parse_atom()
            .unwrap_or_else(|| MathNode::Row(Vec::new()))
    }

    fn parse_atom(&mut self) -> Option<MathNode> {
        let tok = self.next()?;
        match tok {
            Tok::Num(n) => Some(sym(n, false, false)),
            Tok::Ident(id) => Some(sym(id, true, false)),
            Tok::Op(c) => Some(sym(op_glyph(c), false, false)),
            Tok::LBrack => Some(sym("[".into(), false, false)),
            Tok::RBrack => Some(sym("]".into(), false, false)),
            Tok::LBrace => {
                let inner = self.parse_sequence(&[]);
                if self.peek() == Some(&Tok::RBrace) {
                    self.pos += 1;
                }
                Some(inner)
            }
            Tok::Cmd(cmd) => Some(self.parse_cmd(&cmd)),
            Tok::Sup | Tok::Sub => Some(sym("^".into(), false, false)),
            Tok::RBrace | Tok::Amp | Tok::NewLine => None,
        }
    }

    fn parse_cmd(&mut self, cmd: &str) -> MathNode {
        if let Some((prefix, text)) = cmd.split_once(':') {
            let bold = prefix == "mathbf";
            let _ = bold;
            return sym(text.to_string(), false, false);
        }
        match cmd {
            "frac" | "dfrac" | "tfrac" => {
                let num = self.parse_single_arg();
                let den = self.parse_single_arg();
                MathNode::Frac {
                    num: Box::new(num),
                    den: Box::new(den),
                }
            }
            "sqrt" => {
                let idx = if self.peek() == Some(&Tok::LBrack) {
                    self.pos += 1;
                    let mut idx_items = Vec::new();
                    while let Some(t) = self.peek() {
                        if *t == Tok::RBrack {
                            self.pos += 1;
                            break;
                        }
                        if let Some(n) = self.parse_scripted() {
                            idx_items.push(n);
                        } else {
                            break;
                        }
                    }
                    Some(Box::new(MathNode::Row(idx_items)))
                } else {
                    None
                };
                let body = self.parse_single_arg();
                MathNode::Sqrt {
                    idx,
                    body: Box::new(body),
                }
            }
            "overline" => MathNode::Accent {
                kind: AccentKind::Overline,
                body: Box::new(self.parse_single_arg()),
            },
            "bar" => MathNode::Accent {
                kind: AccentKind::Bar,
                body: Box::new(self.parse_single_arg()),
            },
            "hat" => MathNode::Accent {
                kind: AccentKind::Hat,
                body: Box::new(self.parse_single_arg()),
            },
            "vec" => MathNode::Accent {
                kind: AccentKind::VecArrow,
                body: Box::new(self.parse_single_arg()),
            },
            "left" => {
                let left = self.read_delim_str();
                let body = self.parse_sequence(&["right"]);
                let right = if self.peek() == Some(&Tok::Cmd("right".into())) {
                    self.pos += 1;
                    self.read_delim_str()
                } else {
                    String::new()
                };
                MathNode::Paren {
                    left,
                    right,
                    body: Box::new(body),
                }
            }
            "begin" => self.parse_env(),
            "," | "thinspace" => MathNode::Space(3.0),
            ";" | ":" | " " => MathNode::Space(5.0),
            "quad" => MathNode::Space(12.0),
            "qquad" => MathNode::Space(22.0),
            "sum" | "prod" | "int" => sym(cmd_glyph(cmd).into(), false, true),
            "lim" | "sup" | "inf" | "max" | "min" => sym(cmd.into(), false, true),
            other => {
                let g = cmd_glyph(other);
                let is_fn = matches!(
                    other,
                    "sin"
                        | "cos"
                        | "tan"
                        | "cot"
                        | "sec"
                        | "csc"
                        | "log"
                        | "ln"
                        | "exp"
                        | "det"
                        | "mod"
                );
                sym(g.to_string(), false, is_fn)
            }
        }
    }

    fn read_delim_str(&mut self) -> String {
        match self.next() {
            Some(Tok::Op('.')) => String::new(),
            Some(Tok::Op(c)) => c.to_string(),
            Some(Tok::LBrack) => "[".into(),
            Some(Tok::RBrack) => "]".into(),
            Some(Tok::Cmd(c)) => match c.as_str() {
                "{" | "lbrace" => "{".into(),
                "}" | "rbrace" => "}".into(),
                "|" | "Vert" => "|".into(),
                "langle" => "⟨".into(),
                "rangle" => "⟩".into(),
                _ => c,
            },
            _ => String::new(),
        }
    }

    fn parse_env(&mut self) -> MathNode {
        let env = self.read_env_name();
        let delim = match env.as_str() {
            "pmatrix" => MatrixDelim::Paren,
            "bmatrix" => MatrixDelim::Bracket,
            "vmatrix" => MatrixDelim::Pipe,
            "cases" => MatrixDelim::Cases,
            _ => MatrixDelim::None,
        };
        let mut rows = Vec::new();
        let mut cur_row = Vec::new();
        while self.peek().is_some() {
            if self.peek() == Some(&Tok::Cmd("end".into())) {
                self.pos += 1;
                let _ = self.read_env_name();
                break;
            }
            let cell = self.parse_sequence(&[]);
            cur_row.push(cell);
            match self.peek() {
                Some(Tok::Amp) => self.pos += 1,
                Some(Tok::NewLine) => {
                    self.pos += 1;
                    rows.push(std::mem::take(&mut cur_row));
                }
                _ => break,
            }
        }
        if !cur_row.is_empty() {
            rows.push(cur_row);
        }
        if matches!(env.as_str(), "aligned" | "align" | "gather" | "split")
            && delim == MatrixDelim::None
        {
            let line_nodes = rows
                .into_iter()
                .map(|mut r| {
                    if r.len() == 1 {
                        r.pop().unwrap_or_else(|| MathNode::Row(Vec::new()))
                    } else {
                        MathNode::Row(r)
                    }
                })
                .collect();
            return MathNode::Lines(line_nodes);
        }
        MathNode::Matrix { delim, rows }
    }

    fn read_env_name(&mut self) -> String {
        if self.peek() != Some(&Tok::LBrace) {
            return String::new();
        }
        self.pos += 1;
        let mut name = String::new();
        while let Some(t) = self.next() {
            match t {
                Tok::RBrace => break,
                Tok::Ident(s) | Tok::Num(s) => name.push_str(&s),
                _ => {}
            }
        }
        name
    }
}

fn sym(text: String, italic: bool, big_op: bool) -> MathNode {
    MathNode::Symbol {
        text,
        italic,
        big_op,
    }
}
