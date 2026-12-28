// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: LGPL-3.0-or-later
// For original project contributions; see COPYRIGHT.
//! Binary and ASCII USB-PD PDO decoding and reconciliation for `pd pdo` replies.

use crate::protocol::pd::Pdo as WirePdo;
use crate::text::{
    avs_current_ma, format_avs_label, make_pdo, parse_pdos, sanitize_trigger_text, spr_avs_pdos,
};
use crate::types::TriggerPdo;

fn fixed_kind(pos: u8, voltage_mv: u32) -> &'static str {
    if pos >= 8 || voltage_mv > 20_000 {
        "epr_fixed"
    } else {
        "fixed"
    }
}

fn wire_one(pos: u8, p: &WirePdo) -> Vec<TriggerPdo> {
    match p {
        WirePdo::Fixed {
            voltage_mv,
            max_current_ma,
            ..
        } => vec![make_pdo(
            pos,
            fixed_kind(pos, *voltage_mv),
            *voltage_mv,
            *voltage_mv,
            Some(*max_current_ma),
            false,
        )],
        WirePdo::Pps {
            min_voltage_mv,
            max_voltage_mv,
            max_current_ma,
        } => vec![make_pdo(
            pos,
            "pps",
            *min_voltage_mv,
            *max_voltage_mv,
            Some(*max_current_ma),
            true,
        )],
        WirePdo::Avs {
            min_voltage_mv,
            max_voltage_mv,
            pdp_w,
            epr,
            max_current_9v_15v_ma,
            max_current_15v_20v_ma,
        } => {
            if *epr {
                let pdp = (*pdp_w > 0).then_some(*pdp_w);
                let cur = avs_current_ma(None, None, pdp, *max_voltage_mv);
                let mut rec = make_pdo(pos, "epr_avs", *min_voltage_mv, *max_voltage_mv, cur, true);
                rec.max_power_mw = pdp.map(|w| w * 1000);
                rec.label = format_avs_label(
                    pos,
                    "epr_avs",
                    *min_voltage_mv,
                    *max_voltage_mv,
                    None,
                    None,
                    pdp,
                );
                vec![rec]
            } else {
                spr_avs_pdos(
                    pos,
                    "spr_avs",
                    *max_current_9v_15v_ma,
                    *max_current_15v_20v_ma,
                )
            }
        }
        WirePdo::Battery {
            min_voltage_mv,
            max_voltage_mv,
            max_power_mw,
        } => {
            let mut rec = make_pdo(pos, "battery", *min_voltage_mv, *max_voltage_mv, None, true);
            rec.max_power_mw = (*max_power_mw > 0).then_some(*max_power_mw);
            vec![rec]
        }
        WirePdo::Variable {
            min_voltage_mv,
            max_voltage_mv,
            max_current_ma,
        } => vec![make_pdo(
            pos,
            "variable",
            *min_voltage_mv,
            *max_voltage_mv,
            Some(*max_current_ma),
            true,
        )],
        WirePdo::Unknown(_) => Vec::new(),
    }
}

/// Map sniffed capability objects to requestable PDOs, keeping 1-based positions.
pub fn wire_pdos(pdos: &[WirePdo]) -> Vec<TriggerPdo> {
    pdos.iter()
        .enumerate()
        .flat_map(|(i, p)| wire_one((i + 1) as u8, p))
        .collect()
}

fn wire_pdos_indexed(pdos: &[(u8, WirePdo)]) -> Vec<TriggerPdo> {
    pdos.iter().flat_map(|(pos, p)| wire_one(*pos, p)).collect()
}

