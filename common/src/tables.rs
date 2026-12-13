//! Translations of the static text tables (columns ru, en, ja, pt, zh in the sources), keyed by the English text, for
//! the languages that have no column of their own.
use crate::Lang;

/// The current language's text for the table entry `en`, or `or` (the table's own column) without one.
pub fn extra(en: &str, or: &'static str) -> &'static str {
    text(crate::lang!(), en).unwrap_or(or)
}

pub fn text(l: Lang, en: &str) -> Option<&'static str> {
    Some(match l {
        // languages
        _ => return None,
    })
}
