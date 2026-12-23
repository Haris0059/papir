//! Compares a printed PDF with the generated original by rendering both.

use papir::pdf;
use pdfium_render::prelude::*;
use rxing::{
    BinaryBitmap, Luma8LuminanceSource, Reader, common::HybridBinarizer, oned::Code128Reader,
};

use crate::testpdf::{self, Area};

const DPI: f32 = 200.0;
const PX_PER_MM: f32 = DPI / 25.4;
/// Allowed difference of the paper size.
const PAGE_TOLERANCE_MM: f32 = 1.0;
/// Allowed difference of the 100 mm square.
const SIZE_TOLERANCE_MM: f32 = 0.5;
/// Allowed shift of the square against the original.
const OFFSET_TOLERANCE_MM: f32 = 1.0;
/// Share of ink pixels that may lack a partner within 2 px. A single missing
/// diacritic of the large line is well above this.
const INK_TOLERANCE: f32 = 0.005;
/// The 6 pt text is a few pixels high; anti-aliasing weighs more.
const SMALL_INK_TOLERANCE: f32 = 0.03;

struct Gray {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

impl Gray {
    fn render(page: &PdfPage) -> Result<Self, PdfiumError> {
        let config = PdfRenderConfig::new().scale_page_by_factor(DPI / 72.0);
        let bitmap = page.render_with_config(&config)?;
        let (width, height) = (bitmap.width() as usize, bitmap.height() as usize);
        let raw = bitmap.as_raw_bytes();
        let stride = raw.len() / height;
        let data = (0..height)
            .flat_map(|y| raw[y * stride..][..width * 4].as_chunks::<4>().0)
            .map(|p| {
                // BGRA to luma.
                ((u32::from(p[0]) * 29 + u32::from(p[1]) * 150 + u32::from(p[2]) * 77) >> 8) as u8
            })
            .collect();
        Ok(Self {
            width,
            height,
            data,
        })
    }

    fn turned(&self, clockwise: bool) -> Self {
        let (width, height) = (self.height, self.width);
        let data = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| {
                let (sx, sy) = if clockwise {
                    (y, self.height - 1 - x)
                } else {
                    (self.width - 1 - y, x)
                };
                self.data[sy * self.width + sx]
            })
            .collect();
        Self {
            width,
            height,
            data,
        }
    }

    /// White outside the page.
    fn at(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return 255;
        }
        self.data[y as usize * self.width + x as usize]
    }

    fn ink(&self, x: i64, y: i64) -> bool {
        self.at(x, y) < 140
    }
}

/// The area in pixels: x0, y0, x1, y1.
fn pixels([x, y, w, h]: Area) -> [i64; 4] {
    [x, y, x + w, y + h].map(|mm| (mm * PX_PER_MM).round() as i64)
}

fn barcode(page: &Gray) -> Option<String> {
    let [x0, y0, x1, y1] = pixels(testpdf::BARCODE);
    let crop: Vec<u8> = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| page.at(x, y)))
        .collect();
    let source = Luma8LuminanceSource::new(crop, (x1 - x0) as u32, (y1 - y0) as u32).ok()?;
    let mut image = BinaryBitmap::new(HybridBinarizer::new(source));
    let result = Code128Reader.decode(&mut image).ok()?;
    Some(result.getText().to_owned())
}

