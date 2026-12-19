//! Rendu logiciel d'une interface egui dans une image, sans fenêtre ni GPU.
//!
//! Sert aux images de la documentation (fenêtre de réglages) : elles se
//! régénèrent sans rien afficher à l'écran, même jeu lancé. egui fournit des
//! triangles (couleurs prémultipliées, coordonnées de texture) et ses textures
//! (atlas des polices, images) : on les rastérise ici, avec le découpage de
//! chaque primitive.

use eframe::egui::{self, Color32, epaint};
use std::collections::HashMap;

/// Image RGBA prémultipliée.
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(width: u32, height: u32, background: Color32) -> Self {
        let c = to_f32(background);
        Canvas { width, height, rgba: vec![c; (width * height) as usize] }
    }

    /// Pixels BGRA 8 bits (format de `ts_capture::Frame`), alpha conservé.
    pub fn to_bgra(&self) -> Vec<u8> {
        self.rgba
            .iter()
            .flat_map(|p| {
                let a = p[3].clamp(0.0, 1.0);
                // Retour à l'alpha non prémultiplié pour le PNG.
                let un = |v: f32| if a > 0.0 { (v / a).clamp(0.0, 1.0) } else { 0.0 };
                [to_u8(un(p[2])), to_u8(un(p[1])), to_u8(un(p[0])), to_u8(a)]
            })
            .collect()
    }
}

fn to_f32(c: Color32) -> [f32; 4] {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, c.a() as f32 / 255.0]
}

fn to_u8(v: f32) -> u8 {
    (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<Color32>,
    linear: bool,
}

impl Texture {
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let (w, h) = (self.width as f32, self.height as f32);
        if !self.linear {
            let x = ((u * w) as isize).clamp(0, self.width as isize - 1) as usize;
            let y = ((v * h) as isize).clamp(0, self.height as isize - 1) as usize;
            return to_f32(self.pixels[y * self.width + x]);
        }
        let (fx, fy) = (u * w - 0.5, v * h - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let px = |x: f32, y: f32| {
            let xi = (x as isize).clamp(0, self.width as isize - 1) as usize;
            let yi = (y as isize).clamp(0, self.height as isize - 1) as usize;
            to_f32(self.pixels[yi * self.width + xi])
        };
        let (a, b, c, d) = (px(x0, y0), px(x0 + 1.0, y0), px(x0, y0 + 1.0), px(x0 + 1.0, y0 + 1.0));
        let mut out = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * tx;
            let bottom = c[i] + (d[i] - c[i]) * tx;
            out[i] = top + (bottom - top) * ty;
        }
        out
    }
}

/// Contexte egui hors écran et ses textures. egui n'envoie chaque texture
/// qu'une fois par contexte : elles doivent survivre d'une image à l'autre.
pub struct Snapshot {
    pub ctx: egui::Context,
    textures: HashMap<egui::TextureId, Texture>,
}

impl Snapshot {
    pub fn new(ctx: egui::Context) -> Self {
        Snapshot { ctx, textures: HashMap::new() }
    }

    /// Exécute `ui` sur quelques passes (mise en page, polices, textures
    /// créées en cours de route) puis rastérise la dernière, à
    /// `pixels_per_point` pixels par point.
    pub fn render(&mut self, size_px: (u32, u32), pixels_per_point: f32, background: Color32, mut ui: impl FnMut(&mut egui::Ui)) -> Canvas {
        self.ctx.set_pixels_per_point(pixels_per_point);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size_px.0 as f32, size_px.1 as f32) / pixels_per_point);
        let mut last = None;
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut out = self.ctx.run_ui(input, &mut ui);
            apply_textures(&mut self.textures, &out.textures_delta);
            out.textures_delta.clear();
            last = Some(out);
        }
        let out = last.expect("au moins une passe");
        let primitives = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let mut canvas = Canvas::new(size_px.0, size_px.1, background);
        for p in &primitives {
            if let epaint::Primitive::Mesh(mesh) = &p.primitive
                && let Some(tex) = self.textures.get(&mesh.texture_id)
            {
                draw_mesh(&mut canvas, mesh, tex, p.clip_rect, out.pixels_per_point);
            }
        }
        canvas
    }
}

