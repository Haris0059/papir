//! The pages: a render worker that owns the document, and the scrolled column
//! of pages drawn from the textures it sends back.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Color32, ColorImage, Pos2, Rect, Stroke, TextureHandle, Vec2, pos2, vec2};
use pdfium_render::prelude::{PdfBitmap, PdfBitmapFormat, PdfRenderConfig};

use super::style;
use crate::pdf;
use crate::print::Pdf;

/// Logical pixels per PDF point at 100 %: real size at 96 dpi.
const PT: f32 = 96.0 / 72.0;
/// Around the column of pages and between pages.
const MARGIN: f32 = 12.0;
/// A page above this many pixels is rendered only where it is in view.
const WHOLE_PIXELS: u64 = 4_000_000;
/// Pixels rendered around the view, so that small steps need no new render.
const SPARE: u32 = 256;
pub const ZOOM_MIN: f32 = 0.25;
pub const ZOOM_MAX: f32 = 4.0;
const STEPS: [f32; 15] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Request {
    page: usize,
    /// The whole page at the current zoom, in pixels.
    full: [u32; 2],
    /// The part to render.
    part: Part,
}

/// A rectangle in the pixels of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Part {
    min: [u32; 2],
    max: [u32; 2],
}

impl Part {
    fn contains(self, other: Part) -> bool {
        (0..2).all(|i| self.min[i] <= other.min[i] && self.max[i] >= other.max[i])
    }
}

enum Reply {
    /// Page sizes in points, as displayed.
    Sizes(Vec<Vec2>),
    /// `None` when PDFium could not render the page.
    Page(Request, Option<ColorImage>),
}

/// One thread owns the document, so the window never waits for PDFium. It gets
/// one request at a time, so nothing outdated ever queues up.
struct Renderer {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
}

impl Renderer {
    fn start(bytes: Pdf, ctx: egui::Context) -> Self {
        let (requests, inbox) = channel::<Request>();
        let (outbox, replies) = channel();
        std::thread::spawn(move || {
            let send = |reply| {
                let _ = outbox.send(reply);
                ctx.request_repaint();
            };
            let lock = pdf::lock();
            // `main` has already opened these bytes once.
            let document = pdf::open(&bytes).expect("document opens");
            let sizes = (0..document.pages().len())
                .map(|i| {
                    document
                        .pages()
                        .page_size(i)
                        .map_or(vec2(595.0, 842.0), |r| {
                            vec2(r.width().value, r.height().value)
                        })
                })
                .collect();
            drop(lock);
            send(Reply::Sizes(sizes));
            for request in &inbox {
                let lock = pdf::lock();
                let image = render(&document, request);
                drop(lock);
                send(Reply::Page(request, image));
            }
            let _lock = pdf::lock();
            drop(document);
        });
        Self { requests, replies }
    }
}

