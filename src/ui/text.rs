//! Every piece of visible text, one function each.

use super::Lang;
use crate::print::Duplex;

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

pub fn cancel(lang: Lang) -> &'static str {
    pick(lang, "Otkaži", "Cancel")
}

pub fn yes(lang: Lang) -> &'static str {
    pick(lang, "Da", "Yes")
}

pub fn no(lang: Lang) -> &'static str {
    pick(lang, "Ne", "No")
}

pub fn printer(lang: Lang) -> &'static str {
    pick(lang, "Štampač", "Printer")
}

pub fn loading_printers(lang: Lang) -> &'static str {
    pick(lang, "Tražim štampače…", "Looking for printers…")
}

pub fn default_printer(lang: Lang) -> &'static str {
    pick(lang, "zadani", "default")
}

pub fn no_default_printer(lang: Lang) -> &'static str {
    pick(
        lang,
        "Nema zadanog štampača; izabran je prvi.",
        "No default printer; the first one is selected.",
    )
}

pub fn pages(lang: Lang) -> &'static str {
    pick(lang, "Stranice", "Pages")
}

pub fn all_pages(lang: Lang) -> &'static str {
    pick(lang, "Sve", "All")
}

pub fn current_page(lang: Lang) -> &'static str {
    pick(lang, "Trenutna stranica", "Current page")
}

pub fn page_range(lang: Lang) -> &'static str {
    pick(lang, "Raspon", "Range")
}

pub fn range_hint(lang: Lang) -> &'static str {
    pick(lang, "npr. 1-5,9", "e.g. 1-5,9")
}

pub fn range_empty(lang: Lang) -> &'static str {
    pick(lang, "Upišite stranice.", "Type the pages.")
}

pub fn range_invalid(lang: Lang) -> &'static str {
    pick(
        lang,
        "Neispravan unos. Primjer: 1-5,9",
        "Not understood. Example: 1-5,9",
    )
}

pub fn range_reversed(lang: Lang) -> &'static str {
    pick(
        lang,
        "Početna stranica je veća od krajnje.",
        "The first page is after the last one.",
    )
}

pub fn range_outside(lang: Lang, pages: u32) -> String {
    match lang {
        Lang::Bs => format!("Dozvoljene su stranice od 1 do {pages}."),
        Lang::En => format!("Pages must be from 1 to {pages}."),
    }
}

pub fn copies(lang: Lang) -> &'static str {
    pick(lang, "Kopije", "Copies")
}

pub fn copies_invalid(lang: Lang) -> &'static str {
    pick(
        lang,
        "Upišite broj od 1 do 999.",
        "Type a number from 1 to 999.",
    )
}

pub fn fewer(lang: Lang) -> &'static str {
    pick(lang, "Manje kopija", "Fewer copies")
}

pub fn more(lang: Lang) -> &'static str {
    pick(lang, "Više kopija", "More copies")
}

pub fn two_sided(lang: Lang) -> &'static str {
    pick(lang, "Dvostrano", "Two-sided")
}

pub fn duplex(lang: Lang, duplex: Duplex) -> &'static str {
    match duplex {
        Duplex::PrinterDefault => pick(lang, "Postavka štampača", "Printer's setting"),
        Duplex::Off => pick(lang, "Isključeno", "Off"),
        Duplex::LongEdge => pick(lang, "Po dužoj ivici", "Long edge"),
        Duplex::ShortEdge => pick(lang, "Po kraćoj ivici", "Short edge"),
    }
}

pub fn real_size(lang: Lang) -> &'static str {
    pick(
        lang,
        "Štampa se u stvarnoj veličini (100 %).",
        "Printed at real size (100%).",
    )
}

pub fn printing(lang: Lang) -> &'static str {
    pick(lang, "Štampanje", "Printing")
}

pub fn preparing(lang: Lang) -> &'static str {
    pick(lang, "Priprema…", "Preparing…")
}

pub fn page_of(lang: Lang, done: u32, total: u32) -> String {
    match lang {
        Lang::Bs => format!("Stranica {done} / {total}"),
        Lang::En => format!("Page {done} / {total}"),
    }
}

pub fn sending(lang: Lang, percent: u32) -> String {
    match lang {
        Lang::Bs => format!("Slanje na štampač… {percent} %"),
        Lang::En => format!("Sending to the printer… {percent}%"),
    }
}

pub fn processing(lang: Lang) -> &'static str {
    pick(
        lang,
        "Sistem za štampanje obrađuje posao…",
        "Processing by the print system…",
    )
}

pub fn cancelling(lang: Lang) -> &'static str {
    pick(lang, "Otkazivanje…", "Cancelling…")
}

pub fn stop_question(lang: Lang) -> &'static str {
    pick(lang, "Prekinuti štampanje?", "Stop printing?")
}

pub fn cancelled(lang: Lang) -> &'static str {
    pick(lang, "Štampanje je otkazano.", "Printing was cancelled.")
}

pub fn too_late(lang: Lang) -> &'static str {
    pick(
        lang,
        "Posao je već poslan i nije ga moguće otkazati.",
        "The job was already sent and cannot be cancelled.",
    )
}

pub fn no_printer(lang: Lang) -> &'static str {
    pick(
        lang,
        "Nema instaliranog štampača.",
        "No printer is installed.",
    )
}

pub fn no_printer_help(lang: Lang) -> &'static str {
    pick(
        lang,
        "Dodajte štampač u postavkama sistema i pokušajte ponovo.",
        "Add a printer in the system settings and try again.",
    )
}

