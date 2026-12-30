//! Subconjunto aditivo `Intl` (`--features intl`, `ADR-0023`): `#![no_std]` +
//! `alloc`, cero dependencias externas y cero `unsafe`.
//!
//! Implementa `Intl.getCanonicalLocales`, `Intl.Locale`, `Intl.NumberFormat`,
//! `Intl.Collator` y `Intl.PluralRules` con tablas mínimas integradas (sin
//! datos CLDR completos, documentado explícitamente en `ADR-0023`).

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;

use negu_gc::{GcError, Heap, NativeFnId};
use negu_runtime::{AtomTable, ObjectHandle, Value};

use crate::{Intrinsics, alloc_native_fn, def_native, native};

/// Canonicaliza una etiqueta BCP 47 mínima (`en-us` → `en-US`, `zh_hans_cn` → `zh-Hans-CN`).
pub fn canonicalize_locale(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("etiqueta de locale vacía");
    }
    let parts: Vec<&str> = trimmed.split(['-', '_']).collect();
    let mut out = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("etiqueta BCP 47 inválida");
        }
        let formatted = if i == 0 {
            if part.len() < 2 || part.len() > 8 {
                return Err("subetiqueta de idioma inválida");
            }
            part.to_ascii_lowercase()
        } else if part.len() == 4 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut chars = part.chars();
            let first = chars.next().unwrap_or(' ').to_ascii_uppercase();
            let mut s = String::new();
            s.push(first);
            for ch in chars {
                s.push(ch.to_ascii_lowercase());
            }
            s
        } else if part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            part.to_ascii_uppercase()
        } else {
            part.to_ascii_lowercase()
        };
        out.push(formatted);
    }
    Ok(out.join("-"))
}

pub fn split_locale(canonical: &str) -> (String, Option<String>, Option<String>) {
    let mut parts = canonical.split('-');
    let lang = parts.next().unwrap_or("und").to_string();
    let mut script = None;
    let mut region = None;
    for p in parts {
        if script.is_none() && p.len() == 4 && p.chars().all(|c| c.is_ascii_alphabetic()) {
            script = Some(p.to_string());
        } else if region.is_none() && p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()) {
            region = Some(p.to_string());
        }
    }
    (lang, script, region)
}

pub fn format_number_locale(
    n: f64,
    locale: &str,
    style: &str,
    currency: &str,
    min_frac: usize,
    max_frac: usize,
    use_grouping: bool,
) -> String {
    if n.is_nan() {
        return String::from("NaN");
    }
    if n.is_infinite() {
        return if n.is_sign_negative() {
            String::from("-∞")
        } else {
            String::from("∞")
        };
    }
    let val = if style == "percent" { n * 100.0 } else { n };
    let negative = val < 0.0;
    let abs_val = if negative { -val } else { val };

    let factor = negu_runtime::pow_f64(10.0, max_frac as f64);
    let rounded = if max_frac <= 12 && factor.is_finite() {
        crate::math::round(abs_val * factor) / factor
    } else {
        abs_val
    };
    let raw = alloc::format!("{rounded:.prec$}", prec = max_frac);
    let (int_part, frac_part_opt) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw.as_str(), None),
    };

    let comma_dec = locale.starts_with("es")
        || locale.starts_with("de")
        || locale.starts_with("fr")
        || locale.starts_with("it")
        || locale.starts_with("pt");
    let group_sep = if locale.starts_with("fr") {
        '\u{202F}'
    } else if comma_dec {
        '.'
    } else {
        ','
    };
    let dec_sep = if comma_dec { ',' } else { '.' };

    let mut int_out = String::new();
    if use_grouping && int_part.len() > 3 {
        let len = int_part.len();
        for (idx, ch) in int_part.chars().enumerate() {
            if idx > 0 && (len - idx).is_multiple_of(3) {
                int_out.push(group_sep);
            }
            int_out.push(ch);
        }
    } else {
        int_out.push_str(int_part);
    }

    let mut frac_out = String::new();
    if let Some(fp) = frac_part_opt {
        let trimmed = fp.trim_end_matches('0');
        let keep = trimmed.len().max(min_frac).min(fp.len());
        frac_out.push_str(&fp[..keep]);
    } else if min_frac > 0 {
        for _ in 0..min_frac {
            frac_out.push('0');
        }
    }

    let mut num = String::new();
    if negative {
        num.push('-');
    }
    if style == "currency" && !currency.is_empty() {
        let sym = match currency {
            "USD" => "$",
            "EUR" => "€",
            "GBP" => "£",
            "JPY" => "¥",
            other => other,
        };
        num.push_str(sym);
    }
    num.push_str(&int_out);
    if !frac_out.is_empty() {
        num.push(dec_sep);
        num.push_str(&frac_out);
    }
    if style == "percent" {
        num.push('%');
    }
    num
}

fn strip_ascii_accent_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let folded = match ch {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'Á' | 'À' | 'Ä' | 'Â' | 'Ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            c => c,
        };
        for lc in folded.to_lowercase() {
            out.push(lc);
        }
    }
    out
}

