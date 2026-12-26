//! Mapas v3 externos. Las coordenadas públicas empiezan en uno.
use alloc::{string::String, vec::Vec};

type Parsed<T> = Result<T, &'static str>;
const INVALID: &str = "mapa de fuentes inválido";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OriginalLocation<'a> {
    pub source: &'a str,
    pub line: u32,
    pub column: u32,
    pub name: Option<&'a str>,
}
#[derive(Clone, Debug)]
struct MappingSegment {
    gen_col: u32,
    source_idx: Option<u32>,
    orig_line: u32,
    orig_col: u32,
    name_idx: Option<u32>,
}
#[derive(Clone, Debug)]
pub struct SourceMap {
    sources: Vec<String>,
    names: Vec<String>,
    lines: Vec<Vec<MappingSegment>>,
}

fn vlq(bytes: &mut core::str::Bytes<'_>) -> Parsed<i64> {
    let mut value = 0u64;
    for shift in (0..=30).step_by(5) {
        let digit = match bytes.next().ok_or(INVALID)? {
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'a'..=b'z' => c - b'a' + 26,
            c @ b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(INVALID),
        };
        value |= u64::from(digit & 31) << shift;
        if digit & 32 == 0 {
            let magnitude = i64::from(u32::try_from(value).map_err(|_| INVALID)? >> 1);
            return Ok(if value & 1 == 0 {
                magnitude
            } else if magnitude == 0 {
                i32::MIN.into()
            } else {
                -magnitude
            });
        }
    }
    Err(INVALID)
}

impl SourceMap {
    pub fn parse(json: &str) -> Parsed<Self> {
        let mut input = Json(json);
        input.require('{')?;
        let (mut version, mut sources, mut names, mut mappings) = (false, None, None, None);
        loop {
            let key = input.string()?;
            input.require(':')?;
            match key.as_str() {
                "version" if !version => {
                    input.require('3')?;
                    version = true
                }
                "sources" if sources.is_none() => sources = Some(input.strings()?),
                "names" if names.is_none() => names = Some(input.strings()?),
                "mappings" if mappings.is_none() => mappings = Some(input.string()?),
                "version" | "sources" | "names" | "mappings" => return Err(INVALID),
                _ => input.skip(0)?,
            }
            if input.take('}') {
                break;
            }
            input.require(',')?;
        }
        if !version || !input.rest().is_empty() {
            return Err(INVALID);
        }
        let sources = sources.ok_or(INVALID)?;
        let names = names.unwrap_or_default();
        let mut lines = Vec::new();
        let mut state = [0u32; 5];
        for line in mappings.ok_or(INVALID)?.split(';') {
            state[0] = 0;
            let mut segments = Vec::new();
            if !line.is_empty() {
                for segment in line.split(',') {
                    let mut bytes = segment.bytes();
                    let mut count = 0;
                    while bytes.len() != 0 {
                        let slot = state.get_mut(count).ok_or(INVALID)?;
                        *slot = u32::try_from(i64::from(*slot) + vlq(&mut bytes)?)
                            .map_err(|_| INVALID)?;
                        count += 1;
                    }
                    let [gen_col, source, orig_line, orig_col, name] = state;
                    if !matches!(count, 1 | 4 | 5)
                        || gen_col == u32::MAX
                        || count > 1
                            && (source as usize >= sources.len()
                                || orig_line == u32::MAX
                                || orig_col == u32::MAX)
                        || count == 5 && name as usize >= names.len()
                    {
                        return Err(INVALID);
                    }
                    segments.push(MappingSegment {
                        gen_col,
                        source_idx: (count > 1).then_some(source),
                        orig_line,
                        orig_col,
                        name_idx: (count == 5).then_some(name),
                    });
                }
                segments.sort_by_key(|s| s.gen_col);
            }
            lines.push(segments);
        }
        Ok(Self {
            sources,
            names,
            lines,
        })
    }
    pub fn lookup(&self, line: u32, col: u32) -> Option<OriginalLocation<'_>> {
        let segments = self.lines.get(line.checked_sub(1)? as usize)?;
        let column = col.checked_sub(1)?;
        let index = segments
            .partition_point(|s| s.gen_col <= column)
            .checked_sub(1)?;
        let s = &segments[index];
        Some(OriginalLocation {
            source: self.sources.get(s.source_idx? as usize)?,
            line: s.orig_line + 1,
            column: s.orig_col + 1,
            name: s.name_idx.map(|n| self.names[n as usize].as_str()),
        })
    }
}