fn pdo_voltage_ok(p: &WirePdo) -> bool {
    let (min, max) = match p {
        WirePdo::Fixed { voltage_mv, .. } => (*voltage_mv, *voltage_mv),
        WirePdo::Battery {
            min_voltage_mv,
            max_voltage_mv,
            ..
        }
        | WirePdo::Variable {
            min_voltage_mv,
            max_voltage_mv,
            ..
        }
        | WirePdo::Pps {
            min_voltage_mv,
            max_voltage_mv,
            ..
        }
        | WirePdo::Avs {
            min_voltage_mv,
            max_voltage_mv,
            ..
        } => (*min_voltage_mv, *max_voltage_mv),
        WirePdo::Unknown(_) => return false,
    };
    min > 0 && max > 0 && max <= 50_000 && min <= max
}

const MAX_BINARY_PDO_COUNT: usize = 15;
const MAX_LEADING_PADDING: usize = 8;

/// Leading whitespace / control padding the firmware may insert after `pdo:N`.
/// Do NOT include `,` / `;` — those can be valid LE object bytes (e.g. 5V/3A starts with 0x2C).
fn is_pdo_padding(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x00)
}

fn pdo_word_ok(word: u32, slot: u8, pdo: &WirePdo) -> bool {
    if !pdo_voltage_ok(pdo) {
        return false;
    }
    match pdo {
        WirePdo::Fixed {
            voltage_mv,
            max_current_ma,
            ..
        } => {
            if *max_current_ma == 0 || (word & (1 << 22)) != 0 {
                return false;
            }
            if slot == 1 {
                *voltage_mv == 5000
            } else {
                // USB-PD Table 6-9: bits 29..22 are reserved (0) on Fixed PDOs after PDO 1.
                (word >> 22) & 0xFF == 0
            }
        }
        WirePdo::Battery { max_power_mw, .. } => slot > 1 && *max_power_mw > 0,
        WirePdo::Variable { max_current_ma, .. } => slot > 1 && *max_current_ma > 0,
        WirePdo::Pps { max_current_ma, .. } => slot > 1 && *max_current_ma > 0,
        WirePdo::Avs {
            pdp_w,
            epr,
            max_current_9v_15v_ma,
            max_current_15v_20v_ma,
            ..
        } => {
            slot > 1
                && if *epr {
                    *pdp_w > 0
                } else {
                    max_current_9v_15v_ma.is_some() || max_current_15v_20v_ma.is_some()
                }
        }
        WirePdo::Unknown(_) => false,
    }
}

fn pdo_word_clean(word: u32, pdo: &WirePdo) -> bool {
    match pdo {
        WirePdo::Fixed {
            voltage_mv,
            max_current_ma,
            ..
        } => *voltage_mv >= 5000 && *max_current_ma <= 5000,
        WirePdo::Pps {
            min_voltage_mv,
            max_voltage_mv,
            max_current_ma,
        } => {
            (word & 0x0601_0080) == 0
                && *min_voltage_mv < *max_voltage_mv
                && *max_current_ma <= 5000
        }
        WirePdo::Avs {
            min_voltage_mv,
            max_voltage_mv,
            pdp_w,
            epr: true,
            ..
        } => (word & (1 << 16)) == 0 && *min_voltage_mv < *max_voltage_mv && *pdp_w <= 240,
        WirePdo::Avs {
            epr: false,
            max_current_9v_15v_ma,
            max_current_15v_20v_ma,
            ..
        } => {
            (word & 0x03F0_0000) == 0
                && max_current_9v_15v_ma.is_none_or(|a| a <= 5000)
                && max_current_15v_20v_ma.is_none_or(|a| a <= 5000)
        }
        WirePdo::Battery {
            min_voltage_mv,
            max_voltage_mv,
            ..
        } => *min_voltage_mv < *max_voltage_mv,
        WirePdo::Variable {
            min_voltage_mv,
            max_voltage_mv,
            max_current_ma,
        } => *min_voltage_mv < *max_voltage_mv && *max_current_ma <= 5000,
        WirePdo::Unknown(_) => false,
    }
}