/// Bounding box of the dark pixels around the square, in mm: x, y, w, h.
fn square(page: &Gray) -> Option<Area> {
    let [x0, y0, x1, y1] = pixels(testpdf::SQUARE_SEARCH);
    let mut found: Option<[i64; 4]> = None;
    for y in y0..y1 {
        for x in (x0..x1).filter(|&x| page.ink(x, y)) {
            let b = found.get_or_insert([x, y, x, y]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    found.map(|[l, t, r, b]| [l, t, r - l + 1, b - t + 1].map(|px| px as f32 / PX_PER_MM))
}

/// Share of ink pixels in `area` without ink nearby in the other image.
fn ink_mismatch(original: &Gray, printed: &Gray, area: Area, shift: (i64, i64)) -> f32 {
    let [x0, y0, x1, y1] = pixels(area);
    let near = |image: &Gray, x: i64, y: i64| {
        (-2..=2).any(|dy| (-2..=2).any(|dx| image.ink(x + dx, y + dy)))
    };
    let (mut ink, mut alone) = (0u32, 0u32);
    for y in y0..y1 {
        for x in x0..x1 {
            if original.ink(x, y) {
                ink += 1;
                alone += u32::from(!near(printed, x + shift.0, y + shift.1));
            }
            if printed.ink(x + shift.0, y + shift.1) {
                ink += 1;
                alone += u32::from(!near(original, x, y));
            }
        }
    }
    if ink == 0 {
        1.0
    } else {
        alone as f32 / ink as f32
    }
}

/// Largest difference of mean grey over 4 mm cells: images and transparency
/// are present and in the right place.
fn tone_difference(original: &Gray, printed: &Gray, area: Area, shift: (i64, i64)) -> f32 {
    let [x0, y0, x1, y1] = pixels(area);
    let cell = (4.0 * PX_PER_MM) as i64;
    let mut worst = 0.0f32;
    for cy in (y0..y1 - cell).step_by(cell as usize) {
        for cx in (x0..x1 - cell).step_by(cell as usize) {
            let mut sum = 0i64;
            for y in cy..cy + cell {
                for x in cx..cx + cell {
                    sum += i64::from(original.at(x, y))
                        - i64::from(printed.at(x + shift.0, y + shift.1));
                }
            }
            worst = worst.max((sum as f32 / (cell * cell) as f32).abs());
        }
    }
    worst
}

fn size_mm(page: &PdfPage) -> (f32, f32) {
    let mm = |points: PdfPoints| points.value * 25.4 / 72.0;
    (mm(page.width()), mm(page.height()))
}

#[derive(Default)]
struct Worst {
    size: f32,
    offset: f32,
    line: f32,
    small: f32,
    tone: f32,
    turned: u32,
    fields: u32,
    stamps: u32,
    shadings: u32,
}

/// Returns the failures; prints a summary of the measurements.
pub fn verify(
    original: &[u8],
    printed: &[u8],
    ranges: &[(u32, u32)],
    copies: u32,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let _lock = pdf::lock();
    let open = |bytes| pdf::open(bytes).map_err(|e| format!("{e:?}"));
    let original = open(original)?;
    let printed = open(printed)?;

    let ranges = if ranges.is_empty() {
        vec![(1, original.pages().len() as u32)]
    } else {
        ranges.to_vec()
    };
    let expected: Vec<u32> = (0..copies)
        .flat_map(|_| ranges.iter().flat_map(|&(a, b)| a..=b))
        .collect();

    let mut failures = Vec::new();
    let count = printed.pages().len() as usize;
    if count != expected.len() {
        failures.push(format!("page count {count}, expected {}", expected.len()));
    }
    let mut worst = Worst::default();
    let mut found = Vec::new();

    for (i, &number) in expected.iter().enumerate().take(count) {
        let original_page = original.pages().get((number - 1) as _)?;
        let printed_page = printed.pages().get(i as _)?;
        let (w, h) = size_mm(&original_page);
        let (pw, ph) = size_mm(&printed_page);
        let turned = (w > h) != (pw > ph);
        let (tw, th) = if turned { (ph, pw) } else { (pw, ph) };
        let mut fail =
            |what: String| failures.push(format!("sheet {} (page {number}): {what}", i + 1));
        if (tw - w).abs() > PAGE_TOLERANCE_MM || (th - h).abs() > PAGE_TOLERANCE_MM {
            fail(format!(
                "paper {pw:.1} x {ph:.1} mm, original {w:.1} x {h:.1}"
            ));
        }

        let reference = Gray::render(&original_page)?;
        let mut sheet = Gray::render(&printed_page)?;
        if turned {
            // A landscape page on portrait paper: undo the printer's turn.
            worst.turned += 1;
            let clockwise = sheet.turned(true);
            sheet = if barcode(&clockwise).is_some() {
                clockwise
            } else {
                sheet.turned(false)
            };
        }

        match barcode(&sheet) {
            Some(text) => {
                if text != testpdf::code(number) {
                    fail(format!("barcode reads {text}"));
                }
                found.push(text);
            }
            None => fail("barcode not readable".into()),
        }

        let (Some(a), Some(b)) = (square(&reference), square(&sheet)) else {
            fail("square not found".into());
            continue;
        };
        let size = (b[2] - 100.0).abs().max((b[3] - 100.0).abs());
        worst.size = worst.size.max(size);
        if size > SIZE_TOLERANCE_MM {
            fail(format!("square is {:.2} x {:.2} mm", b[2], b[3]));
        }
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let offset = dx.abs().max(dy.abs());
        worst.offset = worst.offset.max(offset);
        if offset > OFFSET_TOLERANCE_MM {
            fail(format!("shifted by {dx:.2}, {dy:.2} mm"));
        }
        let shift = (
            (dx * PX_PER_MM).round() as i64,
            (dy * PX_PER_MM).round() as i64,
        );
        let line = ink_mismatch(&reference, &sheet, testpdf::LINE, shift);
        let small = ink_mismatch(&reference, &sheet, testpdf::SMALL, shift);
        let tone = tone_difference(&reference, &sheet, testpdf::EXTRAS, shift);
        worst.line = worst.line.max(line);
        worst.small = worst.small.max(small);
        worst.tone = worst.tone.max(tone);
        if line > INK_TOLERANCE {
            fail(format!("diacritics line differs ({:.2}%)", line * 100.0));
        }
        if small > SMALL_INK_TOLERANCE {
            fail(format!("6 pt text differs ({:.2}%)", small * 100.0));
        }
        if tone > 40.0 {
            fail(format!("images or transparency differ ({tone:.0}/255)"));
        }
        // A blank area in both gives 1.0, so these also prove presence.
        if testpdf::has_field(number) {
            worst.fields += 1;
            let part = ink_mismatch(&reference, &sheet, testpdf::FIELD, shift);
            if part > INK_TOLERANCE {
                fail(format!(
                    "form field missing or differs ({:.2}%)",
                    part * 100.0
                ));
            }
        }
        if testpdf::has_stamp(number) {
            worst.stamps += 1;
            let part = ink_mismatch(&reference, &sheet, testpdf::STAMP, shift);
            if part > INK_TOLERANCE {
                fail(format!(
                    "annotation missing or differs ({:.2}%)",
                    part * 100.0
                ));
            }
        }
        if testpdf::has_shading(number) {
            worst.shadings += 1;
            let tone = tone_difference(&reference, &sheet, testpdf::SHADING, shift);
            let [x0, y0, x1, y1] = pixels(testpdf::SHADING);
            let drawn = (y0..y1).any(|y| (x0..x1).any(|x| reference.ink(x, y)));
            if !drawn || tone > 40.0 {
                fail(format!("shading missing or differs ({tone:.0}/255)"));
            }
        }
    }

    let readable = found.len();
    let mut unique = found;
    unique.sort();
    unique.dedup();
    println!(
        "sheets {count}/{}, barcodes read {readable} ({} different), turned {}, \
         max square error {:.2} mm, max offset {:.2} mm, max line mismatch {:.2}%, \
         max 6pt mismatch {:.2}%, max tone difference {:.0}, \
         fields/annotations/shadings {}/{}/{}",
        expected.len(),
        unique.len(),
        worst.turned,
        worst.size,
        worst.offset,
        worst.line * 100.0,
        worst.small * 100.0,
        worst.tone,
        worst.fields,
        worst.stamps,
        worst.shadings,
    );
    Ok(failures)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failures(original: &[u8], printed: &[u8], ranges: &[(u32, u32)]) -> Vec<String> {
        verify(original, printed, ranges, 1).unwrap()
    }

    #[test]
    fn accepts_the_original_and_rejects_wrong_pages() {
        let pdf = testpdf::generate(3);
        assert_eq!(pdf, testpdf::generate(3), "deterministic");
        assert_eq!(failures(&pdf, &pdf, &[]), Vec::<String>::new());
        // Claim that only pages 2-3 were printed: count and order are wrong.
        let wrong = failures(&pdf, &pdf, &[(2, 3)]);
        assert!(wrong.iter().any(|f| f.contains("page count")), "{wrong:?}");
        assert!(
            wrong.iter().any(|f| f.contains("barcode reads")),
            "{wrong:?}"
        );
    }

    #[test]
    fn notices_missing_field_annotation_and_shading() {
        let pdf = testpdf::generate(1);
        let hide = |from: &str, to: &str| {
            let mut damaged = pdf.clone();
            let at = damaged
                .windows(from.len())
                .position(|w| w == from.as_bytes())
                .unwrap();
            damaged[at..at + to.len()].copy_from_slice(to.as_bytes());
            failures(&pdf, &damaged, &[])
        };
        // Flag 2 hides an annotation; an unknown shading name draws nothing.
        for (from, to, expected) in [
            ("/Subtype /Stamp /F 4", "/Subtype /Stamp /F 2", "annotation"),
            ("/Sh sh", "/No sh", "shading"),
            ("(/F 12 Tf 0 g) /F 4", "(/F 12 Tf 0 g) /F 2", "form field"),
        ] {
            let found = hide(from, to);
            assert!(found.iter().any(|f| f.contains(expected)), "{found:?}");
        }
    }

    #[test]
    fn notices_one_missing_diacritic() {
        let pdf = testpdf::generate(1);
        let face =
            ttf_parser::Face::parse(include_bytes!("../../tests/fonts/DejaVuSans.ttf"), 0).unwrap();
        let hex = |text: &str| -> String {
            text.chars()
                .map(|c| format!("{:04X}", face.glyph_index(c).unwrap().0))
                .collect()
        };
        // Swap č for c in the large line only; same length keeps the file valid.
        let (from, to) = (hex(" č "), hex(" c "));
        let mut damaged = pdf.clone();
        let at = damaged
            .windows(from.len())
            .position(|w| w == from.as_bytes())
            .unwrap();
        damaged[at..at + to.len()].copy_from_slice(to.as_bytes());
        let found = failures(&pdf, &damaged, &[]);
        assert!(found.iter().any(|f| f.contains("diacritics")), "{found:?}");
    }
}
