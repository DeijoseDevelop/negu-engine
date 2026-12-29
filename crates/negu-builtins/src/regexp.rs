//! Motor `RegExp` `#![no_std]` sin dependencias externas y acotado contra ReDoS
//! mediante presupuesto explícito de pasos e interrupción asíncrona (`ADR-0022`).

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

const MAX_AST_DEPTH: usize = 64;
const MAX_CAPTURES: usize = 128;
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
    CasedLetter,
    Lower,
    Upper,
    TitlecaseLetter,
    ModifierLetter,
    OtherLetter,
    DecimalNumber,
    LetterNumber,
    OtherNumber,
    Number,
    WhiteSpace,
    HexDigit,
    Punct,
    ConnectorPunct,
    DashPunct,
    OpenPunct,
    ClosePunct,
    InitialPunct,
    FinalPunct,
    OtherPunct,
    Symbol,
    MathSymbol,
    CurrencySymbol,
    ModifierSymbol,
    OtherSymbol,
    Separator,
    SpaceSeparator,
    LineSeparator,
    ParagraphSeparator,
    Control,
    Format,
    Surrogate,
    PrivateUse,
    Unassigned,
    Mark,
    NonspacingMark,
    SpacingMark,
    EnclosingMark,
    Other,
    IdStart,
    IdContinue,
    ScriptLatin,
    ScriptHan,
    ScriptCommon,
    ScriptInherited,
    ScriptGreek,
    ScriptCyrillic,
    ScriptHiragana,
    ScriptKatakana,
    ScriptArabic,
    ScriptHebrew,
    ScriptHangul,
    ScriptDevanagari,
    Dash,
    BidiControl,
    DefaultIgnorable,
    Deprecated,
    Diacritic,
    Extender,
    JoinControl,
    Noncharacter,
    PatternSyntax,
    PatternWhiteSpace,
    QuotationMark,
    SentenceTerminal,
    TerminalPunctuation,
    UnifiedIdeograph,
    VariationSelector,
    Emoji,
    Cased,
    CaseIgnorable,
    Math,
}

