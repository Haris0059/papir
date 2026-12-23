//! Every piece of visible text, one function each.

use super::Lang;

fn pick(lang: Lang, bs: &'static str, en: &'static str) -> &'static str {
    match lang {
        Lang::Bs => bs,
        Lang::En => en,
    }
}

pub fn print(lang: Lang) -> &'static str {
    pick(lang, "Štampaj", "Print")
}

pub fn save(lang: Lang) -> &'static str {
    pick(lang, "Sačuvaj", "Save")
}

pub fn close(lang: Lang) -> &'static str {
    pick(lang, "Zatvori", "Close")
}
