//! Drawing of the card with Direct2D/DirectWrite into a 32-bit DIB
//! (premultiplied alpha), ready for `UpdateLayeredWindow`.

use crate::{Accent, Card, Color, Icon, Outline, Style, Tag, Tone};
use ts_platform::Rect;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::core::{HSTRING, Result};
use windows_numerics::{Matrix3x2, Vector2};

/// 32-bit DIB selected into a memory DC.
pub(crate) struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    width: u32,
    height: u32,
}

impl Surface {
    pub(crate) fn new(width: u32, height: u32) -> Result<Surface> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(windows::core::Error::from_thread());
            }
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let old = SelectObject(dc, bitmap.into());
            Ok(Surface { dc, bitmap, old, bits: bits.cast(), width, height })
        }
    }

    pub(crate) fn dc(&self) -> HDC {
        self.dc
    }

    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    /// BGRA pixels (premultiplied), row by row.
    pub(crate) fn pixels(&self) -> &[u8] {
        // SAFETY: the DIB is width × height × 4 bytes and lives as long as self.
        unsafe { std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize) }
    }

    /// BGRA pixels (premultiplied), row by row.
    pub(crate) fn pixels_mut(&mut self) -> &mut [u8] {
        // SAFETY: the DIB is width × height × 4 bytes and lives as long as self.
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.width * self.height * 4) as usize) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Text formats for a given font and scale.
struct Fonts {
    family: String,
    scale: f32,
    title: IDWriteTextFormat,
    subtitle: IDWriteTextFormat,
    label: IDWriteTextFormat,
    value: IDWriteTextFormat,
    detail: IDWriteTextFormat,
    footer: IDWriteTextFormat,
}

pub(crate) struct Renderer {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1DCRenderTarget>,
    surface: Option<Surface>,
    fonts: Option<Fonts>,
}

/// Laid out and measured text.
struct Text {
    layout: IDWriteTextLayout,
    width: f32,
    height: f32,
}