#[derive(Clone, Debug)]
enum ClassItem {
    Single(u16),
    SingleCp(u32),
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
                if let Some(sc) = spec
                    .strip_prefix("Script=")
                    .or_else(|| spec.strip_prefix("sc="))
                    .or_else(|| spec.strip_prefix("Script_Extensions="))
                    .or_else(|| spec.strip_prefix("scx="))
                {
                    return match sc {
                        "Latin" | "Latn" => Ok(UnicodeProp::ScriptLatin),
                        "Han" | "Hani" => Ok(UnicodeProp::ScriptHan),
                        "Common" | "Zyyy" => Ok(UnicodeProp::ScriptCommon),
                        "Inherited" | "Zinh" | "Qaai" => Ok(UnicodeProp::ScriptInherited),
                        "Greek" | "Grek" => Ok(UnicodeProp::ScriptGreek),
                        "Cyrillic" | "Cyrl" => Ok(UnicodeProp::ScriptCyrillic),
                        "Hiragana" | "Hira" => Ok(UnicodeProp::ScriptHiragana),
                        "Katakana" | "Kana" => Ok(UnicodeProp::ScriptKatakana),
                        "Arabic" | "Arab" => Ok(UnicodeProp::ScriptArabic),
                        "Hebrew" | "Hebr" => Ok(UnicodeProp::ScriptHebrew),
                        "Hangul" | "Hang" => Ok(UnicodeProp::ScriptHangul),
                        "Devanagari" | "Deva" => Ok(UnicodeProp::ScriptDevanagari),
                        _ => Err(RegexError::Syntax("propiedad Unicode desconocida")),
                    };
                }
                let s = spec
                    .strip_prefix("General_Category=")
                    .or_else(|| spec.strip_prefix("gc="))
                    .unwrap_or(spec.as_str());
                return match s {
                    "Any" => Ok(UnicodeProp::Any),
                    "Assigned" => Ok(UnicodeProp::Assigned),
                    "ASCII" => Ok(UnicodeProp::Ascii),
                    "Letter" | "L" | "Alphabetic" | "Alpha" => Ok(UnicodeProp::Letter),
                    "Cased_Letter" | "LC" => Ok(UnicodeProp::CasedLetter),
                    "Lowercase_Letter" | "Ll" | "Lowercase" | "Lower" => Ok(UnicodeProp::Lower),
                    "Uppercase_Letter" | "Lu" | "Uppercase" | "Upper" => Ok(UnicodeProp::Upper),
                    "Titlecase_Letter" | "Lt" => Ok(UnicodeProp::TitlecaseLetter),
                    "Modifier_Letter" | "Lm" => Ok(UnicodeProp::ModifierLetter),
                    "Other_Letter" | "Lo" => Ok(UnicodeProp::OtherLetter),
                    "Decimal_Number" | "Nd" => Ok(UnicodeProp::DecimalNumber),
                    "Letter_Number" | "Nl" => Ok(UnicodeProp::LetterNumber),
                    "Other_Number" | "No" => Ok(UnicodeProp::OtherNumber),
                    "Number" | "N" => Ok(UnicodeProp::Number),
                    "White_Space" | "space" | "WSpace" => Ok(UnicodeProp::WhiteSpace),
                    "Hex_Digit" | "AHex" | "ASCII_Hex_Digit" => Ok(UnicodeProp::HexDigit),
                    "Punctuation" | "P" => Ok(UnicodeProp::Punct),
                    "Connector_Punctuation" | "Pc" => Ok(UnicodeProp::ConnectorPunct),
                    "Dash_Punctuation" | "Pd" => Ok(UnicodeProp::DashPunct),
                    "Open_Punctuation" | "Ps" => Ok(UnicodeProp::OpenPunct),
                    "Close_Punctuation" | "Pe" => Ok(UnicodeProp::ClosePunct),
                    "Initial_Punctuation" | "Pi" => Ok(UnicodeProp::InitialPunct),
                    "Final_Punctuation" | "Pf" => Ok(UnicodeProp::FinalPunct),
                    "Other_Punctuation" | "Po" => Ok(UnicodeProp::OtherPunct),
                    "Symbol" | "S" => Ok(UnicodeProp::Symbol),
                    "Math_Symbol" | "Sm" => Ok(UnicodeProp::MathSymbol),
                    "Currency_Symbol" | "Sc" => Ok(UnicodeProp::CurrencySymbol),
                    "Modifier_Symbol" | "Sk" => Ok(UnicodeProp::ModifierSymbol),
                    "Other_Symbol" | "So" => Ok(UnicodeProp::OtherSymbol),
                    "Separator" | "Z" => Ok(UnicodeProp::Separator),
                    "Space_Separator" | "Zs" => Ok(UnicodeProp::SpaceSeparator),
                    "Line_Separator" | "Zl" => Ok(UnicodeProp::LineSeparator),
                    "Paragraph_Separator" | "Zp" => Ok(UnicodeProp::ParagraphSeparator),
                    "Control" | "Cc" => Ok(UnicodeProp::Control),
                    "Format" | "Cf" => Ok(UnicodeProp::Format),
                    "Surrogate" | "Cs" => Ok(UnicodeProp::Surrogate),
                    "Private_Use" | "Co" => Ok(UnicodeProp::PrivateUse),
                    "Unassigned" | "Cn" => Ok(UnicodeProp::Unassigned),
                    "Mark" | "M" => Ok(UnicodeProp::Mark),
                    "Nonspacing_Mark" | "Mn" => Ok(UnicodeProp::NonspacingMark),
                    "Spacing_Mark" | "Mc" => Ok(UnicodeProp::SpacingMark),
                    "Enclosing_Mark" | "Me" => Ok(UnicodeProp::EnclosingMark),
                    "Other" | "C" => Ok(UnicodeProp::Other),
                    "ID_Start" | "IDS" => Ok(UnicodeProp::IdStart),
                    "ID_Continue" | "IDC" => Ok(UnicodeProp::IdContinue),
                    "Dash" => Ok(UnicodeProp::Dash),
                    "Bidi_Control" | "Bidi_C" => Ok(UnicodeProp::BidiControl),
                    "Default_Ignorable_Code_Point" | "DI" => Ok(UnicodeProp::DefaultIgnorable),
                    "Deprecated" | "Dep" => Ok(UnicodeProp::Deprecated),
                    "Diacritic" | "Dia" => Ok(UnicodeProp::Diacritic),
                    "Extender" | "Ext" => Ok(UnicodeProp::Extender),
                    "Join_Control" | "Join_C" => Ok(UnicodeProp::JoinControl),
                    "Noncharacter_Code_Point" | "NChar" => Ok(UnicodeProp::Noncharacter),
                    "Pattern_Syntax" | "Pat_Syn" => Ok(UnicodeProp::PatternSyntax),
                    "Pattern_White_Space" | "Pat_WS" => Ok(UnicodeProp::PatternWhiteSpace),
                    "Quotation_Mark" | "QMark" => Ok(UnicodeProp::QuotationMark),
                    "Sentence_Terminal" | "STerm" => Ok(UnicodeProp::SentenceTerminal),
                    "Terminal_Punctuation" | "Term" => Ok(UnicodeProp::TerminalPunctuation),
                    "Unified_Ideograph" | "UIdeo" => Ok(UnicodeProp::UnifiedIdeograph),
                    "Variation_Selector" | "VS" => Ok(UnicodeProp::VariationSelector),
                    "Emoji" => Ok(UnicodeProp::Emoji),
                    "Cased" => Ok(UnicodeProp::Cased),
                    "Case_Ignorable" | "CI" => Ok(UnicodeProp::CaseIgnorable),
                    "Math" => Ok(UnicodeProp::Math),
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
            x if x == b'u' as u16 => {
                let cp = self.read_unicode_escape_cp()?;
                if cp <= 0xFFFF {
                    Ok(Node::Literal(cp as u16))
                } else {
                    Ok(Node::CharClass {
                        negated: false,
                        items: vec![ClassItem::SingleCp(cp)],
                    })
                }
            }
            other => Ok(Node::Literal(other)),
        }
    }

    fn read_unicode_escape_cp(&mut self) -> Result<u32, RegexError> {
        if (self.unicode || self.unicode_sets) && self.peek() == Some(b'{' as u16) {
            self.pos += 1;
            let mut val = 0u32;
            let mut digits = 0usize;
            while let Some(u) = self.bump() {
                if u == b'}' as u16 {
                    if digits == 0 {
                        return Err(RegexError::Syntax("escape Unicode vacío en RegExp"));
                    }
                    return Ok(val);
                }
                let d = match u {
                    x if (b'0' as u16..=b'9' as u16).contains(&x) => (x - b'0' as u16) as u32,
                    x if (b'a' as u16..=b'f' as u16).contains(&x) => (x - b'a' as u16 + 10) as u32,
                    x if (b'A' as u16..=b'F' as u16).contains(&x) => (x - b'A' as u16 + 10) as u32,
                    _ => return Err(RegexError::Syntax("dígito hex inválido en RegExp")),
                };
                val = (val << 4) | d;
                if val > 0x10_FFFF {
                    return Err(RegexError::Syntax("escape Unicode fuera de rango"));
                }
                digits += 1;
            }
            return Err(RegexError::Syntax("falta '}' en escape Unicode"));
        }
        Ok(self.read_hex(4)? as u32)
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
            if (self.unicode || self.unicode_sets)
                && (0xD800..=0xDBFF).contains(&u)
                && let Some(&lo) = self.peek().as_ref()
                && (0xDC00..=0xDFFF).contains(&lo)
            {
                self.pos += 1;
                let cp = 0x10000 + (((u - 0xD800) as u32) << 10) + ((lo - 0xDC00) as u32);
                return Ok(ClassItem::SingleCp(cp));
            }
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
            x if x == b'u' as u16 => {
                let cp = self.read_unicode_escape_cp()?;
                if cp <= 0xFFFF {
                    Ok(ClassItem::Single(cp as u16))
                } else {
                    Ok(ClassItem::SingleCp(cp))
                }
            }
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

fn decode_cp_at(input: &[u16], pos: usize, unicode: bool) -> Option<(u32, usize)> {
    let &u = input.get(pos)?;
    if unicode
        && (0xD800..=0xDBFF).contains(&u)
        && let Some(&lo) = input.get(pos + 1)
        && (0xDC00..=0xDFFF).contains(&lo)
    {
        let cp = 0x10000 + (((u - 0xD800) as u32) << 10) + ((lo - 0xDC00) as u32);
        return Some((cp, 2));
    }
    Some((u as u32, 1))
}

fn is_nonchar(cp: u32) -> bool {
    (0xFDD0..=0xFDEF).contains(&cp) || (cp & 0xFFFE) == 0xFFFE && cp <= 0x10_FFFF
}

fn is_mark(cp: u32) -> bool {
    matches!(
        cp,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x05BF
            | 0x05C1..=0x05C2
            | 0x05C4..=0x05C5
            | 0x05C7
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x0900..=0x0903
            | 0x093A..=0x094F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
    )
}

fn is_punct(cp: u32) -> bool {
    (cp <= 0x7F && (cp as u8).is_ascii_punctuation())
        || matches!(
            cp,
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

fn is_symbol(cp: u32) -> bool {
    matches!(
        cp,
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
            | 0x20A0..=0x20CF
            | 0x2100..=0x214F
            | 0x2190..=0x2BFF
            | 0x1F000..=0x1FAFF
            | 0xFF04
            | 0xFF0B
            | 0xFF1C..=0xFF1E
            | 0xFF3E
            | 0xFF40
            | 0xFF5C
            | 0xFF5E
    )
}

fn is_han(cp: u32) -> bool {
    matches!(
        cp,
        0x2E80..=0x2E99
            | 0x2E9B..=0x2EF3
            | 0x2F00..=0x2FD5
            | 0x3005
            | 0x3007
            | 0x3021..=0x3029
            | 0x3038..=0x303B
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFA6D
            | 0xFA70..=0xFAD9
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2B81D
            | 0x2B820..=0x2CEAD
            | 0x2CEB0..=0x2EBE0
            | 0x2EBF0..=0x2EE5D
            | 0x2F800..=0x2FA1D
            | 0x30000..=0x3134A
            | 0x31350..=0x323AF
    )
}

fn is_currency(cp: u32) -> bool {
    matches!(
        cp,
        0x0024 | 0x00A2..=0x00A5 | 0x058F | 0x060B | 0x09F2..=0x09F3 | 0x0E3F | 0x17DB | 0x20A0..=0x20CF | 0xFF04 | 0xFFE0..=0xFFE1 | 0xFFE5..=0xFFE6
    )
}

fn is_dash(cp: u32) -> bool {
    matches!(
        cp,
        0x002D | 0x058A | 0x05BE | 0x1400 | 0x1806 | 0x2010..=0x2015 | 0x2E17 | 0x2E1A | 0x2E3A..=0x2E3B | 0x2E40 | 0x301C | 0x3030 | 0x30A0 | 0xFE31..=0xFE32 | 0xFE58 | 0xFE63 | 0xFF0D
    )
}

fn is_format(cp: u32) -> bool {
    matches!(
        cp,
        0x00AD | 0x061C | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF
    )
}

fn is_unassigned(cp: u32) -> bool {
    is_nonchar(cp)
        || matches!(
            cp,
            0x0378..=0x0379 | 0x0380..=0x0383 | 0x038B | 0x038D | 0x03A2 | 0x0530 | 0x0557..=0x0558
        )
        || cp > 0x10_FFFF
}

fn match_unicode_prop(prop: UnicodeProp, cp: u32) -> bool {
    let ch = char::from_u32(cp);
    let u = cp as u16;
    let is_bmp = cp <= 0xFFFF;
    match prop {
        UnicodeProp::Any => cp <= 0x10_FFFF,
        UnicodeProp::Assigned => !is_unassigned(cp) && !(0xD800..=0xDFFF).contains(&cp),
        UnicodeProp::Ascii => cp <= 0x7F,
        UnicodeProp::Letter => ch.is_some_and(char::is_alphabetic),
        UnicodeProp::CasedLetter => {
            ch.is_some_and(|c| c.is_lowercase() || c.is_uppercase())
                || matches!(cp, 0x01C5 | 0x01C8 | 0x01CB | 0x01F2 | 0x1F88..=0x1F8F | 0x1F98..=0x1F9F | 0x1FA8..=0x1FAF | 0x1FBC | 0x1FCC | 0x1FFC)
        }
        UnicodeProp::Lower => ch.is_some_and(char::is_lowercase),
        UnicodeProp::Upper => ch.is_some_and(char::is_uppercase),
        UnicodeProp::TitlecaseLetter => matches!(
            cp,
            0x01C5 | 0x01C8 | 0x01CB | 0x01F2 | 0x1F88..=0x1F8F | 0x1F98..=0x1F9F | 0x1FA8..=0x1FAF | 0x1FBC | 0x1FCC | 0x1FFC
        ),
        UnicodeProp::ModifierLetter => matches!(
            cp,
            0x02B0..=0x02C1 | 0x02C6..=0x02D1 | 0x02E0..=0x02E4 | 0x02EC | 0x02EE | 0x0374 | 0x037A | 0x0559 | 0x3005 | 0x3031..=0x3035 | 0x309D..=0x309E | 0x30FC..=0x30FE
        ),
        UnicodeProp::OtherLetter => {
            is_han(cp)
                || matches!(cp, 0x05D0..=0x05EA | 0x0620..=0x064A | 0x0904..=0x0939 | 0x3041..=0x3096 | 0x30A1..=0x30FA | 0xAC00..=0xD7A3)
        }
        UnicodeProp::DecimalNumber => cp <= 0x7F && (cp as u8).is_ascii_digit(),
        UnicodeProp::LetterNumber => {
            matches!(cp, 0x16EE..=0x16F0 | 0x2160..=0x2182 | 0x2185..=0x2188 | 0x3007 | 0x3021..=0x3029 | 0x3038..=0x303A)
        }
        UnicodeProp::OtherNumber => {
            matches!(cp, 0x00B2..=0x00B3 | 0x00B9 | 0x00BC..=0x00BE | 0x2070 | 0x2074..=0x2079 | 0x2080..=0x2089 | 0x2150..=0x215F | 0x2460..=0x249B)
        }
        UnicodeProp::Number => ch.is_some_and(char::is_numeric),
        UnicodeProp::WhiteSpace => (is_bmp && is_space(u)) || ch.is_some_and(char::is_whitespace),
        UnicodeProp::HexDigit => cp <= 0x7F && (cp as u8).is_ascii_hexdigit(),
        UnicodeProp::Punct => is_punct(cp),
        UnicodeProp::ConnectorPunct => {
            matches!(cp, 0x005F | 0x203F..=0x2040 | 0x2054 | 0xFE33..=0xFE34 | 0xFE4D..=0xFE4F | 0xFF3F)
        }
        UnicodeProp::DashPunct => is_dash(cp),
        UnicodeProp::OpenPunct => matches!(
            cp,
            0x0028
                | 0x005B
                | 0x007B
                | 0x201A
                | 0x201E
                | 0x2045
                | 0x207D
                | 0x208D
                | 0x3008
                | 0x300A
                | 0x300C
                | 0x300E
                | 0x3010
                | 0xFF08
                | 0xFF3B
                | 0xFF5B
        ),
        UnicodeProp::ClosePunct => matches!(
            cp,
            0x0029
                | 0x005D
                | 0x007D
                | 0x2046
                | 0x207E
                | 0x208E
                | 0x3009
                | 0x300B
                | 0x300D
                | 0x300F
                | 0x3011
                | 0xFF09
                | 0xFF3D
                | 0xFF5D
        ),
        UnicodeProp::InitialPunct => matches!(
            cp,
            0x00AB
                | 0x2018
                | 0x201B
                | 0x201C
                | 0x201F
                | 0x2039
                | 0x2E02
                | 0x2E04
                | 0x2E09
                | 0x2E0C
                | 0x2E1C
                | 0x2E20
        ),
        UnicodeProp::FinalPunct => matches!(
            cp,
            0x00BB | 0x2019 | 0x201D | 0x203A | 0x2E03 | 0x2E05 | 0x2E0A | 0x2E0D | 0x2E1D | 0x2E21
        ),
        UnicodeProp::OtherPunct => {
            matches!(cp, 0x0021..=0x0023 | 0x0025..=0x0027 | 0x002A | 0x002C | 0x002E..=0x002F | 0x003A..=0x003B | 0x003F..=0x0040 | 0x005C | 0x00A1 | 0x00A7 | 0x00B6..=0x00B7 | 0x00BF | 0x2020..=0x2027 | 0x2030..=0x2038 | 0x203B..=0x203E | 0x3001..=0x3003)
        }
        UnicodeProp::Symbol => is_symbol(cp),
        UnicodeProp::MathSymbol => {
            matches!(cp, 0x002B | 0x003C..=0x003E | 0x007C | 0x007E | 0x00AC | 0x00B1 | 0x00D7 | 0x00F7 | 0x2200..=0x22FF | 0x2A00..=0x2AFF | 0xFF0B | 0xFF1C..=0xFF1E)
        }
        UnicodeProp::CurrencySymbol => is_currency(cp),
        UnicodeProp::ModifierSymbol => {
            matches!(cp, 0x005E | 0x0060 | 0x00A8 | 0x00AF | 0x00B4 | 0x00B8 | 0x02C2..=0x02C5 | 0x02D2..=0x02DF | 0xFF3E | 0xFF40)
        }
        UnicodeProp::OtherSymbol => {
            matches!(cp, 0x00A6 | 0x00A9 | 0x00AE | 0x00B0 | 0x2100..=0x214F | 0x2190..=0x21FF | 0x2300..=0x27BF | 0x1F000..=0x1FAFF)
        }
        UnicodeProp::Separator => matches!(
            cp,
            0x0020 | 0x00A0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000
        ),
        UnicodeProp::SpaceSeparator => matches!(
            cp,
            0x0020 | 0x00A0 | 0x1680 | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000
        ),
        UnicodeProp::LineSeparator => cp == 0x2028,
        UnicodeProp::ParagraphSeparator => cp == 0x2029,
        UnicodeProp::Control => ch.is_some_and(char::is_control),
        UnicodeProp::Format => is_format(cp),
        UnicodeProp::Surrogate => (0xD800..=0xDFFF).contains(&cp),
        UnicodeProp::PrivateUse => {
            matches!(cp, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
        }
        UnicodeProp::Unassigned => is_unassigned(cp),
        UnicodeProp::Mark => is_mark(cp),
        UnicodeProp::NonspacingMark => {
            matches!(cp, 0x0300..=0x036F | 0x0483..=0x0487 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20DC | 0x20E1 | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F)
        }
        UnicodeProp::SpacingMark => {
            matches!(cp, 0x0903 | 0x093B | 0x093E..=0x0940 | 0x0949..=0x094C | 0x094E..=0x094F | 0x0982..=0x0983)
        }
        UnicodeProp::EnclosingMark => {
            matches!(cp, 0x0488..=0x0489 | 0x20DD..=0x20E0 | 0x20E2..=0x20E4 | 0xA670..=0xA672)
        }
        UnicodeProp::Other => {
            ch.is_some_and(char::is_control) || is_format(cp) || (0xD800..=0xDFFF).contains(&cp)
        }
        UnicodeProp::IdStart => {
            ch.is_some_and(char::is_alphabetic)
                || matches!(cp, 0x1885 | 0x1886 | 0x2118 | 0x212E | 0x309B | 0x309C)
        }
        UnicodeProp::IdContinue => {
            ch.is_some_and(char::is_alphanumeric)
                || cp == b'_' as u32
                || matches!(cp, 0x00B7 | 0x0387 | 0x1369..=0x1371 | 0x1885 | 0x1886 | 0x19DA | 0x200C | 0x200D | 0x2118 | 0x212E | 0x309B | 0x309C | 0x0300..=0x036F)
        }
        UnicodeProp::ScriptLatin => {
            matches!(cp, 0x41..=0x5A | 0x61..=0x7A | 0x00AA | 0x00BA | 0x00C0..=0x00D6 | 0x00D8..=0x00F6 | 0x00F8..=0x02B8 | 0x1D00..=0x1D25 | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFF21..=0xFF3A | 0xFF41..=0xFF5A)
        }
        UnicodeProp::ScriptHan => is_han(cp),
        UnicodeProp::ScriptCommon => {
            matches!(cp, 0x0000..=0x0040 | 0x005B..=0x0060 | 0x007B..=0x00A9 | 0x00AB..=0x00B9 | 0x00BB..=0x00BF | 0x00D7 | 0x00F7 | 0x2000..=0x206F | 0x20A0..=0x2BFF | 0x3000..=0x3004 | 0x3008..=0x3020 | 0x3030..=0x3037)
        }
        UnicodeProp::ScriptInherited => {
            matches!(cp, 0x0300..=0x036F | 0x0485..=0x0486 | 0x064B..=0x0655 | 0x0670 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200C..=0x200D | 0x20D0..=0x20F0 | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F)
        }
        UnicodeProp::ScriptGreek => {
            matches!(cp, 0x0370..=0x0373 | 0x0375..=0x0377 | 0x037A..=0x037D | 0x037F | 0x0384 | 0x0386 | 0x0388..=0x038A | 0x038C | 0x038E..=0x03A1 | 0x03A3..=0x03E1 | 0x03F0..=0x03FF | 0x1F00..=0x1FFF)
        }
        UnicodeProp::ScriptCyrillic => {
            matches!(cp, 0x0400..=0x0484 | 0x0487..=0x052F | 0x1C80..=0x1C8A | 0x2DE0..=0x2DFF | 0xA640..=0xA69F)
        }
        UnicodeProp::ScriptHiragana => {
            matches!(cp, 0x3041..=0x3096 | 0x309D..=0x309F | 0x1B001..=0x1B11F)
        }
        UnicodeProp::ScriptKatakana => {
            matches!(cp, 0x30A1..=0x30FA | 0x30FD..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF6F | 0xFF71..=0xFF9D | 0x1B000)
        }
        UnicodeProp::ScriptArabic => {
            matches!(cp, 0x0600..=0x0604 | 0x0606..=0x060B | 0x060D..=0x061A | 0x061C..=0x061E | 0x0620..=0x063F | 0x0641..=0x064A | 0x0656..=0x066F | 0x0671..=0x06DC | 0x06DE..=0x06FF | 0xFB50..=0xFD3D | 0xFE70..=0xFEFC)
        }
        UnicodeProp::ScriptHebrew => {
            matches!(cp, 0x0591..=0x05C7 | 0x05D0..=0x05EA | 0x05EF..=0x05F4 | 0xFB1D..=0xFB4F)
        }
        UnicodeProp::ScriptHangul => {
            matches!(cp, 0x1100..=0x11FF | 0x3131..=0x318E | 0xA960..=0xA97C | 0xAC00..=0xD7A3 | 0xD7B0..=0xD7FF | 0xFFA0..=0xFFDC)
        }
        UnicodeProp::ScriptDevanagari => {
            matches!(cp, 0x0900..=0x0950 | 0x0955..=0x0963 | 0x0966..=0x097F | 0xA8E0..=0xA8FF)
        }
        UnicodeProp::Dash => is_dash(cp),
        UnicodeProp::BidiControl => {
            matches!(cp, 0x061C | 0x200E..=0x200F | 0x202A..=0x202E | 0x2066..=0x2069)
        }
        UnicodeProp::DefaultIgnorable => {
            matches!(cp, 0x00AD | 0x034F | 0x061C | 0x17B4..=0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFE00..=0xFE0F | 0xFEFF | 0xE0100..=0xE01EF)
        }
        UnicodeProp::Deprecated => {
            matches!(cp, 0x0149 | 0x0673 | 0x0F77 | 0x0F79 | 0x17A3..=0x17A4 | 0x206A..=0x206F | 0x2329..=0x232A)
        }
        UnicodeProp::Diacritic => {
            is_mark(cp)
                || matches!(
                    cp,
                    0x005E | 0x0060 | 0x00A8 | 0x00AF | 0x00B4 | 0x00B7..=0x00B8
                )
        }
        UnicodeProp::Extender => {
            matches!(cp, 0x00B7 | 0x02D0..=0x02D1 | 0x0640 | 0x0E46 | 0x0EC6 | 0x3005 | 0x3031..=0x3035 | 0x309D..=0x309E | 0x30FC..=0x30FE)
        }
        UnicodeProp::JoinControl => matches!(cp, 0x200C | 0x200D),
        UnicodeProp::Noncharacter => is_nonchar(cp),
        UnicodeProp::PatternSyntax => {
            matches!(cp, 0x0021..=0x002F | 0x003A..=0x0040 | 0x005B..=0x005E | 0x0060 | 0x007B..=0x007E | 0x00A1..=0x00A7 | 0x00AB | 0x00B0..=0x00B1 | 0x00B6 | 0x00BB | 0x00BF | 0x00D7 | 0x00F7 | 0x2010..=0x2027 | 0x2030..=0x205E | 0x2190..=0x2BFF)
        }
        UnicodeProp::PatternWhiteSpace => {
            matches!(cp, 0x0009..=0x000D | 0x0020 | 0x0085 | 0x200E..=0x200F | 0x2028..=0x2029)
        }
        UnicodeProp::QuotationMark => {
            matches!(cp, 0x0022 | 0x0027 | 0x00AB | 0x00BB | 0x2018..=0x201F | 0x2039..=0x203A | 0x300C..=0x300F | 0xFF02 | 0xFF07)
        }
        UnicodeProp::SentenceTerminal => {
            matches!(cp, 0x0021 | 0x002E | 0x003F | 0x0589 | 0x061F | 0x06D4 | 0x0964..=0x0965 | 0x203C..=0x203D | 0x2047..=0x2049 | 0x3002 | 0xFF01 | 0xFF0E | 0xFF1F)
        }
        UnicodeProp::TerminalPunctuation => {
            matches!(cp, 0x0021 | 0x002C | 0x002E | 0x003A..=0x003B | 0x003F | 0x037E | 0x0387 | 0x0589 | 0x060C | 0x061B | 0x061F | 0x06D4 | 0x3001..=0x3002 | 0xFF01 | 0xFF0C | 0xFF0E | 0xFF1A..=0xFF1B | 0xFF1F)
        }
        UnicodeProp::UnifiedIdeograph => {
            matches!(cp, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFA0E..=0xFA0F | 0xFA11 | 0xFA13..=0xFA14 | 0xFA1F | 0xFA21 | 0xFA23..=0xFA24 | 0xFA27..=0xFA29 | 0x20000..=0x2A6DF | 0x2A700..=0x2B81D | 0x2B820..=0x2CEAD | 0x2CEB0..=0x2EBE0 | 0x2EBF0..=0x2EE5D | 0x30000..=0x3134A | 0x31350..=0x323AF)
        }
        UnicodeProp::VariationSelector => {
            matches!(cp, 0x180B..=0x180D | 0x180F | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF)
        }
        UnicodeProp::Emoji => {
            matches!(cp, 0x0023 | 0x002A | 0x0030..=0x0039 | 0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x2199 | 0x21A9..=0x21AA | 0x231A..=0x231B | 0x23E9..=0x23F3 | 0x24C2 | 0x25AA..=0x25AB | 0x25B6 | 0x25C0 | 0x25FB..=0x25FE | 0x2600..=0x27BF | 0x2934..=0x2935 | 0x2B05..=0x2B07 | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55 | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x1F000..=0x1FAFF)
        }
        UnicodeProp::Cased => {
            ch.is_some_and(|c| c.is_lowercase() || c.is_uppercase())
                || matches!(cp, 0x01C5 | 0x01C8 | 0x01CB | 0x01F2)
        }
        UnicodeProp::CaseIgnorable => {
            is_mark(cp)
                || is_format(cp)
                || matches!(cp, 0x0027 | 0x002E | 0x003A | 0x005E | 0x0060 | 0x00A8 | 0x00AD | 0x00AF | 0x00B4 | 0x00B7..=0x00B8 | 0x2018..=0x2019 | 0x2024 | 0x2027 | 0xFE13 | 0xFE52 | 0xFE55 | 0xFF07 | 0xFF0E | 0xFF1A)
        }
        UnicodeProp::Math => {
            matches!(cp, 0x002B | 0x003C..=0x003E | 0x005E | 0x007C | 0x007E | 0x00AC | 0x00B1 | 0x00D7 | 0x00F7 | 0x2190..=0x2194 | 0x2200..=0x22FF | 0x27C0..=0x27EF | 0x2980..=0x2AFF | 0xFF0B | 0xFF1C..=0xFF1E | 0xFF3E | 0xFF5C | 0xFF5E)
        }
    }
}

fn match_class_items(items: &[ClassItem], cp: u32, flags: RegexFlags) -> bool {
    let is_bmp = cp <= 0xFFFF;
    let u = cp as u16;
    for item in items {
        let hit = match item {
            ClassItem::Single(c) => is_bmp && unit_eq(u, *c, flags.ignore_case),
            ClassItem::SingleCp(c) => cp == *c,
            ClassItem::Range(lo, hi) => {
                if !is_bmp {
                    false
                } else if flags.ignore_case {
                    let fu = fold_case(u);
                    fu >= fold_case(*lo) && fu <= fold_case(*hi)
                } else {
                    u >= *lo && u <= *hi
                }
            }
            ClassItem::Builtin(kind) => is_bmp && match_builtin(*kind, u),
            ClassItem::Unicode { prop, negated } => match_unicode_prop(*prop, cp) ^ *negated,
            ClassItem::Nested { negated, items } => match_class_items(items, cp, flags) ^ *negated,
        };
        if hit {
            return true;
        }
    }
    false
}

fn match_single_at(node: &Node, input: &[u16], pos: usize, flags: RegexFlags) -> Option<usize> {
    let unicode = flags.unicode || flags.unicode_sets;
    let (cp, width) = decode_cp_at(input, pos, unicode)?;
    let hit = match node {
        Node::Literal(ch) => cp <= 0xFFFF && unit_eq(cp as u16, *ch, flags.ignore_case),
        Node::Any => flags.dot_all || cp > 0xFFFF || !is_line_term(cp as u16),
        Node::Builtin(kind) => cp <= 0xFFFF && match_builtin(*kind, cp as u16),
        Node::Unicode { prop, negated } => match_unicode_prop(*prop, cp) ^ *negated,
        Node::CharClass { negated, items } => match_class_items(items, cp, flags) ^ *negated,
        _ => return None,
    };
    hit.then_some(width)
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
        let mut widths: Vec<usize> = Vec::new();
        let track_widths = self.flags.unicode || self.flags.unicode_sets;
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
            if let Some(w) = match_single_at(body, self.input, cur, self.flags) {
                if track_widths {
                    widths.push(w);
                }
                cur += w;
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
            cur -= if track_widths {
                widths.pop().unwrap_or(1)
            } else {
                1
            };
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
                if let Some(w) = match_single_at(node, self.input, pos, self.flags) {
                    cont(self, pos + w)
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
        let unicode = self.flags.unicode || self.flags.unicode_sets;
        for start in start_pos..=max_start {
            if unicode
                && start > 0
                && input
                    .get(start - 1)
                    .is_some_and(|&hi| (0xD800..=0xDBFF).contains(&hi))
                && input
                    .get(start)
                    .is_some_and(|&lo| (0xDC00..=0xDFFF).contains(&lo))
            {
                continue;
            }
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
