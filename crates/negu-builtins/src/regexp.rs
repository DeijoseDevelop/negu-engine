//! Motor `RegExp` `#![no_std]` sin dependencias externas y acotado contra ReDoS
//! mediante presupuesto explícito de pasos e interrupción asíncrona (`ADR-0022`).

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

const MAX_AST_DEPTH: usize = 64;
const MAX_CAPTURES: usize = 32;
const MAX_MATCH_DEPTH: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegexError {
    Syntax(&'static str),
    BudgetExceeded,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegexFlags {
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub unicode_sets: bool,
    pub sticky: bool,
    pub has_indices: bool,
}

impl RegexFlags {
    pub fn parse(raw: &str) -> Result<Self, RegexError> {
        let mut flags = Self::default();
        for ch in raw.chars() {
            match ch {
                'g' if !flags.global => flags.global = true,
                'i' if !flags.ignore_case => flags.ignore_case = true,
                'm' if !flags.multiline => flags.multiline = true,
                's' if !flags.dot_all => flags.dot_all = true,
                'u' if !flags.unicode && !flags.unicode_sets => flags.unicode = true,
                'v' if !flags.unicode_sets && !flags.unicode => flags.unicode_sets = true,
                'y' if !flags.sticky => flags.sticky = true,
                'd' if !flags.has_indices => flags.has_indices = true,
                _ => return Err(RegexError::Syntax("bandera RegExp inválida o duplicada")),
            }
        }
        Ok(flags)
    }
}

#[derive(Clone, Debug)]
pub struct RegexMatch {
    pub start: usize,
    pub end: usize,
    pub captures: Vec<Option<(usize, usize)>>,
    pub groups: Vec<(String, Option<(usize, usize)>)>,
    pub has_indices: bool,
}

#[derive(Clone, Copy, Debug)]
enum ClassKind {
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
}

#[derive(Clone, Copy, Debug)]
enum UnicodeProp {
    Any,
    Assigned,
    Ascii,
    Letter,
    Lower,
    Upper,
    DecimalNumber,
    Number,
    WhiteSpace,
    HexDigit,
    Punct,
    Symbol,
    Separator,
    SpaceSeparator,
    Control,
    Mark,
    Other,
    IdStart,
    IdContinue,
    ScriptLatin,
}

#[derive(Clone, Debug)]
enum ClassItem {
    Single(u16),
    Range(u16, u16),
    Builtin(ClassKind),
    Unicode {
        prop: UnicodeProp,
        negated: bool,
    },
    Nested {
        negated: bool,
        items: Vec<ClassItem>,
    },
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Literal(u16),
    Any,
    Builtin(ClassKind),
    Unicode {
        prop: UnicodeProp,
        negated: bool,
    },
    CharClass {
        negated: bool,
        items: Vec<ClassItem>,
    },
    StartAnchor,
    EndAnchor,
    WordBoundary(bool),
    Group {
        capture: Option<usize>,
        body: Box<Node>,
    },
    Backref(usize),
    Lookahead {
        negated: bool,
        body: Box<Node>,
    },
    Lookbehind {
        negated: bool,
        body: Box<Node>,
    },
    Repeat {
        body: Box<Node>,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    },
}

#[derive(Clone, Debug)]
pub struct CompiledRegex {
    root: Node,
    capture_count: usize,
    group_names: Vec<(String, usize)>,
    pub flags: RegexFlags,
}

struct Parser<'a> {
    units: &'a [u16],
    pos: usize,
    captures: usize,
    total_captures: usize,
    group_names: Vec<(String, usize)>,
    depth: usize,
    unicode: bool,
    unicode_sets: bool,
}

fn count_captures(pattern: &[u16]) -> usize {
    let mut i = 0;
    let mut in_class = false;
    let mut count = 0;
    while i < pattern.len() {
        let u = pattern[i];
        if u == b'\\' as u16 {
            i += 2;
            continue;
        }
        if in_class {
            if u == b']' as u16 {
                in_class = false;
            }
            i += 1;
            continue;
        }
        if u == b'[' as u16 {
            in_class = true;
            i += 1;
            continue;
        }
        if u == b'(' as u16 {
            if pattern.get(i + 1).copied() == Some(b'?' as u16) {
                if pattern.get(i + 2).copied() == Some(b'<' as u16)
                    && !matches!(pattern.get(i + 3).copied(), Some(x) if x == b'=' as u16 || x == b'!' as u16)
                {
                    count += 1;
                }
            } else {
                count += 1;
            }
        }
        i += 1;
    }
    count
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u16> {
        self.units.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u16> {
        let u = self.peek()?;
        self.pos += 1;
        Some(u)
    }

    fn parse_alt(&mut self) -> Result<Node, RegexError> {
        if self.depth > MAX_AST_DEPTH {
            return Err(RegexError::Syntax("RegExp demasiado anidada"));
        }
        self.depth += 1;
        let mut alts = vec![self.parse_seq()?];
        while self.peek() == Some(b'|' as u16) {
            self.pos += 1;
            alts.push(self.parse_seq()?);
        }
        self.depth -= 1;
        Ok(if alts.len() == 1 {
            alts.pop().unwrap_or(Node::Empty)
        } else {
            Node::Alt(alts)
        })
    }

    fn parse_seq(&mut self) -> Result<Node, RegexError> {
        let mut seq = Vec::new();
        while let Some(u) = self.peek() {
            if u == b'|' as u16 || u == b')' as u16 {
                break;
            }
            let atom = self.parse_atom()?;
            let node = self.parse_quantifier(atom)?;
            seq.push(node);
        }
        Ok(match seq.len() {
            0 => Node::Empty,
            1 => seq.pop().unwrap_or(Node::Empty),
            _ => Node::Seq(seq),
        })
    }

    fn parse_atom(&mut self) -> Result<Node, RegexError> {
        let u = self.bump().ok_or(RegexError::Syntax("patrón truncado"))?;
        match u {
            x if x == b'^' as u16 => Ok(Node::StartAnchor),
            x if x == b'$' as u16 => Ok(Node::EndAnchor),
            x if x == b'.' as u16 => Ok(Node::Any),
            x if x == b'[' as u16 => self.parse_char_class(),
            x if x == b'(' as u16 => self.parse_group(),
            x if x == b'\\' as u16 => self.parse_escape(),
            x if x == b'*' as u16 || x == b'+' as u16 || x == b'?' as u16 => {
                Err(RegexError::Syntax("cuantificador sin átomo"))
            }
            other => Ok(Node::Literal(other)),
        }
    }

    fn parse_group(&mut self) -> Result<Node, RegexError> {
        if self.peek() == Some(b'?' as u16) {
            self.pos += 1;
            let next = self
                .bump()
                .ok_or(RegexError::Syntax("grupo especial incompleto"))?;
            if next == b':' as u16 {
                let body = self.parse_alt()?;
                if self.bump() != Some(b')' as u16) {
                    return Err(RegexError::Syntax("falta ')' de cierre"));
                }
                return Ok(Node::Group {
                    capture: None,
                    body: Box::new(body),
                });
            }
            if next == b'=' as u16 || next == b'!' as u16 {
                let body = self.parse_alt()?;
                if self.bump() != Some(b')' as u16) {
                    return Err(RegexError::Syntax("falta ')' de cierre"));
                }
                return Ok(Node::Lookahead {
                    negated: next == b'!' as u16,
                    body: Box::new(body),
                });
            }
            if next == b'<' as u16 {
                if self.peek() == Some(b'=' as u16) || self.peek() == Some(b'!' as u16) {
                    let negated = self.bump() == Some(b'!' as u16);
                    let body = self.parse_alt()?;
                    if self.bump() != Some(b')' as u16) {
                        return Err(RegexError::Syntax("falta ')' de cierre"));
                    }
                    return Ok(Node::Lookbehind {
                        negated,
                        body: Box::new(body),
                    });
                }
                let gname = self.parse_angle_name()?;
                if self.group_names.iter().any(|(n, _)| n == &gname) {
                    return Err(RegexError::Syntax("nombre de grupo duplicado"));
                }
                if self.captures + 1 >= MAX_CAPTURES {
                    return Err(RegexError::Syntax("demasiados grupos de captura"));
                }
                self.captures += 1;
                let idx = self.captures;
                self.group_names.push((gname, idx));
                let body = self.parse_alt()?;
                if self.bump() != Some(b')' as u16) {
                    return Err(RegexError::Syntax("falta ')' de cierre"));
                }
                return Ok(Node::Group {
                    capture: Some(idx),
                    body: Box::new(body),
                });
            }
            return Err(RegexError::Syntax("grupo especial no soportado"));
        }
        if self.captures + 1 >= MAX_CAPTURES {
            return Err(RegexError::Syntax("demasiados grupos de captura"));
        }
        self.captures += 1;
        let idx = self.captures;
        let body = self.parse_alt()?;
        if self.bump() != Some(b')' as u16) {
            return Err(RegexError::Syntax("falta ')' de cierre"));
        }
        Ok(Node::Group {
            capture: Some(idx),
            body: Box::new(body),
        })
    }

    fn parse_angle_name(&mut self) -> Result<String, RegexError> {
        let mut name = String::new();
        while let Some(u) = self.bump() {
            if u == b'>' as u16 {
                if name.is_empty() {
                    return Err(RegexError::Syntax("nombre de grupo vacío"));
                }
                return Ok(name);
            }
            let ch = char::from_u32(u as u32)
                .ok_or(RegexError::Syntax("carácter inválido en nombre de grupo"))?;
            name.push(ch);
        }
        Err(RegexError::Syntax("falta '>' en nombre de grupo"))
    }

    fn parse_unicode_prop(&mut self) -> Result<UnicodeProp, RegexError> {
        if self.bump() != Some(b'{' as u16) {
            return Err(RegexError::Syntax("se esperaba '{' tras \\p/\\P"));
        }
        let mut spec = String::new();
        while let Some(u) = self.bump() {
            if u == b'}' as u16 {
                let s = spec
                    .strip_prefix("General_Category=")
                    .or_else(|| spec.strip_prefix("gc="))
                    .unwrap_or(spec.as_str());
                return match s {
                    "Any" => Ok(UnicodeProp::Any),
                    "Assigned" => Ok(UnicodeProp::Assigned),
                    "ASCII" => Ok(UnicodeProp::Ascii),
                    "Letter" | "L" | "Alphabetic" | "Alpha" => Ok(UnicodeProp::Letter),
                    "Lowercase_Letter" | "Ll" | "Lowercase" | "Lower" => Ok(UnicodeProp::Lower),
                    "Uppercase_Letter" | "Lu" | "Uppercase" | "Upper" => Ok(UnicodeProp::Upper),
                    "Decimal_Number" | "Nd" => Ok(UnicodeProp::DecimalNumber),
                    "Number" | "N" => Ok(UnicodeProp::Number),
                    "White_Space" | "space" | "WSpace" => Ok(UnicodeProp::WhiteSpace),
                    "Hex_Digit" | "AHex" | "ASCII_Hex_Digit" => Ok(UnicodeProp::HexDigit),
                    "Punctuation" | "P" => Ok(UnicodeProp::Punct),
                    "Symbol" | "S" => Ok(UnicodeProp::Symbol),
                    "Separator" | "Z" => Ok(UnicodeProp::Separator),
                    "Space_Separator" | "Zs" => Ok(UnicodeProp::SpaceSeparator),
                    "Control" | "Cc" => Ok(UnicodeProp::Control),
                    "Mark" | "M" => Ok(UnicodeProp::Mark),
                    "Other" | "C" => Ok(UnicodeProp::Other),
                    "ID_Start" | "IDS" => Ok(UnicodeProp::IdStart),
                    "ID_Continue" | "IDC" => Ok(UnicodeProp::IdContinue),
                    "Script=Latin" | "sc=Latin" | "Script_Extensions=Latin" => {
                        Ok(UnicodeProp::ScriptLatin)
                    }
                    _ => Err(RegexError::Syntax("propiedad Unicode desconocida")),
                };
            }
            let ch = char::from_u32(u as u32)
                .ok_or(RegexError::Syntax("carácter inválido en propiedad Unicode"))?;
            spec.push(ch);
        }
        Err(RegexError::Syntax("falta '}' en \\p{...}"))
    }

    fn parse_escape(&mut self) -> Result<Node, RegexError> {
        let esc = self
            .bump()
            .ok_or(RegexError::Syntax("escape final incompleto"))?;
        match esc {
            x if x == b'd' as u16 => Ok(Node::Builtin(ClassKind::Digit)),
            x if x == b'D' as u16 => Ok(Node::Builtin(ClassKind::NonDigit)),
            x if x == b'w' as u16 => Ok(Node::Builtin(ClassKind::Word)),
            x if x == b'W' as u16 => Ok(Node::Builtin(ClassKind::NonWord)),
            x if x == b's' as u16 => Ok(Node::Builtin(ClassKind::Space)),
            x if x == b'S' as u16 => Ok(Node::Builtin(ClassKind::NonSpace)),
            x if x == b'b' as u16 => Ok(Node::WordBoundary(false)),
            x if x == b'B' as u16 => Ok(Node::WordBoundary(true)),
            x if x == b'n' as u16 => Ok(Node::Literal(b'\n' as u16)),
            x if x == b'r' as u16 => Ok(Node::Literal(b'\r' as u16)),
            x if x == b't' as u16 => Ok(Node::Literal(b'\t' as u16)),
            x if x == b'f' as u16 => Ok(Node::Literal(0x0C)),
            x if x == b'v' as u16 => Ok(Node::Literal(0x0B)),
            x if x == b'0' as u16 => {
                if self
                    .peek()
                    .is_some_and(|d| (b'0' as u16..=b'9' as u16).contains(&d))
                {
                    if self.unicode || self.unicode_sets {
                        return Err(RegexError::Syntax("escape octal inválido en modo Unicode"));
                    }
                    Ok(Node::Literal(self.parse_legacy_octal(x)))
                } else {
                    Ok(Node::Literal(0))
                }
            }
            x if x == b'p' as u16 || x == b'P' as u16 => Ok(Node::Unicode {
                prop: self.parse_unicode_prop()?,
                negated: x == b'P' as u16,
            }),
            x if x == b'k' as u16 => {
                if self.bump() != Some(b'<' as u16) {
                    return Err(RegexError::Syntax("se esperaba '<' tras \\k"));
                }
                let name = self.parse_angle_name()?;
                let Some((_, idx)) = self.group_names.iter().find(|(n, _)| n == &name) else {
                    return Err(RegexError::Syntax("referencia \\k a grupo desconocido"));
                };
                Ok(Node::Backref(*idx))
            }
            x if (b'1' as u16..=b'9' as u16).contains(&x) => {
                let saved = self.pos;
                let mut n = (x - b'0' as u16) as usize;
                while let Some(d) = self
                    .peek()
                    .filter(|u| (b'0' as u16..=b'9' as u16).contains(u))
                {
                    n = n
                        .saturating_mul(10)
                        .saturating_add((d - b'0' as u16) as usize);
                    self.pos += 1;
                }
                if n <= self.total_captures {
                    return Ok(Node::Backref(n));
                }
                self.pos = saved;
                if self.unicode || self.unicode_sets {
                    return Err(RegexError::Syntax(
                        "escape decimal inválido en modo Unicode",
                    ));
                }
                if (b'1' as u16..=b'7' as u16).contains(&x) {
                    Ok(Node::Literal(self.parse_legacy_octal(x)))
                } else {
                    Ok(Node::Literal(x))
                }
            }
            x if x == b'x' as u16 => Ok(Node::Literal(self.read_hex(2)?)),
            x if x == b'u' as u16 => Ok(Node::Literal(self.read_hex(4)?)),
            other => Ok(Node::Literal(other)),
        }
    }

    fn read_hex(&mut self, n: usize) -> Result<u16, RegexError> {
        let mut val = 0u16;
        for _ in 0..n {
            let u = self
                .bump()
                .ok_or(RegexError::Syntax("escape hex truncado"))?;
            let d = match u {
                x if (b'0' as u16..=b'9' as u16).contains(&x) => x - b'0' as u16,
                x if (b'a' as u16..=b'f' as u16).contains(&x) => x - b'a' as u16 + 10,
                x if (b'A' as u16..=b'F' as u16).contains(&x) => x - b'A' as u16 + 10,
                _ => return Err(RegexError::Syntax("dígito hex inválido en RegExp")),
            };
            val = (val << 4) | d;
        }
        Ok(val)
    }

    fn parse_char_class_atom(&mut self) -> Result<ClassItem, RegexError> {
        let u = self
            .bump()
            .ok_or(RegexError::Syntax("clase de caracteres sin cerrar"))?;
        if self.unicode_sets && u == b'[' as u16 {
            let nested = self.parse_char_class()?;
            if let Node::CharClass { negated, items } = nested {
                return Ok(ClassItem::Nested { negated, items });
            }
        }
        if u != b'\\' as u16 {
            return Ok(ClassItem::Single(u));
        }
        let esc = self
            .bump()
            .ok_or(RegexError::Syntax("escape incompleto en clase"))?;
        match esc {
            x if x == b'd' as u16 => Ok(ClassItem::Builtin(ClassKind::Digit)),
            x if x == b'D' as u16 => Ok(ClassItem::Builtin(ClassKind::NonDigit)),
            x if x == b'w' as u16 => Ok(ClassItem::Builtin(ClassKind::Word)),
            x if x == b'W' as u16 => Ok(ClassItem::Builtin(ClassKind::NonWord)),
            x if x == b's' as u16 => Ok(ClassItem::Builtin(ClassKind::Space)),
            x if x == b'S' as u16 => Ok(ClassItem::Builtin(ClassKind::NonSpace)),
            x if x == b'p' as u16 || x == b'P' as u16 => Ok(ClassItem::Unicode {
                prop: self.parse_unicode_prop()?,
                negated: x == b'P' as u16,
            }),
            x if x == b'n' as u16 => Ok(ClassItem::Single(b'\n' as u16)),
            x if x == b'r' as u16 => Ok(ClassItem::Single(b'\r' as u16)),
            x if x == b't' as u16 => Ok(ClassItem::Single(b'\t' as u16)),
            x if x == b'0' as u16 => {
                if self
                    .peek()
                    .is_some_and(|d| (b'0' as u16..=b'9' as u16).contains(&d))
                {
                    if self.unicode || self.unicode_sets {
                        return Err(RegexError::Syntax("escape octal inválido en modo Unicode"));
                    }
                    Ok(ClassItem::Single(self.parse_legacy_octal(x)))
                } else {
                    Ok(ClassItem::Single(0))
                }
            }
            x if (b'1' as u16..=b'7' as u16).contains(&x) => {
                if self.unicode || self.unicode_sets {
                    return Err(RegexError::Syntax("escape octal inválido en modo Unicode"));
                }
                Ok(ClassItem::Single(self.parse_legacy_octal(x)))
            }
            x if x == b'8' as u16 || x == b'9' as u16 => {
                if self.unicode || self.unicode_sets {
                    return Err(RegexError::Syntax(
                        "escape decimal inválido en modo Unicode",
                    ));
                }
                Ok(ClassItem::Single(x))
            }
            x if x == b'x' as u16 => Ok(ClassItem::Single(self.read_hex(2)?)),
            x if x == b'u' as u16 => Ok(ClassItem::Single(self.read_hex(4)?)),
            other => Ok(ClassItem::Single(other)),
        }
    }

    fn parse_char_class(&mut self) -> Result<Node, RegexError> {
        let negated = if self.peek() == Some(b'^' as u16) {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        while let Some(u) = self.peek() {
            if u == b']' as u16 {
                self.pos += 1;
                return Ok(Node::CharClass { negated, items });
            }
            let first = self.parse_char_class_atom()?;
            if let ClassItem::Single(lo) = first
                && self.peek() == Some(b'-' as u16)
                && self.units.get(self.pos + 1).copied() != Some(b']' as u16)
            {
                self.pos += 1;
                let second = self.parse_char_class_atom()?;
                if let ClassItem::Single(hi) = second {
                    if lo > hi {
                        return Err(RegexError::Syntax("rango invertido en clase RegExp"));
                    }
                    items.push(ClassItem::Range(lo, hi));
                    continue;
                }
                items.push(ClassItem::Single(lo));
                items.push(ClassItem::Single(b'-' as u16));
                items.push(second);
                continue;
            }
            items.push(first);
        }
        Err(RegexError::Syntax("clase '[' sin cerrar"))
    }

    fn parse_quantifier(&mut self, atom: Node) -> Result<Node, RegexError> {
        let (min, max) = match self.peek() {
            Some(x) if x == b'*' as u16 => {
                self.pos += 1;
                (0, None)
            }
            Some(x) if x == b'+' as u16 => {
                self.pos += 1;
                (1, None)
            }
            Some(x) if x == b'?' as u16 => {
                self.pos += 1;
                (0, Some(1))
            }
            Some(x) if x == b'{' as u16 => {
                let save = self.pos;
                self.pos += 1;
                let Some(lo) = self.parse_decimal() else {
                    self.pos = save;
                    return Ok(atom);
                };
                let hi = if self.peek() == Some(b',' as u16) {
                    self.pos += 1;
                    if self.peek() == Some(b'}' as u16) {
                        None
                    } else {
                        let Some(h) = self.parse_decimal() else {
                            self.pos = save;
                            return Ok(atom);
                        };
                        Some(h)
                    }
                } else {
                    Some(lo)
                };
                if self.peek() != Some(b'}' as u16) {
                    self.pos = save;
                    return Ok(atom);
                }
                self.pos += 1;
                if let Some(h) = hi
                    && h < lo
                {
                    return Err(RegexError::Syntax("cuantificador {n,m} fuera de orden"));
                }
                (lo, hi)
            }
            _ => return Ok(atom),
        };
        let lazy = if self.peek() == Some(b'?' as u16) {
            self.pos += 1;
            true
        } else {
            false
        };
        Ok(Node::Repeat {
            body: Box::new(atom),
            min,
            max,
            lazy,
        })
    }

    fn parse_legacy_octal(&mut self, first: u16) -> u16 {
        let mut val = first - b'0' as u16;
        let max_digits = if first <= b'3' as u16 { 3 } else { 2 };
        let mut count = 1;
        while count < max_digits
            && let Some(d) = self
                .peek()
                .filter(|u| (b'0' as u16..=b'7' as u16).contains(u))
        {
            self.pos += 1;
            val = val * 8 + (d - b'0' as u16);
            count += 1;
        }
        val
    }

    fn parse_decimal(&mut self) -> Option<usize> {
        let mut val = 0usize;
        let mut any = false;
        while let Some(u) = self.peek() {
            if (b'0' as u16..=b'9' as u16).contains(&u) {
                any = true;
                val = val
                    .saturating_mul(10)
                    .saturating_add((u - b'0' as u16) as usize);
                self.pos += 1;
            } else {
                break;
            }
        }
        if any { Some(val) } else { None }
    }
}

pub fn compile(pattern: &[u16], raw_flags: &str) -> Result<CompiledRegex, RegexError> {
    let flags = RegexFlags::parse(raw_flags)?;
    let mut parser = Parser {
        units: pattern,
        pos: 0,
        captures: 0,
        total_captures: count_captures(pattern),
        group_names: Vec::new(),
        depth: 0,
        unicode: flags.unicode,
        unicode_sets: flags.unicode_sets,
    };
    let root = parser.parse_alt()?;
    if parser.pos != pattern.len() {
        return Err(RegexError::Syntax("')' sin apertura en RegExp"));
    }
    Ok(CompiledRegex {
        root,
        capture_count: parser.captures,
        group_names: parser.group_names,
        flags,
    })
}

#[inline]
fn fold_case(u: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&u) {
        u + 32
    } else if let Some(ch) = char::from_u32(u as u32) {
        let mut low = ch.to_lowercase();
        let first = low.next().unwrap_or(ch);
        if low.next().is_none() && (first as u32) <= 0xFFFF {
            first as u16
        } else {
            u
        }
    } else {
        u
    }
}

#[inline]
fn is_line_term(u: u16) -> bool {
    matches!(u, 0x0A | 0x0D | 0x2028 | 0x2029)
}

#[inline]
fn is_word(u: u16) -> bool {
    (b'0' as u16..=b'9' as u16).contains(&u)
        || (b'A' as u16..=b'Z' as u16).contains(&u)
        || (b'a' as u16..=b'z' as u16).contains(&u)
        || u == b'_' as u16
}

#[inline]
fn is_space(u: u16) -> bool {
    matches!(
        u,
        0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x20 | 0xA0 | 0xFEFF | 0x2028 | 0x2029
    ) || char::from_u32(u as u32).is_some_and(char::is_whitespace)
}

#[inline]
fn match_builtin(kind: ClassKind, u: u16) -> bool {
    match kind {
        ClassKind::Digit => (b'0' as u16..=b'9' as u16).contains(&u),
        ClassKind::NonDigit => !(b'0' as u16..=b'9' as u16).contains(&u),
        ClassKind::Word => is_word(u),
        ClassKind::NonWord => !is_word(u),
        ClassKind::Space => is_space(u),
        ClassKind::NonSpace => !is_space(u),
    }
}

#[inline]
fn unit_eq(a: u16, b: u16, ignore_case: bool) -> bool {
    if ignore_case {
        fold_case(a) == fold_case(b)
    } else {
        a == b
    }
}

fn match_unicode_prop(prop: UnicodeProp, u: u16) -> bool {
    let Some(ch) = char::from_u32(u as u32) else {
        return false;
    };
    match prop {
        UnicodeProp::Any => true,
        UnicodeProp::Assigned => !(0xFDD0..=0xFDEF).contains(&u) && u != 0xFFFE && u != 0xFFFF,
        UnicodeProp::Ascii => u <= 0x7F,
        UnicodeProp::Letter => ch.is_alphabetic(),
        UnicodeProp::Lower => ch.is_lowercase(),
        UnicodeProp::Upper => ch.is_uppercase(),
        UnicodeProp::DecimalNumber => ch.is_ascii_digit(),
        UnicodeProp::Number => ch.is_numeric(),
        UnicodeProp::WhiteSpace => is_space(u) || ch.is_whitespace(),
        UnicodeProp::HexDigit => ch.is_ascii_hexdigit(),
        UnicodeProp::Punct => {
            ch.is_ascii_punctuation()
                || matches!(
                    u,
                    0x00A1
                        | 0x00A7
                        | 0x00AB
                        | 0x00B6..=0x00B7
                        | 0x00BB
                        | 0x00BF
                        | 0x2010..=0x2027
                        | 0x2030..=0x205E
                        | 0x3001..=0x3003
                        | 0x3008..=0x3011
                        | 0x3014..=0x301F
                        | 0xFE50..=0xFE6B
                        | 0xFF01..=0xFF0F
                        | 0xFF1A..=0xFF20
                        | 0xFF3B..=0xFF40
                        | 0xFF5B..=0xFF65
                )
        }
        UnicodeProp::Symbol => matches!(
            u,
            0x0024
                | 0x002B
                | 0x003C..=0x003E
                | 0x005E
                | 0x0060
                | 0x007C
                | 0x007E
                | 0x00A2..=0x00A6
                | 0x00A8..=0x00A9
                | 0x00AC
                | 0x00AE..=0x00B1
                | 0x00B4
                | 0x00B8
                | 0x00D7
                | 0x00F7
                | 0x20AC
                | 0x2100..=0x214F
                | 0x2190..=0x2BFF
                | 0xFF04
                | 0xFF0B
                | 0xFF1C..=0xFF1E
                | 0xFF3E
                | 0xFF40
                | 0xFF5C
                | 0xFF5E
        ),
        UnicodeProp::Separator => matches!(
            u,
            0x0020 | 0x00A0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000
        ),
        UnicodeProp::SpaceSeparator => matches!(
            u,
            0x0020 | 0x00A0 | 0x1680 | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000
        ),
        UnicodeProp::Control => ch.is_control(),
        UnicodeProp::Mark => matches!(
            u,
            0x0300..=0x036F
                | 0x1AB0..=0x1AFF
                | 0x1DC0..=0x1DFF
                | 0x20D0..=0x20FF
                | 0xFE20..=0xFE2F
        ),
        UnicodeProp::Other => {
            ch.is_control()
                || (0x200B..=0x200F).contains(&u)
                || (0x202A..=0x202E).contains(&u)
                || (0x2060..=0x206F).contains(&u)
                || u == 0xFEFF
        }
        UnicodeProp::IdStart => {
            ch.is_alphabetic() || matches!(u, 0x1885 | 0x1886 | 0x2118 | 0x212E | 0x309B | 0x309C)
        }
        UnicodeProp::IdContinue => {
            ch.is_alphanumeric()
                || u == b'_' as u16
                || matches!(
                    u,
                    0x00B7
                        | 0x0387
                        | 0x1369..=0x1371
                        | 0x1885
                        | 0x1886
                        | 0x19DA
                        | 0x200C
                        | 0x200D
                        | 0x2118
                        | 0x212E
                        | 0x309B
                        | 0x309C
                        | 0x0300..=0x036F
                )
        }
        UnicodeProp::ScriptLatin => {
            ch.is_ascii_alphabetic()
                || (0x00C0..=0x024F).contains(&u)
                || (0x1E00..=0x1EFF).contains(&u)
        }
    }
}

fn match_class_items(items: &[ClassItem], u: u16, flags: RegexFlags) -> bool {
    for item in items {
        let hit = match item {
            ClassItem::Single(c) => unit_eq(u, *c, flags.ignore_case),
            ClassItem::Range(lo, hi) => {
                if flags.ignore_case {
                    let fu = fold_case(u);
                    fu >= fold_case(*lo) && fu <= fold_case(*hi)
                } else {
                    u >= *lo && u <= *hi
                }
            }
            ClassItem::Builtin(kind) => match_builtin(*kind, u),
            ClassItem::Unicode { prop, negated } => match_unicode_prop(*prop, u) ^ *negated,
            ClassItem::Nested { negated, items } => match_class_items(items, u, flags) ^ *negated,
        };
        if hit {
            return true;
        }
    }
    false
}

fn match_single_unit(node: &Node, u: u16, flags: RegexFlags) -> Option<bool> {
    match node {
        Node::Literal(ch) => Some(unit_eq(u, *ch, flags.ignore_case)),
        Node::Any => Some(flags.dot_all || !is_line_term(u)),
        Node::Builtin(kind) => Some(match_builtin(*kind, u)),
        Node::Unicode { prop, negated } => Some(match_unicode_prop(*prop, u) ^ *negated),
        Node::CharClass { negated, items } => Some(match_class_items(items, u, flags) ^ *negated),
        _ => None,
    }
}

type MatchRes = Result<Option<usize>, RegexError>;

struct Matcher<'a> {
    input: &'a [u16],
    flags: RegexFlags,
    captures: Vec<Option<(usize, usize)>>,
    budget: &'a mut usize,
    interrupt: &'a AtomicBool,
    depth: usize,
}

impl<'a> Matcher<'a> {
    #[inline]
    fn tick(&mut self) -> Result<(), RegexError> {
        if self.interrupt.load(Ordering::Acquire) {
            return Err(RegexError::Interrupted);
        }
        if *self.budget == 0 {
            return Err(RegexError::BudgetExceeded);
        }
        *self.budget -= 1;
        Ok(())
    }

    fn match_node_list(
        &mut self,
        nodes: &[Node],
        pos: usize,
        cont: &dyn Fn(&mut Self, usize) -> MatchRes,
    ) -> MatchRes {
        if let Some((first, rest)) = nodes.split_first() {
            self.match_node(first, pos, &|m, next_pos| {
                m.match_node_list(rest, next_pos, cont)
            })
        } else {
            cont(self, pos)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn match_repeat_simple(
        &mut self,
        body: &Node,
        min: usize,
        max: Option<usize>,
        lazy: bool,
        pos: usize,
        cont: &dyn Fn(&mut Self, usize) -> MatchRes,
    ) -> MatchRes {
        let mut count = 0usize;
        let mut cur = pos;
        let limit = max.unwrap_or(self.input.len().saturating_sub(pos));
        while count < limit {
            self.tick()?;
            if lazy && count >= min {
                let saved = self.captures.clone();
                if let Some(end) = cont(self, cur)? {
                    return Ok(Some(end));
                }
                self.captures = saved;
            }
            let Some(&u) = self.input.get(cur) else {
                break;
            };
            if match_single_unit(body, u, self.flags) == Some(true) {
                cur += 1;
                count += 1;
            } else {
                break;
            }
        }
        if count < min {
            return Ok(None);
        }
        if lazy {
            return cont(self, cur);
        }
        loop {
            self.tick()?;
            let saved = self.captures.clone();
            if let Some(end) = cont(self, cur)? {
                return Ok(Some(end));
            }
            self.captures = saved;
            if count == min {
                return Ok(None);
            }
            count -= 1;
            cur -= 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn match_repeat(
        &mut self,
        body: &Node,
        min: usize,
        max: Option<usize>,
        lazy: bool,
        count: usize,
        pos: usize,
        cont: &dyn Fn(&mut Self, usize) -> MatchRes,
    ) -> MatchRes {
        self.tick()?;
        if count == 0
            && matches!(
                body,
                Node::Literal(_)
                    | Node::Any
                    | Node::Builtin(_)
                    | Node::Unicode { .. }
                    | Node::CharClass { .. }
            )
        {
            return self.match_repeat_simple(body, min, max, lazy, pos, cont);
        }
        let can_more = max.is_none_or(|m| count < m);
        if count >= min && lazy {
            let saved = self.captures.clone();
            if let Some(end) = cont(self, pos)? {
                return Ok(Some(end));
            }
            self.captures = saved;
            if can_more {
                return self.match_node(body, pos, &|m, next_pos| {
                    if next_pos == pos && count >= min && max.is_none() {
                        return Ok(None);
                    }
                    m.match_repeat(body, min, max, lazy, count + 1, next_pos, cont)
                });
            }
            return Ok(None);
        }

        if can_more {
            let saved = self.captures.clone();
            let greedy = self.match_node(body, pos, &|m, next_pos| {
                if next_pos == pos && count >= min && max.is_none() {
                    return Ok(None);
                }
                m.match_repeat(body, min, max, lazy, count + 1, next_pos, cont)
            })?;
            if greedy.is_some() {
                return Ok(greedy);
            }
            self.captures = saved;
        }
        if count >= min {
            cont(self, pos)
        } else {
            Ok(None)
        }
    }

    fn match_node(
        &mut self,
        node: &Node,
        pos: usize,
        cont: &dyn Fn(&mut Self, usize) -> MatchRes,
    ) -> MatchRes {
        self.tick()?;
        if self.depth >= MAX_MATCH_DEPTH {
            return Err(RegexError::BudgetExceeded);
        }
        self.depth += 1;
        let res = self.match_node_inner(node, pos, cont);
        self.depth -= 1;
        res
    }

    fn match_node_inner(
        &mut self,
        node: &Node,
        pos: usize,
        cont: &dyn Fn(&mut Self, usize) -> MatchRes,
    ) -> MatchRes {
        match node {
            Node::Empty => cont(self, pos),
            Node::Seq(seq) => self.match_node_list(seq, pos, cont),
            Node::Alt(alts) => {
                for alt in alts {
                    let saved = self.captures.clone();
                    if let Some(end) = self.match_node(alt, pos, cont)? {
                        return Ok(Some(end));
                    }
                    self.captures = saved;
                }
                Ok(None)
            }
            Node::Literal(_)
            | Node::Any
            | Node::Builtin(_)
            | Node::Unicode { .. }
            | Node::CharClass { .. } => {
                if let Some(&u) = self.input.get(pos)
                    && match_single_unit(node, u, self.flags) == Some(true)
                {
                    cont(self, pos + 1)
                } else {
                    Ok(None)
                }
            }
            Node::StartAnchor => {
                let ok = pos == 0
                    || (self.flags.multiline
                        && self.input.get(pos - 1).is_some_and(|&u| is_line_term(u)));
                if ok { cont(self, pos) } else { Ok(None) }
            }
            Node::EndAnchor => {
                let ok = pos == self.input.len()
                    || (self.flags.multiline
                        && self.input.get(pos).is_some_and(|&u| is_line_term(u)));
                if ok { cont(self, pos) } else { Ok(None) }
            }
            Node::WordBoundary(negated) => {
                let left = pos > 0 && self.input.get(pos - 1).is_some_and(|&u| is_word(u));
                let right = self.input.get(pos).is_some_and(|&u| is_word(u));
                if (left != right) ^ *negated {
                    cont(self, pos)
                } else {
                    Ok(None)
                }
            }
            Node::Group { capture, body } => {
                if let Some(idx) = *capture {
                    let prev = self.captures.get(idx).copied().flatten();
                    self.match_node(body, pos, &|m, next_pos| {
                        if let Some(slot) = m.captures.get_mut(idx) {
                            *slot = Some((pos, next_pos));
                        }
                        let res = cont(m, next_pos)?;
                        if res.is_none()
                            && let Some(slot) = m.captures.get_mut(idx)
                        {
                            *slot = prev;
                        }
                        Ok(res)
                    })
                } else {
                    self.match_node(body, pos, cont)
                }
            }
            Node::Backref(idx) => {
                let Some((s, e)) = self.captures.get(*idx).copied().flatten() else {
                    return cont(self, pos);
                };
                let len = e - s;
                if pos + len > self.input.len() {
                    return Ok(None);
                }
                for k in 0..len {
                    if !unit_eq(
                        self.input[s + k],
                        self.input[pos + k],
                        self.flags.ignore_case,
                    ) {
                        return Ok(None);
                    }
                }
                cont(self, pos + len)
            }
            Node::Lookahead { negated, body } => {
                let saved = self.captures.clone();
                let hit = self.match_node(body, pos, &|_, p| Ok(Some(p)))?.is_some();
                if *negated {
                    self.captures = saved.clone();
                }
                if hit ^ *negated {
                    cont(self, pos)
                } else {
                    self.captures = saved;
                    Ok(None)
                }
            }
            Node::Lookbehind { negated, body } => {
                let saved = self.captures.clone();
                let mut hit = false;
                let mut cand = pos;
                loop {
                    self.tick()?;
                    let iter_saved = self.captures.clone();
                    if self
                        .match_node(body, cand, &|_, p| {
                            Ok(if p == pos { Some(p) } else { None })
                        })?
                        .is_some()
                    {
                        hit = true;
                        break;
                    }
                    self.captures = iter_saved;
                    if cand == 0 {
                        break;
                    }
                    cand -= 1;
                }
                if *negated {
                    self.captures = saved.clone();
                }
                if hit ^ *negated {
                    cont(self, pos)
                } else {
                    self.captures = saved;
                    Ok(None)
                }
            }
            Node::Repeat {
                body,
                min,
                max,
                lazy,
            } => self.match_repeat(body, *min, *max, *lazy, 0, pos, cont),
        }
    }
}

impl CompiledRegex {
    pub fn find(
        &self,
        input: &[u16],
        start_pos: usize,
        budget: &mut usize,
        interrupt: &AtomicBool,
    ) -> Result<Option<RegexMatch>, RegexError> {
        if start_pos > input.len() {
            return Ok(None);
        }
        let max_start = if self.flags.sticky {
            start_pos
        } else {
            input.len()
        };
        for start in start_pos..=max_start {
            let mut matcher = Matcher {
                input,
                flags: self.flags,
                captures: vec![None; self.capture_count + 1],
                budget,
                interrupt,
                depth: 0,
            };
            if let Some(end) = matcher.match_node(&self.root, start, &|_, p| Ok(Some(p)))? {
                if let Some(slot) = matcher.captures.get_mut(0) {
                    *slot = Some((start, end));
                }
                let groups = self
                    .group_names
                    .iter()
                    .map(|(n, idx)| (n.clone(), matcher.captures.get(*idx).copied().flatten()))
                    .collect();
                return Ok(Some(RegexMatch {
                    start,
                    end,
                    captures: matcher.captures,
                    groups,
                    has_indices: self.flags.has_indices,
                }));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_u16(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn matches_groups_backrefs_lookahead_and_redos_budget() {
        let re = compile(&to_u16(r"(\w+)\s+\1(?=!|$)"), "i").unwrap();
        let no_int = AtomicBool::new(false);
        let mut budget = 10_000;
        let m = re
            .find(&to_u16("hello HELLO!"), 0, &mut budget, &no_int)
            .unwrap()
            .unwrap();
        assert_eq!((m.start, m.end), (0, 11));
        assert_eq!(m.captures[1], Some((0, 5)));

        // ReDoS catastrófico debe abortar por presupuesto sin colgarse.
        let evil = compile(&to_u16("(a+)+$"), "").unwrap();
        let mut small_budget = 2_000;
        let mut evil_input = "a".repeat(28);
        evil_input.push('X');
        let res = evil.find(&to_u16(&evil_input), 0, &mut small_budget, &no_int);
        assert_eq!(res.unwrap_err(), RegexError::BudgetExceeded);

        // Repetición simple iterativa en entrada larga no desborda la pila.
        let simple = compile(&to_u16(r"\w+"), "").unwrap();
        let mut big_budget = 20_000;
        let m2 = simple
            .find(&to_u16(&"a".repeat(5_000)), 0, &mut big_budget, &no_int)
            .unwrap()
            .unwrap();
        assert_eq!(m2.start, 0);
        assert_eq!(m2.end, 5_000);
    }

    #[test]
    fn handles_annex_b_decimal_and_octal_escapes() {
        let no_int = AtomicBool::new(false);
        let mut budget = 10_000;
        let r1 = compile(&to_u16(r"\1"), "").unwrap();
        assert!(
            r1.find(&to_u16("sec"), 0, &mut budget, &no_int)
                .unwrap()
                .is_none()
        );
        let m = r1
            .find(&to_u16("a\u{0001}b"), 0, &mut budget, &no_int)
            .unwrap()
            .unwrap();
        assert_eq!((m.start, m.end), (1, 2));

        let r2 = compile(&to_u16(r"(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)\10"), "").unwrap();
        assert!(
            r2.find(&to_u16("abcdefghijj"), 0, &mut budget, &no_int)
                .unwrap()
                .is_some()
        );
        assert!(compile(&to_u16(r"\1"), "u").is_err());
        assert!(compile(&to_u16(r"[\1]"), "u").is_err());
        assert!(compile(&to_u16(r"\00"), "u").is_err());
        let r_cls = compile(&to_u16(r"[\01]"), "").unwrap();
        assert!(
            r_cls
                .find(&to_u16("\u{0001}"), 0, &mut budget, &no_int)
                .unwrap()
                .is_some()
        );
    }
}