pub fn not_found(lang: Lang) -> &'static str {
    pick(lang, "Štampač nije pronađen.", "The printer was not found.")
}

pub fn not_found_help(lang: Lang) -> &'static str {
    pick(
        lang,
        "Zatvorite ovaj prozor i izaberite štampač ponovo.",
        "Close this window and choose a printer again.",
    )
}

pub fn failed(lang: Lang) -> &'static str {
    pick(lang, "Štampanje nije uspjelo.", "Printing failed.")
}

pub fn held(lang: Lang) -> &'static str {
    pick(
        lang,
        "Posao čeka u redu.",
        "The job is waiting in the queue.",
    )
}

pub fn held_help(lang: Lang) -> &'static str {
    pick(
        lang,
        "Štampač je zaustavljen ili nedostupan. Posao je prihvaćen i odštampat će se kasnije. Nemojte ga slati ponovo.",
        "The printer is stopped or cannot be reached. The job was accepted and will print later. Do not print it again.",
    )
}

pub fn previous(lang: Lang) -> &'static str {
    pick(lang, "Prethodna stranica", "Previous page")
}

pub fn next(lang: Lang) -> &'static str {
    pick(lang, "Sljedeća stranica", "Next page")
}

pub fn page_number(lang: Lang) -> &'static str {
    pick(lang, "Broj stranice", "Page number")
}

pub fn zoom(lang: Lang) -> &'static str {
    pick(lang, "Uvećanje", "Zoom")
}

pub fn zoom_in(lang: Lang) -> &'static str {
    pick(lang, "Uvećaj", "Zoom in")
}

pub fn zoom_out(lang: Lang) -> &'static str {
    pick(lang, "Umanji", "Zoom out")
}

pub fn fit_width(lang: Lang) -> &'static str {
    pick(lang, "Prilagodi širini", "Fit width")
}

pub fn fit_page(lang: Lang) -> &'static str {
    pick(lang, "Prilagodi stranici", "Fit page")
}

pub fn keys(lang: Lang) -> &'static str {
    pick(lang, "Tipke", "Keys")
}

pub fn key_pages(lang: Lang) -> &'static str {
    pick(
        lang,
        "Prethodna ili sljedeća stranica",
        "Previous or next page",
    )
}

pub fn key_ends(lang: Lang) -> &'static str {
    pick(lang, "Prva ili posljednja stranica", "First or last page")
}

pub fn key_arrows(lang: Lang) -> &'static str {
    pick(lang, "Strelice", "Arrows")
}

pub fn key_scroll(lang: Lang) -> &'static str {
    pick(lang, "Pomjeranje", "Scroll")
}

pub fn key_wheel(lang: Lang) -> &'static str {
    pick(lang, "Ctrl + točkić", "Ctrl + wheel")
}

pub fn key_help(lang: Lang) -> &'static str {
    pick(lang, "Ovaj popis", "This list")
}

pub fn key_escape(lang: Lang) -> &'static str {
    pick(
        lang,
        "Zatvori prozor ili program",
        "Close the dialog or the program",
    )
}

pub fn save_failed(lang: Lang) -> &'static str {
    pick(
        lang,
        "Datoteka nije sačuvana. Odaberite drugu mapu ili provjerite slobodan prostor.",
        "The file was not saved. Choose another folder or check the free space.",
    )
}

pub fn cups_missing(lang: Lang) -> &'static str {
    pick(
        lang,
        "Na ovom računaru nije instaliran sistem za štampanje (CUPS).",
        "The print system (CUPS) is not installed on this computer.",
    )
}

pub fn cups_unreachable(lang: Lang) -> &'static str {
    pick(
        lang,
        "Sistem za štampanje ne odgovara. Provjerite da li je usluga CUPS pokrenuta.",
        "The print system does not answer. Check that the CUPS service is running.",
    )
}

pub fn no_printer_list(lang: Lang) -> &'static str {
    pick(
        lang,
        "Nije moguće dobiti listu štampača.",
        "The list of printers cannot be read.",
    )
}

pub fn job_refused(lang: Lang) -> &'static str {
    pick(
        lang,
        "Sistem za štampanje je odbio posao. Provjerite da li štampač prima poslove.",
        "The print system refused the job. Check that the printer accepts jobs.",
    )
}

pub fn job_aborted(lang: Lang) -> &'static str {
    pick(
        lang,
        "Sistem za štampanje je prekinuo posao. Provjerite štampač prije ponovnog štampanja.",
        "The print system stopped the job. Check the printer before printing again.",
    )
}

pub fn job_removed(lang: Lang) -> &'static str {
    pick(
        lang,
        "Posao je otkazan u sistemu za štampanje.",
        "The job was cancelled in the print system.",
    )
}

pub fn printer_unusable(lang: Lang) -> &'static str {
    pick(
        lang,
        "Štampač nije moguće otvoriti. Provjerite da li je uključen i povezan.",
        "The printer cannot be opened. Check that it is on and connected.",
    )
}

pub fn check_printer(lang: Lang) -> &'static str {
    pick(
        lang,
        "Provjerite štampač i pokušajte ponovo.",
        "Check the printer and try again.",
    )
}

pub fn no_save_dialog(lang: Lang) -> &'static str {
    pick(
        lang,
        "Prozor za čuvanje nije dostupan. Instalirajte xdg-desktop-portal ili zenity.",
        "No save dialog is available. Install xdg-desktop-portal or zenity.",
    )
}