pub fn collate(a: &str, b: &str, sensitivity: &str) -> i32 {
    let ord = match sensitivity {
        "base" => strip_ascii_accent_lower(a).cmp(&strip_ascii_accent_lower(b)),
        "case" => a.cmp(b),
        "accent" => {
            let la: String = a.chars().flat_map(char::to_lowercase).collect();
            let lb: String = b.chars().flat_map(char::to_lowercase).collect();
            la.cmp(&lb)
        }
        _ => {
            let ba = strip_ascii_accent_lower(a);
            let bb = strip_ascii_accent_lower(b);
            match ba.cmp(&bb) {
                Ordering::Equal => a.cmp(b),
                other => other,
            }
        }
    };
    match ord {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

pub fn plural_select(n: f64, locale: &str, ordinal: bool) -> &'static str {
    if n.is_nan() || n.is_infinite() {
        return "other";
    }
    let abs = if n < 0.0 { -n } else { n };
    let is_int = crate::math::trunc(abs) == abs;
    if ordinal {
        let i = abs as u64;
        if locale.starts_with("en") && is_int {
            let mod10 = i % 10;
            let mod100 = i % 100;
            if mod10 == 1 && mod100 != 11 {
                return "one";
            }
            if mod10 == 2 && mod100 != 12 {
                return "two";
            }
            if mod10 == 3 && mod100 != 13 {
                return "few";
            }
        }
        return "other";
    }
    if locale.starts_with("ru") || locale.starts_with("uk") || locale.starts_with("pl") {
        if is_int {
            let i = abs as u64;
            let mod10 = i % 10;
            let mod100 = i % 100;
            if mod10 == 1 && mod100 != 11 {
                return "one";
            }
            if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                return "few";
            }
            return "many";
        }
        return "other";
    }
    if locale.starts_with("fr") || locale.starts_with("pt") {
        if abs == 0.0 || abs == 1.0 {
            "one"
        } else {
            "other"
        }
    } else if abs == 1.0 {
        "one"
    } else {
        "other"
    }
}

#[allow(clippy::too_many_arguments)]
fn def_intl_ctor(
    heap: &mut Heap,
    atoms: &mut AtomTable,
    boot: &mut crate::BootstrapCache,
    intrinsics: &Intrinsics,
    intl_obj: ObjectHandle,
    name: &str,
    ctor_id: NativeFnId,
    proto: ObjectHandle,
) -> Result<(), GcError> {
    let a_name = atoms.intern_str(name);
    let a_proto = negu_runtime::atom::well_known::PROTOTYPE;
    let a_ctor = negu_runtime::atom::well_known::CONSTRUCTOR;
    let ctor = alloc_native_fn(heap, atoms, boot, intrinsics, name, ctor_id, 1)?;
    heap.set_property(ctor, a_proto, Value::from_object(proto), intrinsics)?;
    heap.set_property(proto, a_ctor, Value::from_object(ctor), intrinsics)?;
    heap.set_property(intl_obj, a_name, Value::from_object(ctor), intrinsics)
}

pub(crate) fn bootstrap_intl(
    heap: &mut Heap,
    atoms: &mut AtomTable,
    boot: &mut crate::BootstrapCache,
    intrinsics: &Intrinsics,
) -> Result<(), GcError> {
    let modern = intrinsics.modern()?;
    let intl_obj = heap.alloc_ordinary(Some(intrinsics.object_proto), intrinsics)?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        intl_obj,
        "getCanonicalLocales",
        native::INTL_GET_CANONICAL_LOCALES,
        1,
    )?;

    def_intl_ctor(
        heap,
        atoms,
        boot,
        intrinsics,
        intl_obj,
        "Locale",
        native::INTL_LOCALE_CTOR,
        modern.intl_locale_proto,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.intl_locale_proto,
        "toString",
        native::INTL_LOCALE_TO_STRING,
        0,
    )?;

    def_intl_ctor(
        heap,
        atoms,
        boot,
        intrinsics,
        intl_obj,
        "NumberFormat",
        native::INTL_NUMBER_FORMAT_CTOR,
        modern.intl_number_format_proto,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.intl_number_format_proto,
        "format",
        native::INTL_NF_FORMAT,
        1,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.intl_number_format_proto,
        "resolvedOptions",
        native::INTL_RESOLVED_OPTIONS,
        0,
    )?;

    def_intl_ctor(
        heap,
        atoms,
        boot,
        intrinsics,
        intl_obj,
        "Collator",
        native::INTL_COLLATOR_CTOR,
        modern.intl_collator_proto,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.intl_collator_proto,
        "compare",
        native::INTL_COLLATOR_COMPARE,
        2,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.intl_collator_proto,
        "resolvedOptions",
        native::INTL_RESOLVED_OPTIONS,
        0,
    )?;

    def_intl_ctor(
        heap,
        atoms,
        boot,
        intrinsics,
        intl_obj,
        "PluralRules",
        native::INTL_PLURAL_RULES_CTOR,
        modern.intl_plural_rules_proto,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.intl_plural_rules_proto,
        "select",
        native::INTL_PR_SELECT,
        1,
    )?;
    def_native(
        heap,
        atoms,
        boot,
        intrinsics,
        modern.intl_plural_rules_proto,
        "resolvedOptions",
        native::INTL_RESOLVED_OPTIONS,
        0,
    )?;

    let a_intl = atoms.intern_str("Intl");
    heap.set_property(
        intrinsics.global_obj,
        a_intl,
        Value::from_object(intl_obj),
        intrinsics,
    )
}