fn apply_textures(textures: &mut HashMap<egui::TextureId, Texture>, delta: &egui::TexturesDelta) {
    for (id, d) in delta.set.iter().flat_map(|(id, ds)| ds.iter().map(move |d| (id, d))) {
        let epaint::ImageData::Color(img) = &d.image;
        let (w, h) = (img.width(), img.height());
        let linear = d.options.magnification == egui::TextureFilter::Linear;
        match d.pos {
            None => {
                textures.insert(*id, Texture { width: w, height: h, pixels: img.pixels().to_vec(), linear });
            }
            Some([x0, y0]) => {
                if let Some(t) = textures.get_mut(id) {
                    for y in 0..h {
                        for x in 0..w {
                            if x0 + x < t.width && y0 + y < t.height {
                                t.pixels[(y0 + y) * t.width + x0 + x] = img.pixels()[y * w + x];
                            }
                        }
                    }
                }
            }
        }
    }
    for id in &delta.free {
        textures.remove(id);
    }
}

fn draw_mesh(canvas: &mut Canvas, mesh: &epaint::Mesh, tex: &Texture, clip: egui::Rect, ppp: f32) {
    let (cw, ch) = (canvas.width as f32, canvas.height as f32);
    let clip_min_x = (clip.min.x * ppp).max(0.0);
    let clip_min_y = (clip.min.y * ppp).max(0.0);
    let clip_max_x = (clip.max.x * ppp).min(cw);
    let clip_max_y = (clip.max.y * ppp).min(ch);
    for tri in mesh.indices.as_chunks::<3>().0 {
        let v = [&mesh.vertices[tri[0] as usize], &mesh.vertices[tri[1] as usize], &mesh.vertices[tri[2] as usize]];
        let p = v.map(|v| (v.pos.x * ppp, v.pos.y * ppp));
        let area = edge(p[0], p[1], p[2]);
        if area.abs() < 1e-6 {
            continue;
        }
        let min_x = p.iter().map(|q| q.0).fold(f32::MAX, f32::min).max(clip_min_x).floor() as i32;
        let max_x = p.iter().map(|q| q.0).fold(f32::MIN, f32::max).min(clip_max_x).ceil() as i32;
        let min_y = p.iter().map(|q| q.1).fold(f32::MAX, f32::min).max(clip_min_y).floor() as i32;
        let max_y = p.iter().map(|q| q.1).fold(f32::MIN, f32::max).min(clip_max_y).ceil() as i32;
        let colors = v.map(|v| to_f32(v.color));
        for y in min_y..max_y {
            for x in min_x..max_x {
                let c = (x as f32 + 0.5, y as f32 + 0.5);
                if c.0 < clip_min_x || c.0 >= clip_max_x || c.1 < clip_min_y || c.1 >= clip_max_y {
                    continue;
                }
                let w0 = edge(p[1], p[2], c) / area;
                let w1 = edge(p[2], p[0], c) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let u = w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x;
                let t = w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y;
                let texel = tex.sample(u, t);
                let mut src = [0.0f32; 4];
                for i in 0..4 {
                    src[i] = (w0 * colors[0][i] + w1 * colors[1][i] + w2 * colors[2][i]) * texel[i];
                }
                let dst = &mut canvas.rgba[(y as u32 * canvas.width + x as u32) as usize];
                let k = 1.0 - src[3];
                for i in 0..4 {
                    dst[i] = src[i] + dst[i] * k;
                }
            }
        }
    }
}

fn edge(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filled_rect_and_text_become_pixels() {
        let mut snap = Snapshot::new(egui::Context::default());
        let canvas = snap.render((200, 100), 1.0, Color32::BLACK, |ui| {
            ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(50.0, 30.0)), 0.0, Color32::RED);
            ui.painter().text(egui::pos2(100.0, 60.0), egui::Align2::LEFT_TOP, "Abc", egui::FontId::proportional(20.0), Color32::WHITE);
        });
        let px = |x: u32, y: u32| canvas.rgba[(y * canvas.width + x) as usize];
        assert!(px(30, 25)[0] > 0.95 && px(30, 25)[1] < 0.05, "rectangle rouge");
        assert!(px(5, 5)[0] < 0.05, "fond noir");
        // Du texte blanc a été dessiné dans sa zone.
        let lit = (100..160).flat_map(|x| (60..85).map(move |y| (x, y))).filter(|&(x, y)| px(x, y)[1] > 0.5).count();
        assert!(lit > 20, "{lit} pixels de texte");

        // Deuxième image avec le même contexte : egui ne renvoie pas l'atlas
        // des polices, le texte doit pourtant toujours apparaître.
        let again = snap.render((200, 100), 1.0, Color32::BLACK, |ui| {
            ui.painter().text(egui::pos2(100.0, 60.0), egui::Align2::LEFT_TOP, "Abc", egui::FontId::proportional(20.0), Color32::WHITE);
        });
        let lit = (100..160)
            .flat_map(|x| (60..85).map(move |y| (x, y)))
            .filter(|&(x, y)| again.rgba[(y * again.width + x) as usize][1] > 0.5)
            .count();
        assert!(lit > 20, "seconde image : {lit} pixels de texte");
    }
}
