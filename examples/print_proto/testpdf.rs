//! Invented test documents, written by hand so that they are deterministic.
//! All positions are millimetres from the top left corner of the page as it is
//! displayed; the verifier looks in the same places.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use rxing::{BarcodeFormat, Writer, oned::Code128Writer};

const FONT: &[u8] = include_bytes!("../../tests/fonts/DejaVuSans.ttf");

/// x, y, width, height.
pub type Area = [f32; 4];

pub const BARCODE: Area = [15.0, 39.0, 120.0, 20.0];
pub const LINE: Area = [18.0, 61.0, 110.0, 12.0];
pub const SMALL: Area = [18.0, 186.0, 110.0, 6.0];
pub const EXTRAS: Area = [134.0, 79.0, 58.0, 103.0];
pub const FIELD: Area = [135.0, 20.0, 55.0, 10.0];
pub const STAMP: Area = [135.0, 36.0, 55.0, 14.0];
pub const SHADING: Area = [135.0, 56.0, 55.0, 14.0];
/// Holds only the square; wide enough to find it when it is shifted or scaled.
pub const SQUARE_SEARCH: Area = [12.0, 75.0, 116.0, 110.0];

const PT_PER_MM: f32 = 72.0 / 25.4;
const A4: (f32, f32) = (595.2756, 841.8898);

pub fn code(page: u32) -> String {
    format!("PAPIR-{page:04}")
}

/// Pages with a filled form field.
pub fn has_field(page: u32) -> bool {
    page == 1 || page % 9 == 2
}

/// Pages with a stamp annotation.
pub fn has_stamp(page: u32) -> bool {
    page == 1 || page % 9 == 4
}

/// Pages with an axial shading.
pub fn has_shading(page: u32) -> bool {
    page == 1 || page % 9 == 6
}

struct Page<'a> {
    content: String,
    height: f32,
    face: &'a ttf_parser::Face<'a>,
    glyphs: &'a mut BTreeMap<u16, char>,
}

impl Page<'_> {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let _ = writeln!(
            self.content,
            "{:.3} {:.3} {:.3} {:.3} re",
            x * PT_PER_MM,
            self.height - (y + h) * PT_PER_MM,
            w * PT_PER_MM,
            h * PT_PER_MM
        );
    }

    fn text(&mut self, x: f32, baseline: f32, size: f32, text: &str) {
        let mut hex = String::new();
        for ch in text.chars() {
            let glyph = self.face.glyph_index(ch).expect("glyph in DejaVu Sans").0;
            self.glyphs.insert(glyph, ch);
            let _ = write!(hex, "{glyph:04X}");
        }
        let _ = writeln!(
            self.content,
            "BT /F {size} Tf {:.3} {:.3} Td <{hex}> Tj ET",
            x * PT_PER_MM,
            self.height - baseline * PT_PER_MM
        );
    }

    /// Draws `name` (an image XObject) into the given box.
    fn image(&mut self, name: &str, x: f32, y: f32, w: f32, h: f32) {
        let _ = writeln!(
            self.content,
            "q {:.3} 0 0 {:.3} {:.3} {:.3} cm /{name} Do Q",
            w * PT_PER_MM,
            h * PT_PER_MM,
            x * PT_PER_MM,
            self.height - (y + h) * PT_PER_MM
        );
    }
}