/// Form fields and annotations are drawn: both are on by default.
fn render(document: &pdfium_render::prelude::PdfDocument, request: Request) -> Option<ColorImage> {
    let page = document.pages().get(request.page as _).ok()?;
    let Part { min, max } = request.part;
    // The whole page, shifted so that the wanted part lands in the bitmap.
    let config = PdfRenderConfig::new()
        .set_fixed_size(request.full[0] as _, request.full[1] as _)
        .set_origin(-(min[0] as i32), -(min[1] as i32));
    let mut bitmap = PdfBitmap::empty(
        (max[0] - min[0]) as _,
        (max[1] - min[1]) as _,
        PdfBitmapFormat::default(),
    )
    .ok()?;
    page.render_into_bitmap_with_config(&mut bitmap, &config)
        .ok()?;
    let size = [bitmap.width() as usize, bitmap.height() as usize];
    Some(ColorImage::from_rgba_premultiplied(
        size,
        &bitmap.as_rgba_bytes(),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    /// The start: the first page's width, but never above real size.
    Auto,
    /// The width of this page, from 0: the one in view when it was chosen.
    FitWidth(usize),
    FitPage(usize),
    Fixed(f32),
}

impl Zoom {
    /// The page whose size decides the factor, so that scrolling never changes it.
    fn page(self) -> usize {
        match self {
            Zoom::FitWidth(page) | Zoom::FitPage(page) => page,
            _ => 0,
        }
    }

    /// `page` in points; `view` is the room left for the column of pages.
    fn factor(self, page: Vec2, view: Vec2) -> f32 {
        let room = (view - Vec2::splat(2.0 * MARGIN)) / (page * PT);
        let factor = match self {
            Zoom::Auto => room.x.min(1.0),
            Zoom::FitWidth(_) => room.x,
            Zoom::FitPage(_) => room.x.min(room.y),
            Zoom::Fixed(factor) => factor,
        };
        factor.clamp(ZOOM_MIN, ZOOM_MAX)
    }
}

/// The next zoom step above or below `zoom`.
pub fn step(zoom: f32, up: bool) -> f32 {
    let found = if up {
        STEPS.iter().find(|&&s| s > zoom + 0.005)
    } else {
        STEPS.iter().rev().find(|&&s| s < zoom - 0.005)
    };
    found.copied().unwrap_or(zoom.clamp(ZOOM_MIN, ZOOM_MAX))
}

/// Where every page is, in logical pixels from the top of the column.
#[derive(Default)]
struct Layout {
    tops: Vec<f32>,
    sizes: Vec<Vec2>,
    content: Vec2,
}

impl Layout {
    fn new(points: &[Vec2], zoom: f32, ppp: f32, view: Vec2) -> Self {
        let mut y = MARGIN;
        let mut widest: f32 = 0.0;
        let mut tops = Vec::with_capacity(points.len());
        let sizes: Vec<Vec2> = points
            .iter()
            .map(|&size| {
                // Whole physical pixels, so that textures map one to one.
                let size = (size * PT * zoom * ppp).round() / ppp;
                tops.push(y);
                y += size.y + MARGIN;
                widest = widest.max(size.x);
                size
            })
            .collect();
        let content = vec2(view.x.max(widest + 2.0 * MARGIN), view.y.max(y));
        Self {
            tops,
            sizes,
            content,
        }
    }

    fn rect(&self, page: usize) -> Rect {
        let size = self.sizes[page];
        Rect::from_min_size(pos2((self.content.x - size.x) / 2.0, self.tops[page]), size)
    }

    /// The last page that starts at or above `y`.
    fn page_at(&self, y: f32) -> usize {
        self.tops.partition_point(|&top| top <= y).saturating_sub(1)
    }

    /// The page showing the most of itself between `top` and `bottom`.
    fn current(&self, top: f32, bottom: f32) -> usize {
        let shown = |i: usize| {
            (bottom.min(self.tops[i] + self.sizes[i].y) - top.max(self.tops[i])).max(0.0)
        };
        let first = self.page_at(top);
        (first..self.tops.len())
            .take_while(|&i| i == first || self.tops[i] < bottom)
            .fold(first, |best, i| {
                if shown(i) > shown(best) + 0.5 {
                    i
                } else {
                    best
                }
            })
    }

    /// The offset in `new` that keeps what is under `anchor` (a position in the
    /// view) where it was with `self` and `offset`.
    fn keep(&self, new: &Layout, offset: Vec2, anchor: Vec2) -> Vec2 {
        let at = offset + anchor;
        let page = self.page_at(at.y);
        let (old_rect, new_rect) = (self.rect(page), new.rect(page));
        let x = new.content.x / 2.0
            + (at.x - self.content.x / 2.0) * new_rect.width() / old_rect.width();
        let y = new_rect.top() + (at.y - old_rect.top()) / old_rect.height() * new_rect.height();
        vec2(x, y) - anchor
    }
}

/// For a large page of `full` pixels with `seen` in view: what a texture must
/// cover to be kept, and what to render when it does not.
fn parts(full: [u32; 2], seen: Part, max_side: u32) -> (Part, Part) {
    let (mut need, mut want) = (seen, seen);
    for (i, &side) in full.iter().enumerate() {
        let end = seen.max[i].min(seen.min[i] + max_side);
        let spare = SPARE.min((max_side - (end - seen.min[i])) / 2);
        need.min[i] = seen.min[i].saturating_sub(spare / 2);
        need.max[i] = (end + spare / 2).min(side);
        want.min[i] = seen.min[i].saturating_sub(spare);
        want.max[i] = (end + spare).min(side);
    }
    (need, want)
}

struct Texture {
    request: Request,
    handle: Option<TextureHandle>,
}

pub struct Canvas {
    renderer: Renderer,
    points: Vec<Vec2>,
    layout: Layout,
    textures: HashMap<usize, Texture>,
    pending: bool,
    pub mode: Zoom,
    /// The factor in effect.
    pub zoom: f32,
    offset: Vec2,
    view: Vec2,
    /// Screen rectangle of the last frame, for the wheel.
    pub rect: Rect,
    current: usize,
    /// A page asked for, and the offset that showed it: it stays the current
    /// one until the view moves, even if it could not reach the top.
    pinned: Option<(usize, Vec2)>,
    jump: Option<usize>,
    scroll: Vec2,
    anchor: Option<Pos2>,
    center: bool,
}

impl Canvas {
    pub fn new(pdf: Pdf, ctx: &egui::Context) -> Self {
        Self {
            renderer: Renderer::start(pdf, ctx.clone()),
            points: Vec::new(),
            layout: Layout::default(),
            textures: HashMap::new(),
            pending: false,
            mode: Zoom::Auto,
            zoom: 1.0,
            offset: Vec2::ZERO,
            view: Vec2::ZERO,
            rect: Rect::NOTHING,
            current: 0,
            pinned: None,
            jump: None,
            scroll: Vec2::ZERO,
            anchor: None,
            center: true,
        }
    }

    /// 0 until the worker has read the document.
    pub fn page_count(&self) -> usize {
        self.points.len()
    }

    /// From 0.
    pub fn current(&self) -> usize {
        self.jump.unwrap_or(self.current)
    }

    pub fn jump(&mut self, page: usize) {
        if !self.points.is_empty() {
            self.jump = Some(page.min(self.points.len() - 1));
        }
    }

    pub fn scroll(&mut self, by: Vec2) {
        self.scroll += by;
    }

    /// `anchor` is the screen position to zoom around, the middle if `None`.
    pub fn set_zoom(&mut self, mode: Zoom, anchor: Option<Pos2>) {
        match mode {
            Zoom::FitWidth(_) => self.center = true,
            Zoom::FitPage(page) => {
                self.center = true;
                self.jump(page);
            }
            _ => {}
        }
        self.mode = mode;
        self.anchor = anchor;
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(reply) = self.renderer.replies.try_recv() {
            match reply {
                Reply::Sizes(sizes) => self.points = sizes,
                Reply::Page(request, image) => {
                    self.pending = false;
                    let handle =
                        image.map(|image| ctx.load_texture("page", image, Default::default()));
                    self.textures
                        .insert(request.page, Texture { request, handle });
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        self.rect = ui.available_rect_before_wrap();
        if self.points.is_empty() {
            return;
        }
        let ppp = ctx.pixels_per_point();
        let bar = ui.spacing().scroll.allocated_width();
        let view = self.rect.size();
        let fitted = self.points[self.mode.page().min(self.points.len() - 1)];
        self.zoom = self.mode.factor(fitted, view - vec2(bar, 0.0));
        let mut layout = Layout::new(&self.points, self.zoom, ppp, view - vec2(bar, 0.0));
        // Room for the horizontal scrollbar only when there is one.
        let height = view.y
            - if layout.content.x > view.x - bar {
                bar
            } else {
                0.0
            };
        layout.content.y = layout.content.y.max(height);

        if !self.layout.tops.is_empty()
            && (layout.content != self.layout.content || layout.sizes != self.layout.sizes)
        {
            // At the very start of the document, stay there.
            if self.offset.y > 0.0 || self.anchor.is_some() {
                let anchor = self
                    .anchor
                    .map_or(vec2(self.view.x / 2.0, 0.0), |p| p - self.rect.min);
                self.offset = self.layout.keep(&layout, self.offset, anchor);
            } else {
                self.offset.x = (layout.content.x - view.x).max(0.0) / 2.0;
            }
        }
        self.anchor = None;
        // A wider page further on makes the column wider than the view: start,
        // and fit, in the middle of it.
        if std::mem::take(&mut self.center) {
            self.offset.x = (layout.content.x - (view.x - bar)).max(0.0) / 2.0;
        }
        self.layout = layout;
        self.view = vec2(view.x - bar, height);

        let max = (self.layout.content - self.view).max(Vec2::ZERO);
        let jumped = self.jump.take();
        if let Some(page) = jumped {
            self.offset.y = self.layout.tops[page] - MARGIN;
        }
        self.offset = (self.offset + std::mem::take(&mut self.scroll)).clamp(Vec2::ZERO, max);
        if let Some(page) = jumped {
            self.pinned = Some((page, self.offset));
        }

        let c = style::colors(ui.visuals().dark_mode);
        let border = c.border;
        // The default scrollbar handle all but vanishes on the backdrop.
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.bg_fill = c.outline;
        widgets.hovered.bg_fill = c.weak;
        widgets.active.bg_fill = c.weak;
        let output = egui::ScrollArea::both()
            .auto_shrink(false)
            .scroll_offset(self.offset)
            .show_viewport(ui, |ui, viewport| {
                let (area, _) = ui.allocate_exact_size(self.layout.content, egui::Sense::hover());
                let first = self.layout.page_at(viewport.top());
                for page in first..self.points.len() {
                    let rect = self.layout.rect(page);
                    if rect.top() > viewport.bottom() {
                        break;
                    }
                    let min = area.min + rect.min.to_vec2();
                    let min = ((min.to_vec2() * ppp).round() / ppp).to_pos2();
                    let rect = Rect::from_min_size(min, rect.size());
                    let painter = ui.painter();
                    painter.rect_filled(rect, 0.0, Color32::WHITE);
                    if let Some(texture) = self.textures.get(&page)
                        && let Some(handle) = &texture.handle
                    {
                        // Where that part of the page is now: the texture may
                        // be from an earlier zoom until the new one arrives.
                        let Request { full, part, .. } = texture.request;
                        let at = |[x, y]: [u32; 2]| {
                            rect.min
                                + vec2(x as f32 / full[0] as f32, y as f32 / full[1] as f32)
                                    * rect.size()
                        };
                        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        let target = Rect::from_min_max(at(part.min), at(part.max));
                        painter.image(handle.id(), target, uv, Color32::WHITE);
                    }
                    painter.rect_stroke(
                        rect,
                        0.0,
                        Stroke::new(1.0, border),
                        egui::StrokeKind::Outside,
                    );
                }
            });
        self.offset = output.state.clamped_offset();
        self.current = match self.pinned {
            Some((page, offset)) if offset == self.offset => page,
            _ => {
                self.pinned = None;
                self.layout
                    .current(self.offset.y, self.offset.y + self.view.y)
            }
        };
        self.request(&ctx, ppp);
    }

    /// The request that would bring `page` up to date, if it is not. A small
    /// page is rendered whole, also just outside the view; a large one only
    /// where it is seen.
    fn missing(&self, page: usize, ppp: f32, max_side: u32) -> Option<Request> {
        let rect = self.layout.rect(page);
        let size = (rect.size() * ppp).round();
        let full = [(size.x as u32).max(1), (size.y as u32).max(1)];
        let texture = self.textures.get(&page).filter(|t| t.request.full == full);
        let large = is_large(full, max_side);
        let (need, part) = if large {
            let seen = self.seen(page, ppp)?;
            parts(full, seen, max_side)
        } else {
            let whole = Part {
                min: [0, 0],
                max: full,
            };
            (whole, whole)
        };
        if texture.is_some_and(|t| t.request.part.contains(need)) {
            return None;
        }
        Some(Request { page, full, part })
    }

    /// The part of `page` in the view, in its pixels.
    fn seen(&self, page: usize, ppp: f32) -> Option<Part> {
        let rect = self.layout.rect(page);
        let view = Rect::from_min_size(self.offset.to_pos2(), self.view);
        let seen = rect.intersect(view);
        if !seen.is_positive() {
            return None;
        }
        let full = (rect.size() * ppp).round();
        let min = ((seen.min - rect.min) * ppp).floor().max(Vec2::ZERO);
        let max = ((seen.max - rect.min) * ppp).ceil().min(full);
        Some(Part {
            min: [min.x as u32, min.y as u32],
            max: [max.x as u32, max.y as u32],
        })
    }

    /// Drops the textures that are no longer near and asks for the first one
    /// that is missing.
    fn request(&mut self, ctx: &egui::Context, ppp: f32) {
        let max_side = ctx.input(|i| i.max_texture_side) as u32;
        let first = self.layout.page_at(self.offset.y);
        let last = self.layout.page_at(self.offset.y + self.view.y);
        let near = first.saturating_sub(1)..=(last + 1).min(self.points.len() - 1);
        let (layout, view) = (
            &self.layout,
            Rect::from_min_size(self.offset.to_pos2(), self.view),
        );
        self.textures.retain(|&page, texture| {
            near.contains(&page)
                && (!is_large(texture.request.full, max_side) || layout.rect(page).intersects(view))
        });
        if self.pending {
            return;
        }
        let missing = (first..=last)
            .chain([last + 1, first.wrapping_sub(1)])
            .filter(|page| near.contains(page))
            .find_map(|page| self.missing(page, ppp, max_side));
        if let Some(request) = missing {
            self.pending = self.renderer.requests.send(request).is_ok();
        }
    }
}

fn is_large([w, h]: [u32; 2], max_side: u32) -> bool {
    u64::from(w) * u64::from(h) > WHOLE_PIXELS || w.max(h) > max_side
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: Vec2 = vec2(595.2756, 841.8898);

    #[test]
    fn zoom_modes() {
        let wide = vec2(2000.0, 700.0);
        let narrow = vec2(500.0, 700.0);
        assert_eq!(Zoom::Auto.factor(A4, wide), 1.0);
        assert!(Zoom::Auto.factor(A4, narrow) < 0.61);
        assert!(Zoom::FitWidth(0).factor(A4, wide) > 2.4);
        assert!((Zoom::FitPage(0).factor(A4, wide) - 676.0 / (A4.y * PT)).abs() < 1e-4);
        assert_eq!(Zoom::FitWidth(0).factor(A4, vec2(10.0, 10.0)), ZOOM_MIN);
    }

    #[test]
    fn zoom_steps() {
        assert_eq!(step(1.0, true), 1.1);
        assert_eq!(step(1.0, false), 0.9);
        assert_eq!(step(0.83, true), 0.9);
        assert_eq!(step(ZOOM_MAX, true), ZOOM_MAX);
        assert_eq!(step(ZOOM_MIN, false), ZOOM_MIN);
    }

    #[test]
    fn pages() {
        let layout = Layout::new(&[A4; 3], 1.0, 1.0, vec2(900.0, 600.0));
        assert_eq!(layout.page_at(0.0), 0);
        assert_eq!(layout.page_at(layout.tops[2] + 5.0), 2);
        assert_eq!(layout.current(0.0, 600.0), 0);
        let top = layout.tops[1] - 100.0;
        assert_eq!(layout.current(top, top + 600.0), 1);
        // Zooming keeps the anchored spot of the same page.
        let zoomed = Layout::new(&[A4; 3], 2.0, 1.0, vec2(900.0, 600.0));
        let offset = vec2(0.0, layout.tops[1]);
        let kept = layout.keep(&zoomed, offset, vec2(450.0, 0.0));
        assert!((kept.y - zoomed.tops[1]).abs() < 0.01);
    }

    #[test]
    fn large_pages_render_in_parts() {
        assert!(!is_large([1191, 1684], 8192));
        assert!(is_large([3175, 4490], 8192));
        assert!(is_large([1191, 2100], 2048));
        let full = [3175, 4490];
        let seen = Part {
            min: [1000, 0],
            max: [1900, 800],
        };
        let (need, want) = parts(full, seen, 8192);
        assert!(want.contains(need) && need.contains(seen));
        assert_eq!((want.min, want.max), ([744, 0], [2156, 1056]));
        // A view as large as the largest texture: no spare, and no endless redraw.
        let wide = Part {
            min: [100, 0],
            max: [2500, 800],
        };
        let (need, want) = parts(full, wide, 2048);
        assert!(want.contains(need));
        assert_eq!(want.max[0] - want.min[0], 2048);
    }
}