fn is_clean_stream_end(raw: &[u8], pos: usize) -> bool {
    match raw.get(pos) {
        None => true,
        Some(&b) => matches!(b, b'\r' | b'\n' | b' ' | b'\t') || b.is_ascii_alphabetic(),
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct CandidateScore {
    clean: usize,
    parsed: usize,
    max_pos: u8,
    exact_slots: bool,
    clean_end: bool,
    packed: bool,
    lead: std::cmp::Reverse<usize>,
}

struct BinaryCandidate {
    declared: usize,
    parsed: Vec<(u8, WirePdo)>,
    score: CandidateScore,
}

fn try_parse_pdo_stream(
    raw: &[u8],
    start: usize,
    declared: usize,
    newline_delimited: bool,
    lead: usize,
) -> Option<BinaryCandidate> {
    let mut pos = start;
    let mut slot: u8 = 0;
    let mut parsed = Vec::new();
    let mut clean = 0usize;
    while (slot as usize) < declared {
        if newline_delimited && slot > 0 {
            // Consume at most one line break between words so valid LE byte-0 values
            // (0x09, 0x0A, 0x0B, 0x0D, 0x20) are never eaten.
            if raw.get(pos..pos + 2) == Some(b"\r\n") {
                pos += 2;
            } else if raw.get(pos) == Some(&b'\n') {
                pos += 1;
            }
        }
        if pos + 4 > raw.len() {
            break;
        }
        let word = u32::from_le_bytes([raw[pos], raw[pos + 1], raw[pos + 2], raw[pos + 3]]);
        pos += 4;
        slot = slot.saturating_add(1);
        if word == 0 {
            if slot == 1 {
                break;
            }
            continue;
        }
        let pdo = WirePdo::parse(word);
        if !pdo_word_ok(word, slot, &pdo) {
            break;
        }
        if pdo_word_clean(word, &pdo) {
            clean += 1;
        }
        parsed.push((slot, pdo));
    }
    if parsed.is_empty() {
        return None;
    }
    let max_pos = parsed.iter().map(|(p, _)| *p).max().unwrap_or(0);
    let score = CandidateScore {
        clean,
        parsed: parsed.len(),
        max_pos,
        exact_slots: slot as usize == declared,
        clean_end: is_clean_stream_end(raw, pos),
        packed: !newline_delimited,
        lead: std::cmp::Reverse(lead),
    };
    Some(BinaryCandidate {
        declared,
        parsed,
        score,
    })
}

fn parse_bounded_decimal(digits: &[u8]) -> Option<usize> {
    if digits.is_empty() {
        return None;
    }
    let mut value: usize = 0;
    for &b in digits {
        let digit = usize::from(b.checked_sub(b'0')?);
        value = value.checked_mul(10)?.checked_add(digit)?;
        if value > MAX_BINARY_PDO_COUNT {
            return None;
        }
    }
    (value > 0).then_some(value)
}

fn parse_marker_block(raw: &[u8], after_marker: usize) -> Option<BinaryCandidate> {
    let digit_end = raw[after_marker..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count()
        + after_marker;
    let digit_len = digit_end - after_marker;
    // A valid count is 1..=15 (1..=2 digits), optionally abutting PDO 1 bytes.
    // Long ASCII digit runs (e.g. `pdo:123456789012345678901`) are not binary PDO tails.
    if digit_len == 0 || digit_len > 5 {
        return None;
    }

    let mut best: Option<BinaryCandidate> = None;
    for prefix_len in 1..=digit_len.min(2) {
        let Some(declared) = parse_bounded_decimal(&raw[after_marker..after_marker + prefix_len])
        else {
            continue;
        };
        let after_digits = after_marker + prefix_len;
        let pad_len = raw[after_digits..]
            .iter()
            .take_while(|&&b| is_pdo_padding(b))
            .count()
            .min(MAX_LEADING_PADDING);
        let max_lead = (pad_len + 3).min(raw.len().saturating_sub(after_digits));
        for lead in 0..=max_lead {
            let start = after_digits + lead;
            for newline_delimited in [false, true] {
                if let Some(cand) =
                    try_parse_pdo_stream(raw, start, declared, newline_delimited, lead)
                {
                    if best.as_ref().is_none_or(|b| cand.score > b.score) {
                        best = Some(cand);
                    }
                }
            }
        }
    }
    best
}

fn pdo_marker_positions(raw: &[u8]) -> Vec<usize> {
    const MARKER: &[u8] = b"pdo:";
    raw.windows(MARKER.len())
        .enumerate()
        .filter_map(|(i, w)| w.eq_ignore_ascii_case(MARKER).then_some(i + MARKER.len()))
        .collect()
}

/// Decode KM003C CDC `pd pdo` binary tails: ASCII `pdo:N` followed by LE u32 objects.
/// Firmware may emit multiple `pdo:N` updates (e.g. SPR then EPR) and optional line breaks.
pub(super) fn parse_binary_pdos(raw: &[u8]) -> Vec<TriggerPdo> {
    let mut best: Vec<TriggerPdo> = Vec::new();
    for after_marker in pdo_marker_positions(raw) {
        let Some(cand) = parse_marker_block(raw, after_marker) else {
            continue;
        };
        let pdos = wire_pdos_indexed(&cand.parsed);
        if !pdos.is_empty() && pdo_list_score(&pdos) >= pdo_list_score(&best) {
            best = pdos;
        }
    }
    best
}

fn pdo_list_score(pdos: &[TriggerPdo]) -> (u8, usize) {
    let max_pos = pdos.iter().map(|p| p.position).max().unwrap_or(0);
    (max_pos, pdos.len())
}

pub(super) fn merge_trigger_pdos(a: Vec<TriggerPdo>, b: Vec<TriggerPdo>) -> Vec<TriggerPdo> {
    if pdo_list_score(&b) > pdo_list_score(&a) {
        b
    } else {
        a
    }
}

pub(super) fn pick_trigger_pdos(
    binary: Vec<TriggerPdo>,
    ascii: Vec<TriggerPdo>,
) -> Vec<TriggerPdo> {
    merge_trigger_pdos(binary, ascii)
}

fn declared_count_at_marker(raw: &[u8], after_marker: usize) -> Option<u8> {
    if let Some(cand) = parse_marker_block(raw, after_marker) {
        return u8::try_from(cand.declared).ok();
    }
    let digit_end = raw[after_marker..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count()
        + after_marker;
    let digits = &raw[after_marker..digit_end];
    if let Some(count) = parse_bounded_decimal(digits) {
        return u8::try_from(count).ok();
    }
    // Truncated binary tail whose byte 0 was an ASCII digit (e.g. `pdo:9` + `0x32, 0x90`).
    if digits.len() == 2 && raw.get(digit_end).is_some_and(|b| !b.is_ascii_whitespace()) {
        return parse_bounded_decimal(&digits[..1]).and_then(|c| u8::try_from(c).ok());
    }
    None
}

pub(super) fn pdo_reply_incomplete(pdos: &[TriggerPdo], raw: &[u8]) -> bool {
    if pdos.is_empty() {
        return true;
    }
    let max_pos = pdos.iter().map(|p| p.position).max().unwrap_or(0);
    // Zero words are legal EPR padding. Count occupied positions across all updates, not visible rows.
    pdo_marker_positions(raw)
        .into_iter()
        .filter_map(|after_marker| declared_count_at_marker(raw, after_marker))
        .max()
        .is_some_and(|count| count > max_pos)
}

pub(super) fn decode_pd_pdos(pdo: &str, raw: &[u8]) -> Vec<TriggerPdo> {
    let binary = parse_binary_pdos(raw);
    let ascii = parse_pdos(&sanitize_trigger_text(pdo));
    pick_trigger_pdos(binary, ascii)
}