/// A document of `count` A4 pages. Every tenth page has a landscape MediaBox,
/// another one is turned with /Rotate 90; page 1 and every fifth page use
/// transparency, every fourth one an image and an image mask. See also
/// [`has_field`], [`has_stamp`] and [`has_shading`].
pub fn generate(count: u32) -> Vec<u8> {
    let face = ttf_parser::Face::parse(FONT, 0).expect("bundled font");
    let mut glyphs = BTreeMap::new();
    // Objects 1..=11 are shared, then two per page, then the annotations.
    let mut objects: Vec<Vec<u8>> = vec![Vec::new(); 11 + 2 * count as usize];
    let mut fields = String::new();

    for number in 1..=count {
        let landscape = number % 10 == 3;
        let rotated = number % 10 == 7;
        let height = if landscape || rotated { A4.0 } else { A4.1 };
        let mut page = Page {
            content: String::new(),
            height,
            face: &face,
            glyphs: &mut glyphs,
        };
        if rotated {
            // Maps the displayed coordinates into the portrait page.
            let _ = writeln!(page.content, "0 1 -1 0 {:.4} 0 cm", A4.0);
        }
        page.content.push_str("0 g\n");
        page.text(20.0, 30.0, 72.0, &number.to_string());

        let bars = Code128Writer
            .encode(&code(number), &BarcodeFormat::CODE_128, 0, 1)
            .expect("encodable");
        for x in 0..bars.width() {
            if bars.get(x, 0) {
                // 0.5 mm modules; neighbours overlap by a hair to stay joined.
                page.rect(20.0 + x as f32 * 0.5, 40.0, 0.501, 18.0);
            }
        }
        page.content.push_str("f\n");

        page.text(20.0, 70.0, 22.0, "Č Ć Š Ž Đ č ć š ž đ");

        // A 0.5 mm frame whose outer edge is exactly 100 x 100 mm.
        page.rect(20.0, 80.0, 100.0, 100.0);
        page.rect(20.5, 80.5, 99.0, 99.0);
        page.content.push_str("f*\n");

        page.text(
            20.0,
            190.0,
            6.0,
            &format!("Sitni tekst 6 pt: čćšžđ ČĆŠŽĐ 0123456789, stranica {number}"),
        );

        if number == 1 || number % 5 == 0 {
            page.content.push_str("q /Half gs 0.2 0.4 0.8 rg\n");
            page.rect(135.0, 80.0, 40.0, 30.0);
            page.content.push_str("f 0.8 0.2 0.2 rg\n");
            page.rect(150.0, 95.0, 40.0, 30.0);
            page.content.push_str("f Q\n");
        }
        if number % 4 == 1 {
            page.image("Im", 140.0, 130.0, 20.0, 20.0);
            page.content.push_str("0.1 g\n");
            page.image("Mask", 165.0, 155.0, 20.0, 20.0);
        }

        if has_shading(number) {
            let [x, y, w, h] = SHADING.map(|mm| mm * PT_PER_MM);
            let _ = writeln!(
                page.content,
                "q {w:.3} 0 0 {h:.3} {x:.3} {:.3} cm 0 0 1 1 re W n /Sh sh Q",
                height - y - h
            );
        }
        let content = page.content;

        let mut annotations = String::new();
        // An annotation whose appearance is drawn by `draw`, in mm of its box.
        let mut annotate = |area: Area, dictionary: String, draw: &dyn Fn(&mut Page)| {
            let [x, y, w, h] = area.map(|mm| mm * PT_PER_MM);
            let mut appearance = Page {
                content: String::new(),
                height: h,
                face: &face,
                glyphs: &mut glyphs,
            };
            draw(&mut appearance);
            // Viewers turn annotations with the page, so place and turn them.
            let (rect, matrix) = if rotated {
                let top = height - y;
                (
                    [A4.0 - top, x, A4.0 - (top - h), x + w],
                    " /Matrix [0 1 -1 0 0 0]",
                )
            } else {
                ([x, height - y - h, x + w, height - y], "")
            };
            let form = format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 {w:.3} {h:.3}]{matrix} \
                 /Resources << /Font << /F 3 0 R >> >>"
            );
            objects.push(stream(&form, appearance.content.as_bytes()));
            let [a, b, c, d] = rect;
            objects.push(
                format!(
                    "<< /Type /Annot {dictionary} /F 4 /Rect [{a:.3} {b:.3} {c:.3} {d:.3}] \
                     /AP << /N {} 0 R >> >>",
                    objects.len()
                )
                .into_bytes(),
            );
            let _ = write!(annotations, "{} 0 R ", objects.len());
            objects.len()
        };
        if has_field(number) {
            const VALUE: &str = "Polje: čćšžđ ČĆŠŽĐ";
            let value: String = VALUE.encode_utf16().map(|u| format!("{u:04X}")).collect();
            let id = annotate(
                FIELD,
                format!(
                    "/Subtype /Widget /FT /Tx /T (polje{number}) /V <FEFF{value}> \
                     /DA (/F 12 Tf 0 g)"
                ),
                &|page| {
                    page.content.push_str("0 g\n");
                    page.rect(0.0, 0.0, 55.0, 10.0);
                    page.rect(0.4, 0.4, 54.2, 9.2);
                    page.content.push_str("f*\n");
                    page.text(2.0, 7.0, 12.0, VALUE);
                },
            );
            let _ = write!(fields, "{id} 0 R ");
        }
        if has_stamp(number) {
            annotate(STAMP, "/Subtype /Stamp".into(), &|page| {
                page.content.push_str("0.6 0 0 rg\n");
                page.rect(0.0, 0.0, 55.0, 14.0);
                page.rect(1.0, 1.0, 53.0, 12.0);
                page.content.push_str("f*\n");
                page.text(4.0, 10.0, 18.0, "PLAĆENO čšžđ");
            });
        }
        let media = if landscape {
            format!("[0 0 {} {}]", A4.1, A4.0)
        } else {
            format!("[0 0 {} {}]", A4.0, A4.1)
        };
        let rotate = if rotated { " /Rotate 90" } else { "" };
        let index = 11 + 2 * (number as usize - 1);
        objects[index] = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox {media}{rotate} /Contents {} 0 R \
             /Resources << /Font << /F 3 0 R >> /XObject << /Im 8 0 R /Mask 9 0 R >> \
             /ExtGState << /Half 10 0 R >> /Shading << /Sh 11 0 R >> >> \
             /Annots [{annotations}] >>",
            index + 2
        )
        .into_bytes();
        objects[index + 1] = stream("", content.as_bytes());
    }

    let kids: String = (0..count).map(|i| format!("{} 0 R ", 12 + 2 * i)).collect();
    objects[0] = format!(
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] \
         /DR << /Font << /F 3 0 R >> >> >> >>"
    )
    .into_bytes();
    objects[1] = format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>").into_bytes();
    write_font(&mut objects[2..7], &face, &glyphs);

    let gradient: Vec<u8> = (0..64 * 64u32)
        .flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 128])
        .collect();
    objects[7] = stream(
        "/Type /XObject /Subtype /Image /Width 64 /Height 64 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8",
        &gradient,
    );
    // Checkerboard of 8 x 8 squares, one bit per pixel.
    let checker: Vec<u8> = (0..64 * 8u32)
        .map(|i| if (i / 64 + i % 8) % 2 == 0 { 0 } else { 0xff })
        .collect();
    objects[8] = stream(
        "/Type /XObject /Subtype /Image /Width 64 /Height 64 /ImageMask true \
         /BitsPerComponent 1",
        &checker,
    );
    objects[9] = b"<< /Type /ExtGState /ca 0.5 >>".to_vec();
    objects[10] = b"<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 1 0] \
        /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [0.9] /N 1 >> >>"
        .to_vec();

    let mut pdf = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n", i + 1).bytes());
        pdf.extend_from_slice(object);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    let size = objects.len() + 1;
    pdf.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for offset in offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    pdf.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
    );
    pdf
}

