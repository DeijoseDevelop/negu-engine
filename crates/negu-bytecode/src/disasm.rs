//! Desensamblador `#![no_std]` para `VerifiedModule` (usado por `negu inspect`).

extern crate alloc;

use alloc::string::String;
use core::fmt::Write;

use crate::format::{AtomEntry, Constant, NO_ATOM};
use crate::opcodes::{self, OperandKind, op};
use crate::verify::VerifiedModule;

fn format_atom_preview(atom: &AtomEntry) -> String {
    let mut s = String::new();
    match atom {
        AtomEntry::Latin1(bytes) => {
            for &b in bytes.iter() {
                s.push(b as char);
            }
        }
        AtomEntry::Utf16(units) => {
            for ch in core::char::decode_utf16(units.iter().copied()) {
                match ch {
                    Ok(c) => s.push(c),
                    Err(_) => {
                        let _ = write!(s, "\\uFFFD");
                    }
                }
            }
        }
    }
    s
}

/// Genera una representación textual legible de la cabecera, secciones, tablas
/// y desensamblado de cada función de un `VerifiedModule`.
pub fn disassemble(verified: &VerifiedModule) -> String {
    let mut out = String::new();
    let h = verified.header();
    let _ = writeln!(
        out,
        "NEGU bytecode v{}.{} | features=0x{:x} | size={} B | crc64=0x{:016x}",
        h.major, h.minor, h.features, h.total_len, h.checksum
    );
    let _ = writeln!(out, "Secciones ({}):", h.section_count);
    for s in verified.sections() {
        let _ = writeln!(out, "  {:?}: offset={} len={} B", s.kind, s.offset, s.len);
    }
    let _ = writeln!(
        out,
        "Átomos: {} | Constantes: {} | Funciones: {} (entry={}) | Excepciones: {}",
        verified.atoms().len(),
        verified.constants().len(),
        verified.functions().len(),
        verified.entry_fn(),
        verified.exceptions().len()
    );

    for (fn_idx, f) in verified.functions().iter().enumerate() {
        let name = if f.name_atom == NO_ATOM {
            String::from("<script>")
        } else {
            format_atom_preview(&verified.atoms()[f.name_atom as usize])
        };
        let _ = writeln!(
            out,
            "\nfn #{fn_idx} '{name}' arity={} regs={} upvals={} flags=0x{:x} code={} B:",
            f.arity, f.frame_size, f.upvalue_count, f.flags, f.code_len
        );
        let code = &verified.code()[f.code_offset as usize..(f.code_offset + f.code_len) as usize];
        let mut pc = 0usize;
        while pc < code.len() {
            let start = pc;
            let first = code[pc];
            pc += 1;
            let (opcode, wide) = if first == op::WIDE {
                let next = code[pc];
                pc += 1;
                (next, true)
            } else {
                (first, false)
            };
            let Some(s) = opcodes::spec(opcode) else {
                break;
            };
            if wide {
                let _ = write!(out, "  {start:04}: WIDE {}", s.name);
            } else {
                let _ = write!(out, "  {start:04}: {}", s.name);
            }
            for &kind in s.operands {
                match kind {
                    OperandKind::ImmI8 => {
                        let v = code[pc] as i8;
                        pc += 1;
                        let _ = write!(out, " {v}");
                    }
                    OperandKind::FlagsU8 => {
                        let v = code[pc];
                        pc += 1;
                        let _ = write!(out, " flags=0x{v:x}");
                    }
                    OperandKind::Reg => {
                        let r = read_u16_w(code, &mut pc, wide);
                        let _ = write!(out, " r{r}");
                    }
                    OperandKind::Count => {
                        let n = read_u16_w(code, &mut pc, wide);
                        let _ = write!(out, " argc={n}");
                    }
                    OperandKind::UpvalIdx => {
                        let u = read_u16_w(code, &mut pc, wide);
                        let _ = write!(out, " u{u}");
                    }
                    OperandKind::ConstIdx => {
                        let k = read_u32_w(code, &mut pc, wide);
                        let _ = write!(out, " k{k}");
                        if let Some(c) = verified.constants().get(k as usize) {
                            match *c {
                                Constant::Float64(bits) => {
                                    let _ = write!(out, "({})", f64::from_bits(bits));
                                }
                                Constant::Int32(n) => {
                                    let _ = write!(out, "({n})");
                                }
                                Constant::String(ai) => {
                                    let preview =
                                        format_atom_preview(&verified.atoms()[ai as usize]);
                                    let _ = write!(out, "(\"{preview}\")");
                                }
                                Constant::BigInt(ai) => {
                                    let preview =
                                        format_atom_preview(&verified.atoms()[ai as usize]);
                                    let _ = write!(out, "({preview}n)");
                                }
                                _ => {}
                            }
                        }
                    }
                    OperandKind::AtomIdx => {
                        let a = read_u32_w(code, &mut pc, wide);
                        let preview = format_atom_preview(&verified.atoms()[a as usize]);
                        let _ = write!(out, " '{preview}'");
                    }
                    OperandKind::FnIdx => {
                        let id = read_u32_w(code, &mut pc, wide);
                        let _ = write!(out, " fn#{id}");
                    }
                    OperandKind::JumpTarget => {
                        let target = u32::from_le_bytes([
                            code[pc],
                            code[pc + 1],
                            code[pc + 2],
                            code[pc + 3],
                        ]);
                        pc += 4;
                        let _ = write!(out, " ->{target:04}");
                    }
                }
            }
            let _ = writeln!(out);
        }
        let exc_slice =
            &verified.exceptions()[f.exc_start as usize..(f.exc_start + f.exc_count) as usize];
        for e in exc_slice {
            let _ = writeln!(
                out,
                "  handler {:?}: [{:04}..{:04}) -> {:04} (reg r{})",
                e.kind, e.try_start, e.try_end, e.handler_pc, e.catch_reg
            );
        }
    }
    out
}

fn read_u16_w(code: &[u8], pc: &mut usize, wide: bool) -> u16 {
    if wide {
        let v = u16::from_le_bytes([code[*pc], code[*pc + 1]]);
        *pc += 2;
        v
    } else {
        let v = code[*pc] as u16;
        *pc += 1;
        v
    }
}

fn read_u32_w(code: &[u8], pc: &mut usize, wide: bool) -> u32 {
    if wide {
        let v = u32::from_le_bytes([code[*pc], code[*pc + 1], code[*pc + 2], code[*pc + 3]]);
        *pc += 4;
        v
    } else {
        let v = u16::from_le_bytes([code[*pc], code[*pc + 1]]) as u32;
        *pc += 2;
        v
    }
}
