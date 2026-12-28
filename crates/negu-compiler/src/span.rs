//! Posiciones de origen (`Span`) y mapa de líneas/columnas para diagnósticos y
//! sección `DEBUG` de `.nbc`.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    #[inline]
    pub const fn new(start: usize, end: usize) -> Self {
        Self {
            start: start as u32,
            end: end as u32,
        }
    }

    #[inline]
    pub const fn merge(self, other: Self) -> Self {
        Self {
            start: if self.start < other.start {
                self.start
            } else {
                other.start
            },
            end: if self.end > other.end {
                self.end
            } else {
                other.end
            },
        }
    }
}

/// Índice de inicios de línea (base 1 para línea y columna).
pub struct LineIndex {
    starts: Vec<u32>,
}

impl LineIndex {
    pub fn empty() -> Self {
        Self { starts: Vec::new() }
    }

    pub fn new(source: &str) -> Self {
        let mut starts = vec![0u32];
        let bytes = source.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\n' => {
                    starts.push((i + 1) as u32);
                    i += 1;
                }
                b'\r' => {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                        i += 2;
                    } else {
                        i += 1;
                    }
                    starts.push(i as u32);
                }
                _ => i += 1,
            }
        }
        Self { starts }
    }

    pub fn line_col(&self, offset: u32) -> (u32, u32) {
        if self.starts.is_empty() {
            return (1, 1);
        }
        let line_idx = match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let col = offset.saturating_sub(self.starts[line_idx]) + 1;
        ((line_idx + 1) as u32, col)
    }
}