impl Renderer {
    pub(crate) fn new() -> Result<Renderer> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Renderer { d2d, dwrite, target: None, surface: None, fonts: None })
        }
    }

    /// Draws the card; returns the surface and the used size in pixels.
    pub(crate) fn render_card(&mut self, card: &Card, style: &Style, scale: f32) -> Result<(&Surface, u32, u32)> {
        let k = scale.clamp(0.5, 4.0);
        self.ensure_fonts(style, k)?;
        let layout = self.layout(card, k, style.density.spacing())?;
        let (w, h) = (layout.width, layout.height);
        self.ensure_surface(w, h)?;
        // A lost target (driver reset) is recreated once.
        if let Err(e) = self.draw(&layout, card, style, k) {
            if e.code() != D2DERR_RECREATE_TARGET {
                return Err(e);
            }
            self.target = None;
            self.draw(&layout, card, style, k)?;
        }
        let surface = self.surface.as_ref().expect("surface created above");
        Ok((surface, w, h))
    }

    /// Draws the labels of the items over `area` (desktop pixels), on a surface
    /// of its own: it covers most of the screen and must not stay in memory.
    pub(crate) fn render_tags(&mut self, tags: &[Tag], area: Rect, style: &Style, scale: f32) -> Result<Surface> {
        let k = scale.clamp(0.5, 4.0);
        let surface = Surface::new(area.width(), area.height())?;
        let make = |size: f32, weight: DWRITE_FONT_WEIGHT| unsafe {
            self.dwrite.CreateTextFormat(
                &HSTRING::from(style.font_family.as_str()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size * k,
                &HSTRING::from(""),
            )
        };
        let (place_font, price_font) = (make(9.0, DWRITE_FONT_WEIGHT_NORMAL)?, make(11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?);
        let texts = tags
            .iter()
            .map(|t| {
                Ok((
                    measure(&self.dwrite, &t.place, &place_font, 400.0 * k, false)?,
                    measure(&self.dwrite, &t.price, &price_font, 400.0 * k, false)?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let target = self.target()?;
        let p = &style.palette;
        unsafe {
            target.BindDC(surface.dc(), &RECT { left: 0, top: 0, right: area.width() as i32, bottom: area.height() as i32 })?;
            target.BeginDraw();
            target.SetTransform(&Matrix3x2::identity());
            target.Clear(Some(&color(Color::hex(0).with_alpha(0.0))));
            let brush = target.CreateSolidColorBrush(&color(p.background), None)?;
            let (pad, stripe) = ((3.0 * k).round(), (2.0 * k).round());
            let icon = (9.5 * k).round();
            for (tag, (place, price)) in tags.iter().zip(&texts) {
                let (left, bottom) = ((tag.cell.left - area.left) as f32 + 1.0, (tag.cell.bottom - area.top) as f32 - 1.0);
                if let Some(outline) = tag.outline {
                    let cell = |inset: f32| {
                        let (x, y) = ((tag.cell.left - area.left) as f32, (tag.cell.top - area.top) as f32);
                        rect_f(x + inset, y + inset, x + tag.cell.width() as f32 - inset, y + tag.cell.height() as f32 - inset)
                    };
                    if let Some(veil) = outline.veil(p) {
                        brush.SetColor(&color(veil));
                        target.FillRectangle(&cell(0.0), &brush);
                    }
                    if outline != Outline::Elsewhere {
                        brush.SetColor(&color(outline.color(p)));
                        target.DrawRectangle(&cell(stripe / 2.0), &brush, stripe, None);
                    }
                }
                let one_line = tag.price.is_empty();
                if one_line && tag.place.is_empty() && tag.icons.is_empty() {
                    continue;
                }
                // The two lines are close together: the item stays visible.
                let price_y = place.height - 1.5 * k;
                let height = if one_line { place.height + k } else { price_y + price.height }.ceil();
                let icons_w = tag.icons.len() as f32 * (icon + 2.0 * k);
                let width = (stripe + pad * 2.0 + (icons_w + place.width).max(price.width)).min(tag.cell.width() as f32 - 2.0);
                let frame = rect_f(left, bottom - height, left + width, bottom);
                target.PushAxisAlignedClip(&frame, D2D1_ANTIALIAS_MODE_ALIASED);
                let fill = tag.mark.map_or(p.background.with_alpha(0.88), |m| m.color(p));
                let stripe_color = tag.outline.map_or_else(|| tag.kind.color(p), |o| o.color(p));
                brush.SetColor(&color(fill));
                target.FillRectangle(&frame, &brush);
                brush.SetColor(&color(stripe_color));
                target.FillRectangle(&rect_f(left, bottom - height, left + stripe, bottom), &brush);
                let x = left + stripe + pad;
                // Before the place: a narrow label cuts the text, not the icons.
                for (i, &kind) in tag.icons.iter().enumerate() {
                    let at = Vector2::new(x + i as f32 * (icon + 2.0 * k), bottom - height + (place.height - icon) / 2.0 + 0.5 * k);
                    let (ink, hole) = if tag.mark.is_some() { (p.background, fill) } else { (kind.color(), p.background) };
                    draw_icon(&self.d2d, &target, &brush, kind, at, icon, ink, hole)?;
                }
                let text = if tag.mark.is_some() { p.background } else { stripe_color };
                brush.SetColor(&color(text));
                target.DrawTextLayout(Vector2::new(x + icons_w, bottom - height), &place.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                brush.SetColor(&color(if tag.mark.is_some() { p.background } else { p.title }));
                target.DrawTextLayout(Vector2::new(x, bottom - height + price_y), &price.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                target.PopAxisAlignedClip();
            }
            if let Err(e) = target.EndDraw(None, None) {
                // Lost target: created again next time.
                self.target = None;
                return Err(e);
            }
        }
        Ok(surface)
    }

    /// Application icon (gold rounded square, rouble sign), as premultiplied
    /// BGRA on a square surface.
    pub(crate) fn render_icon(&mut self, size: u32, style: &Style) -> Result<&mut Surface> {
        self.ensure_surface_exact(size)?;
        let target = self.target()?;
        let surface = self.surface.as_ref().expect("surface created above");
        let s = size as f32;
        unsafe {
            target.BindDC(surface.dc(), &RECT { left: 0, top: 0, right: size as i32, bottom: size as i32 })?;
            target.BeginDraw();
            target.SetTransform(&Matrix3x2::identity());
            target.Clear(Some(&color(Color::hex(0).with_alpha(0.0))));
            let brush = target.CreateSolidColorBrush(&color(style.palette.best), None)?;
            let r = D2D1_ROUNDED_RECT { rect: rect_f(0.0, 0.0, s, s), radiusX: s * 0.22, radiusY: s * 0.22 };
            target.FillRoundedRectangle(&r, &brush);
            let format = self.dwrite.CreateTextFormat(
                &HSTRING::from(style.font_family.as_str()),
                None,
                DWRITE_FONT_WEIGHT(700),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                s * 0.8,
                &HSTRING::from("fr-fr"),
            )?;
            let text = measure(&self.dwrite, "₽", &format, s * 4.0, false)?;
            brush.SetColor(&color(style.palette.background));
            target.DrawTextLayout(
                // The line box is centered, the glyph sits low in it.
                Vector2::new((s - text.width) / 2.0, (s - text.height) / 2.0 - s * 0.05),
                &text.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            target.EndDraw(None, None)?;
        }
        Ok(self.surface.as_mut().expect("surface created above"))
    }

    fn target(&mut self) -> Result<ID2D1DCRenderTarget> {
        if let Some(t) = &self.target {
            return Ok(t.clone());
        }
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            // Software rendering: a card draws in under a ms on the CPU,
            // without creating a device on the game's GPU (nor the driver
            // memory that comes with it).
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            // 96 dpi: we draw in physical pixels, the scale is handled here.
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let target = unsafe { self.d2d.CreateDCRenderTarget(&props)? };
        // ClearType needs an opaque background: greyscale on a transparent one.
        unsafe { target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        self.target = Some(target.clone());
        Ok(target)
    }

    fn ensure_surface(&mut self, w: u32, h: u32) -> Result<()> {
        let big_enough = self.surface.as_ref().is_some_and(|s| s.width >= w && s.height >= h);
        if !big_enough {
            // Headroom to avoid reallocating for each slightly larger card.
            self.surface = Some(Surface::new(w.next_multiple_of(64), h.next_multiple_of(64))?);
        }
        Ok(())
    }

    fn ensure_surface_exact(&mut self, size: u32) -> Result<()> {
        if !self.surface.as_ref().is_some_and(|s| s.width == size && s.height == size) {
            self.surface = Some(Surface::new(size, size)?);
        }
        Ok(())
    }

    fn ensure_fonts(&mut self, style: &Style, k: f32) -> Result<()> {
        if self.fonts.as_ref().is_some_and(|f| f.family == style.font_family && (f.scale - k).abs() < 0.001) {
            return Ok(());
        }
        let make = |size: f32, weight: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat> {
            unsafe {
                self.dwrite.CreateTextFormat(
                    &HSTRING::from(style.font_family.as_str()),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * k,
                    &HSTRING::from(""),
                )
            }
        };
        self.fonts = Some(Fonts {
            family: style.font_family.clone(),
            scale: k,
            title: make(15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            subtitle: make(11.0, DWRITE_FONT_WEIGHT_NORMAL)?,
            label: make(12.5, DWRITE_FONT_WEIGHT_NORMAL)?,
            value: make(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            detail: make(11.0, DWRITE_FONT_WEIGHT_NORMAL)?,
            footer: make(10.5, DWRITE_FONT_WEIGHT_NORMAL)?,
        });
        Ok(())
    }

    fn layout(&self, card: &Card, k: f32, spacing: f32) -> Result<CardLayout> {
        let f = self.fonts.as_ref().expect("fonts created before layout");
        let dw = &self.dwrite;
        let max_w = 440.0 * k;
        let banner = card.banner.as_ref().map(|(_, s)| measure(dw, s, &f.title, max_w, false)).transpose()?;
        let title = measure(dw, &card.title, &f.title, max_w, true)?;
        let subtitle = card.subtitle.as_deref().map(|s| measure(dw, s, &f.subtitle, max_w, true)).transpose()?;
        let footer = card.footer.as_deref().map(|s| measure(dw, s, &f.footer, max_w, true)).transpose()?;
        let mut rows = Vec::with_capacity(card.rows.len());
        for r in &card.rows {
            let label = measure(dw, &r.label, &f.label, max_w, false)?;
            let value = measure(dw, &r.value, &f.value, max_w, false)?;
            let detail = r.detail.as_deref().map(|d| measure(dw, d, &f.detail, max_w, false)).transpose()?;
            let icon_w = if r.icon.is_some() { ICON * k + 5.0 * k } else { 0.0 };
            let badge = r.badge.as_ref().map(|(b, _)| measure(dw, b, &f.detail, max_w, false)).transpose()?;
            rows.push(RowText { label, value, badge, detail, icon_w, y: 0.0 });
        }

        let m = Metrics::new(k, spacing);
        let label_w = rows.iter().map(|r| r.icon_w + r.label.width).fold(0.0, f32::max);
        let value_w = rows.iter().map(|r| r.value.width).fold(0.0, f32::max);
        // The details that follow a badge start at the same place.
        let badge_w = rows.iter().filter_map(|r| r.badge.as_ref()).map(|b| b.width + m.detail_gap * 0.7).fold(0.0, f32::max);
        let after_badge = |r: &RowText| if r.badge.is_some() { badge_w } else { 0.0 };
        let detail_w = rows.iter().map(|r| after_badge(r) + r.detail.as_ref().map_or(0.0, |d| d.width)).fold(0.0, f32::max);
        let rows_w =
            if rows.is_empty() { 0.0 } else { label_w + m.col_gap + value_w + if detail_w > 0.0 { m.detail_gap + detail_w } else { 0.0 } };
        let m_banner = banner.as_ref().map_or(0.0, |b| b.width);
        let content_w = [
            m_banner,
            title.width,
            subtitle.as_ref().map_or(0.0, |s| s.width),
            footer.as_ref().map_or(0.0, |s| s.width),
            rows_w,
            m.min_content,
        ]
        .into_iter()
        .fold(0.0, f32::max);

        let banner_h = banner.as_ref().map_or(0.0, |b| b.height + 2.0 * m.banner_pad);
        let mut y = banner_h + m.pad;
        let title_y = y;
        y += title.height;
        let subtitle_y = y + m.line_gap;
        if let Some(s) = &subtitle {
            y = subtitle_y + s.height;
        }
        let mut separator_y = None;
        if !rows.is_empty() {
            y += m.section_gap;
            separator_y = Some(y);
            y += m.section_gap;
            for r in &mut rows {
                r.y = y;
                y += r.height() + m.row_gap;
            }
            y -= m.row_gap;
        }
        let footer_y = y + m.section_gap * 0.8;
        if let Some(s) = &footer {
            y = footer_y + s.height;
        }
        y += m.pad;

        Ok(CardLayout {
            width: (m.content_x + content_w + m.pad).ceil() as u32,
            height: y.ceil() as u32,
            content_w,
            label_w,
            value_w,
            badge_w,
            banner,
            banner_h,
            title: (title, title_y),
            subtitle: subtitle.map(|s| (s, subtitle_y)),
            footer: footer.map(|s| (s, footer_y)),
            separator_y,
            rows,
            metrics: m,
        })
    }

    fn draw(&mut self, l: &CardLayout, card: &Card, style: &Style, k: f32) -> Result<()> {
        let target = self.target()?;
        let surface = self.surface.as_ref().expect("surface created before drawing");
        let p = &style.palette;
        let (w, h) = (l.width as f32, l.height as f32);
        let m = &l.metrics;
        unsafe {
            target.BindDC(surface.dc(), &RECT { left: 0, top: 0, right: l.width as i32, bottom: l.height as i32 })?;
            target.BeginDraw();
            target.SetTransform(&Matrix3x2::identity());
            target.Clear(Some(&color(Color::hex(0).with_alpha(0.0))));
            let brush: ID2D1SolidColorBrush = target.CreateSolidColorBrush(&color(p.background), None)?;
            let set = |c: Color| brush.SetColor(&color(c));

            // Background and border.
            let card_rect = D2D1_ROUNDED_RECT { rect: rect_f(0.5, 0.5, w - 0.5, h - 0.5), radiusX: 6.0 * k, radiusY: 6.0 * k };
            set(p.background.with_alpha(style.background_opacity.clamp(0.2, 1.0)));
            target.FillRoundedRectangle(&card_rect, &brush);
            set(p.border);
            target.DrawRoundedRectangle(&card_rect, &brush, 1.0, None);

            if let (Some((mark, _)), Some(text)) = (&card.banner, &l.banner) {
                // Rounded like the card at the top, straight at the bottom.
                set(mark.color(p));
                target.PushAxisAlignedClip(&rect_f(0.0, 0.0, w, l.banner_h), D2D1_ANTIALIAS_MODE_ALIASED);
                target.FillRoundedRectangle(&card_rect, &brush);
                target.PopAxisAlignedClip();
                set(mark.text_color(p));
                target.DrawTextLayout(Vector2::new(m.content_x, m.banner_pad), &text.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }

            // Accent line at the top, like the panels of the windows: its color
            // tells whether the result is certain. A band says it already.
            let tone = match card.tone {
                Tone::Normal => p.best,
                Tone::Uncertain => p.uncertain,
                Tone::Error => p.bad,
            };
            if l.banner.is_none() || card.tone != Tone::Normal {
                set(tone);
                target.PushAxisAlignedClip(&rect_f(0.0, l.banner_h, w, l.banner_h + m.line_w), D2D1_ANTIALIAS_MODE_ALIASED);
                target.FillRoundedRectangle(&card_rect, &brush);
                target.PopAxisAlignedClip();
            }

            let x = m.content_x;
            set(p.title);
            target.DrawTextLayout(Vector2::new(x, l.title.1), &l.title.0.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            if let Some((s, y)) = &l.subtitle {
                set(p.muted);
                target.DrawTextLayout(Vector2::new(x, *y), &s.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            if let Some(y) = l.separator_y {
                set(p.border.with_alpha(0.7));
                target.FillRectangle(&rect_f(x, y.round(), x + l.content_w, y.round() + 1.0), &brush);
            }
            let value_right = x + l.label_w + m.col_gap + l.value_w;
            for (r, row) in l.rows.iter().zip(&card.rows) {
                let (y, row_h) = (r.y, r.height());
                let tint = |accent| match accent {
                    Accent::Normal => p.text,
                    Accent::Best => p.best,
                    Accent::Good => p.good,
                    Accent::Bad => p.bad,
                    Accent::Muted => p.muted,
                };
                let color = tint(row.accent);
                if let Some(icon) = row.icon {
                    let size = ICON * k;
                    let at = Vector2::new(x, y + (row_h - size) / 2.0 + 0.5 * k);
                    draw_icon(&self.d2d, &target, &brush, icon, at, size, icon.color(), p.background)?;
                }
                set(if row.colored { color } else { p.muted });
                target.DrawTextLayout(
                    Vector2::new(x + r.icon_w, y + (row_h - r.label.height) / 2.0),
                    &r.label.layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                set(color);
                target.DrawTextLayout(
                    Vector2::new(value_right - r.value.width, y + (row_h - r.value.height) / 2.0),
                    &r.value.layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                let detail_x = value_right + m.detail_gap;
                if let (Some(b), Some((_, accent))) = (&r.badge, &row.badge) {
                    set(tint(*accent));
                    let at = Vector2::new(detail_x, y + (row_h - b.height) / 2.0 + 0.5 * k);
                    target.DrawTextLayout(at, &b.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
                if let Some(d) = &r.detail {
                    set(p.muted);
                    target.DrawTextLayout(
                        Vector2::new(detail_x + if r.badge.is_some() { l.badge_w } else { 0.0 }, y + (row_h - d.height) / 2.0 + 0.5 * k),
                        &d.layout,
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }
            if let Some((s, y)) = &l.footer {
                set(p.muted);
                target.DrawTextLayout(Vector2::new(x, *y), &s.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            target.EndDraw(None, None)
        }
    }
}

/// Side of the pictogram of a row, before scaling.
const ICON: f32 = 12.0;

/// Draws a pictogram as shapes: no font has to provide it. `hole` is the color
/// of what is cut out of it.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_icon(
    d2d: &ID2D1Factory,
    target: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    icon: Icon,
    at: Vector2,
    size: f32,
    ink: Color,
    hole: Color,
) -> Result<()> {
    let (x, y) = (|v: f32| at.x + v * size, |v: f32| at.y + v * size);
    // SAFETY: called while `target` is drawing, with objects of its factory.
    unsafe {
        brush.SetColor(&color(ink));
        match icon {
            Icon::Hideout => {
                let house = d2d.CreatePathGeometry()?;
                let sink = house.Open()?;
                sink.BeginFigure(Vector2::new(x(0.5), y(0.02)), D2D1_FIGURE_BEGIN_FILLED);
                for (px, py) in [(1.0, 0.5), (0.86, 0.5), (0.86, 0.96), (0.14, 0.96), (0.14, 0.5), (0.0, 0.5)] {
                    sink.AddLine(Vector2::new(x(px), y(py)));
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                target.FillGeometry(&house, brush, None);
                brush.SetColor(&color(hole));
                target.FillRectangle(&rect_f(x(0.4), y(0.58), x(0.6), y(0.96)), brush);
            }
            Icon::Quest => {
                target.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(x(0.5), y(0.5)), radiusX: size / 2.0, radiusY: size / 2.0 }, brush);
                brush.SetColor(&color(hole));
                target.FillRectangle(&rect_f(x(0.42), y(0.18), x(0.58), y(0.58)), brush);
                target.FillRectangle(&rect_f(x(0.42), y(0.67), x(0.58), y(0.83)), brush);
            }
        }
    }
    Ok(())
}

/// Spacing, proportional to the scale.
struct Metrics {
    pad: f32,
    /// Thickness of the accent line.
    line_w: f32,
    content_x: f32,
    col_gap: f32,
    detail_gap: f32,
    line_gap: f32,
    section_gap: f32,
    row_gap: f32,
    min_content: f32,
    /// Above and below the text of the banner.
    banner_pad: f32,
}

impl Metrics {
    /// `spacing`: factor of the margins and spacing (density).
    fn new(k: f32, spacing: f32) -> Self {
        let s = k * spacing;
        let pad = (12.0 * s).round().max(5.0);
        Metrics {
            pad,
            line_w: (3.0 * k).round().max(2.0),
            content_x: pad,
            col_gap: 20.0 * s,
            detail_gap: 9.0 * s,
            line_gap: 1.0 * s,
            section_gap: 7.0 * s,
            row_gap: 3.0 * s,
            min_content: 170.0 * k * spacing.max(0.8),
            banner_pad: (6.0 * s).round().max(2.0),
        }
    }
}

struct CardLayout {
    width: u32,
    height: u32,
    content_w: f32,
    label_w: f32,
    value_w: f32,
    banner: Option<Text>,
    /// 0 without a banner.
    banner_h: f32,
    title: (Text, f32),
    subtitle: Option<(Text, f32)>,
    footer: Option<(Text, f32)>,
    separator_y: Option<f32>,
    rows: Vec<RowText>,
    /// From a badge to the detail after it.
    badge_w: f32,
    metrics: Metrics,
}

/// Laid out row, and its y coordinate once placed.
struct RowText {
    /// Room taken by the pictogram, 0 without one.
    icon_w: f32,
    label: Text,
    value: Text,
    badge: Option<Text>,
    detail: Option<Text>,
    y: f32,
}

impl RowText {
    fn height(&self) -> f32 {
        self.label.height.max(self.value.height)
    }
}

fn measure(dw: &IDWriteFactory, s: &str, format: &IDWriteTextFormat, max_w: f32, wrap: bool) -> Result<Text> {
    let wide: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        let layout = dw.CreateTextLayout(&wide, format, max_w, 4096.0)?;
        layout.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m)?;
        Ok(Text { layout, width: m.width.ceil(), height: m.height.ceil() })
    }
}

fn color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}

fn rect_f(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F { left, top, right, bottom }
}