fn stream(dictionary: &str, data: &[u8]) -> Vec<u8> {
    let mut object = format!("<< {dictionary} /Length {} >>\nstream\n", data.len()).into_bytes();
    object.extend_from_slice(data);
    object.extend_from_slice(b"\nendstream");
    object
}

/// DejaVu Sans as a Type 0 font addressed by glyph id (objects 3 to 7).
fn write_font(objects: &mut [Vec<u8>], face: &ttf_parser::Face, glyphs: &BTreeMap<u16, char>) {
    let scale = 1000.0 / f32::from(face.units_per_em());
    let units = |value: i16| (f32::from(value) * scale).round() as i32;
    let widths: String = glyphs
        .keys()
        .map(|&glyph| {
            let advance = face
                .glyph_hor_advance(ttf_parser::GlyphId(glyph))
                .unwrap_or(0);
            format!("{glyph} [{}] ", (f32::from(advance) * scale).round())
        })
        .collect();
    let mut map = String::from(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         /CMapName /U def /CMapType 2 def\n\
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n",
    );
    for (glyph, ch) in glyphs {
        let _ = writeln!(
            map,
            "1 beginbfchar <{glyph:04X}> <{:04X}> endbfchar",
            *ch as u32
        );
    }
    map.push_str("endcmap CMapName currentdict /CMap defineresource pop end end\n");
    let bounds = face.global_bounding_box();

    objects[0] = b"<< /Type /Font /Subtype /Type0 /BaseFont /DejaVuSans /Encoding /Identity-H \
        /DescendantFonts [4 0 R] /ToUnicode 7 0 R >>"
        .to_vec();
    objects[1] = format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /DejaVuSans /CIDToGIDMap /Identity \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
         /FontDescriptor 5 0 R /W [{widths}] >>"
    )
    .into_bytes();
    objects[2] = format!(
        "<< /Type /FontDescriptor /FontName /DejaVuSans /Flags 32 /FontBBox [{} {} {} {}] \
         /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 6 0 R >>",
        units(bounds.x_min),
        units(bounds.y_min),
        units(bounds.x_max),
        units(bounds.y_max),
        units(face.ascender()),
        units(face.descender()),
        units(face.ascender()),
    )
    .into_bytes();
    objects[3] = stream(&format!("/Length1 {}", FONT.len()), FONT);
    objects[4] = stream("", map.as_bytes());
}