// El lector de depuración no crea objetos en el heap del programa inspeccionado.
struct Json<'a>(&'a str);
impl Json<'_> {
    fn rest(&mut self) -> &str {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
        self.0
    }
    fn take(&mut self, c: char) -> bool {
        self.rest();
        if let Some(s) = self.0.strip_prefix(c) {
            self.0 = s;
            true
        } else {
            false
        }
    }
    fn require(&mut self, c: char) -> Parsed<()> {
        self.take(c).then_some(()).ok_or(INVALID)
    }
    fn next(&mut self) -> Parsed<char> {
        let c = self.0.chars().next().ok_or(INVALID)?;
        self.0 = &self.0[c.len_utf8()..];
        Ok(c)
    }
    fn hex(&mut self) -> Parsed<u32> {
        let mut n = 0;
        for _ in 0..4 {
            n = n * 16 + self.next()?.to_digit(16).ok_or(INVALID)?
        }
        Ok(n)
    }
    fn string(&mut self) -> Parsed<String> {
        self.require('"')?;
        let mut out = String::new();
        loop {
            let c = match self.next()? {
                '"' => return Ok(out),
                '\\' => match self.next()? {
                    c @ ('"' | '/' | '\\') => c,
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        let mut n = self.hex()?;
                        if (0xd800..=0xdbff).contains(&n) {
                            if self.next()? != '\\' || self.next()? != 'u' {
                                return Err(INVALID);
                            }
                            let low = self.hex()?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return Err(INVALID);
                            }
                            n = 0x10000 + ((n - 0xd800) << 10) + low - 0xdc00;
                        }
                        char::from_u32(n).ok_or(INVALID)?
                    }
                    _ => return Err(INVALID),
                },
                c if c < ' ' => return Err(INVALID),
                c => c,
            };
            out.push(c)
        }
    }
    fn strings(&mut self) -> Parsed<Vec<String>> {
        self.require('[')?;
        let mut out = Vec::new();
        if !self.take(']') {
            loop {
                out.push(self.string()?);
                if self.take(']') {
                    break;
                }
                self.require(',')?
            }
        }
        Ok(out)
    }
    fn digits(&mut self) -> Parsed<()> {
        let n = self.0.len();
        self.0 = self.0.trim_start_matches(|c: char| c.is_ascii_digit());
        (n != self.0.len()).then_some(()).ok_or(INVALID)
    }
    fn skip(&mut self, depth: usize) -> Parsed<()> {
        if depth > 64 {
            return Err(INVALID);
        }
        let object = self.take('{');
        if object || self.take('[') {
            let close = if object { '}' } else { ']' };
            if !self.take(close) {
                loop {
                    if object {
                        self.string()?;
                        self.require(':')?
                    }
                    self.skip(depth + 1)?;
                    if self.take(close) {
                        break;
                    }
                    self.require(',')?
                }
            }
        } else if self.rest().starts_with('"') {
            self.string()?;
        } else {
            for literal in ["null", "true", "false"] {
                if let Some(rest) = self.0.strip_prefix(literal) {
                    self.0 = rest;
                    return Ok(());
                }
            }
            self.0 = self.0.strip_prefix('-').unwrap_or(self.0);
            if let Some(s) = self.0.strip_prefix('0') {
                self.0 = s
            } else {
                self.digits()?
            }
            if let Some(s) = self.0.strip_prefix('.') {
                self.0 = s;
                self.digits()?
            }
            if let Some(s) = self.0.strip_prefix(['e', 'E']) {
                self.0 = s.strip_prefix(['+', '-']).unwrap_or(s);
                self.digits()?
            }
        }
        Ok(())
    }
}
