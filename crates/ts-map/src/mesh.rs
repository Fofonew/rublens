//! An SVG map turned into triangles.
//!
//! usvg resolves the styles, the references and the transforms; lyon cuts the
//! shapes into triangles. This is done once per map: showing it afterwards
//! costs one draw call, whatever the zoom, and it stays sharp.

use crate::MapError;
use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, LineCap, LineJoin, StrokeOptions, StrokeTessellator, StrokeVertex,
    VertexBuffers,
};
use std::collections::HashMap;
use std::ops::Range;
use usvg::tiny_skia_path::{self, PathSegment, Transform};
use usvg::{Group, Node, Paint};

/// Largest accepted image: far above the real ones (0.3 MB).
const MAX_SVG_BYTES: usize = 16 * 1024 * 1024;
/// Distance between a curve and its straight pieces, in map units (about a
/// meter): invisible at the largest zoom.
const TOLERANCE: f32 = 0.06;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[repr(C)]
pub struct Vertex {
    pub pos: [f32; 2],
    /// Premultiplied RGBA.
    pub color: [u8; 4],
}

#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub size: [f32; 2],
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Triangles of each floor (SVG group), in drawing order.
    pub groups: Vec<(String, Range<u32>)>,
}

impl Mesh {
    pub fn group(&self, id: &str) -> Option<Range<u32>> {
        self.groups.iter().find(|(g, _)| g == id).map(|(_, r)| r.clone())
    }

    /// Reads an SVG map. The groups directly under the root are its floors; a
    /// group marked `data-keep-with-group` is part of the floor it names.
    pub fn from_svg(svg: &str) -> Result<Mesh, MapError> {
        if svg.len() > MAX_SVG_BYTES {
            return Err(MapError::Svg(format!("{} bytes", svg.len())));
        }
        let kept_with = kept_with(svg)?;
        let tree =
            usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).map_err(|e| MapError::Svg(e.to_string()))?;
        let mut builder = Builder::default();
        let mut groups: Vec<(String, Vec<u32>)> = Vec::new();
        for (id, node, opacity) in floors(tree.root(), 1.0) {
            let id = kept_with.get(id).map_or(id, String::as_str);
            builder.node(node, opacity);
            let triangles = std::mem::take(&mut builder.buffers.indices);
            match groups.iter_mut().find(|(g, _)| g == id) {
                Some((_, all)) => all.extend(triangles),
                None => groups.push((id.to_owned(), triangles)),
            }
        }
        let mut mesh = Mesh {
            size: [tree.size().width(), tree.size().height()],
            vertices: builder.buffers.vertices,
            indices: Vec::with_capacity(groups.iter().map(|(_, t)| t.len()).sum()),
            groups: Vec::new(),
        };
        for (id, triangles) in groups {
            let start = mesh.indices.len() as u32;
            mesh.indices.extend(triangles);
            mesh.groups.push((id, start..mesh.indices.len() as u32));
        }
        if mesh.indices.is_empty() {
            return Err(MapError::Svg("nothing to draw".into()));
        }
        mesh.vertices.shrink_to_fit();
        Ok(mesh)
    }
}

/// Group → floor it belongs to.
fn kept_with(svg: &str) -> Result<HashMap<String, String>, MapError> {
    let doc = usvg::roxmltree::Document::parse(svg).map_err(|e| MapError::Svg(e.to_string()))?;
    Ok(doc
        .root_element()
        .children()
        .filter_map(|n| Some((n.attribute("id")?.to_owned(), n.attribute("data-keep-with-group")?.to_owned())))
        .collect())
}

/// Named nodes closest to the root: usvg may wrap them in unnamed groups.
fn floors(root: &Group, opacity: f32) -> Vec<(&str, &Node, f32)> {
    let mut found = Vec::new();
    for node in root.children() {
        match node {
            Node::Group(g) if g.id().is_empty() => found.extend(floors(g, opacity * g.opacity().get())),
            _ if !node.id().is_empty() => found.push((node.id(), node, opacity)),
            _ => {}
        }
    }
    found
}

#[derive(Default)]
struct Builder {
    buffers: VertexBuffers<Vertex, u32>,
    fill: FillTessellator,
    stroke: StrokeTessellator,
}

impl Builder {
    fn node(&mut self, node: &Node, opacity: f32) {
        match node {
            Node::Group(g) => {
                for child in g.children() {
                    self.node(child, opacity * g.opacity().get());
                }
            }
            Node::Path(p) if p.is_visible() => self.path(p, opacity),
            _ => {}
        }
    }

    fn path(&mut self, p: &usvg::Path, opacity: f32) {
        let transform = p.abs_transform();
        if let Some(fill) = p.fill()
            && let Some(color) = color(fill.paint(), opacity * fill.opacity().get())
            && let Some(path) = p.data().clone().transform(transform)
        {
            let rule = match fill.rule() {
                usvg::FillRule::NonZero => FillRule::NonZero,
                usvg::FillRule::EvenOdd => FillRule::EvenOdd,
            };
            let options = FillOptions::tolerance(TOLERANCE).with_fill_rule(rule);
            let mut out = BuffersBuilder::new(&mut self.buffers, |v: FillVertex| Vertex { pos: v.position().to_array(), color });
            if let Err(e) = self.fill.tessellate_path(&to_lyon(&path), &options, &mut out) {
                tracing::debug!("shape {} left out: {e}", p.id());
            }
        }
        if let Some(stroke) = p.stroke()
            && let Some(color) = color(stroke.paint(), opacity * stroke.opacity().get())
        {
            let scale = mean_scale(transform);
            let dashed = stroke
                .dasharray()
                .and_then(|d| tiny_skia_path::StrokeDash::new(d.to_vec(), stroke.dashoffset()))
                .and_then(|d| p.data().dash(&d, scale));
            let Some(path) = dashed.unwrap_or_else(|| p.data().clone()).transform(transform) else { return };
            let cap = match stroke.linecap() {
                usvg::LineCap::Butt => LineCap::Butt,
                usvg::LineCap::Round => LineCap::Round,
                usvg::LineCap::Square => LineCap::Square,
            };
            let join = match stroke.linejoin() {
                usvg::LineJoin::Round => LineJoin::Round,
                usvg::LineJoin::Bevel => LineJoin::Bevel,
                usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => LineJoin::Miter,
            };
            let options = StrokeOptions::tolerance(TOLERANCE)
                .with_line_width(stroke.width().get() * scale)
                .with_line_cap(cap)
                .with_line_join(join)
                .with_miter_limit(stroke.miterlimit().get().max(1.0));
            let mut out = BuffersBuilder::new(&mut self.buffers, |v: StrokeVertex| Vertex { pos: v.position().to_array(), color });
            if let Err(e) = self.stroke.tessellate_path(&to_lyon(&path), &options, &mut out) {
                tracing::debug!("line {} left out: {e}", p.id());
            }
        }
    }
}

fn mean_scale(t: Transform) -> f32 {
    (t.sx * t.sy - t.kx * t.ky).abs().sqrt()
}

/// Premultiplied color. The few gradients of the maps are thin details: their
/// first color stands for them.
fn color(paint: &Paint, opacity: f32) -> Option<[u8; 4]> {
    let (c, a) = match paint {
        Paint::Color(c) => (*c, opacity),
        Paint::LinearGradient(g) => g.stops().first().map(|s| (s.color(), opacity * s.opacity().get()))?,
        Paint::RadialGradient(g) => g.stops().first().map(|s| (s.color(), opacity * s.opacity().get()))?,
        Paint::Pattern(_) => return None,
    };
    let a = a.clamp(0.0, 1.0);
    let k = |v: u8| (f32::from(v) * a).round() as u8;
    (a > 0.0).then(|| [k(c.red), k(c.green), k(c.blue), (a * 255.0).round() as u8])
}

fn to_lyon(path: &tiny_skia_path::Path) -> Path {
    let mut b = Path::builder();
    let mut open = false;
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                if open {
                    b.end(false);
                }
                b.begin(point(p.x, p.y));
                open = true;
            }
            PathSegment::LineTo(p) => {
                b.line_to(point(p.x, p.y));
            }
            PathSegment::QuadTo(c, p) => {
                b.quadratic_bezier_to(point(c.x, c.y), point(p.x, p.y));
            }
            PathSegment::CubicTo(c1, c2, p) => {
                b.cubic_bezier_to(point(c1.x, c1.y), point(c2.x, c2.y), point(p.x, p.y));
            }
            PathSegment::Close => {
                if open {
                    b.end(true);
                }
                open = false;
            }
        }
    }
    if open {
        b.end(false);
    }
    b.build()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 100 50">
      <style>.a{fill:#ff0000} .b{fill:none;stroke:#00ff00;stroke-width:2}</style>
      <defs><g id="stair"><path d="M0 0h2v2h-2z"/></g></defs>
      <g id="Ground"><path class="a" d="M0 0h100v50h-100z"/><path class="b" d="M0 10h50"/></g>
      <g id="First" data-keep-with-group="Ground" class="a"><use xlink:href="#stair" x="10" y="10"/></g>
      <g id="Second" opacity=".5"><path class="a" d="M10 10h10v10h-10z"/></g>
    </svg>"##;

    #[test]
    fn floors_become_groups_of_colored_triangles() {
        let m = Mesh::from_svg(SVG).unwrap();
        assert_eq!(m.size, [100.0, 50.0]);
        assert_eq!(m.groups.iter().map(|(g, _)| g.as_str()).collect::<Vec<_>>(), ["Ground", "Second"], "First is part of Ground");
        let ground = m.group("Ground").unwrap();
        assert_eq!(ground.len(), 3 * (2 + 2 + 2), "background, line and stair");
        let colors: Vec<_> = m.indices[ground.start as usize..ground.end as usize].iter().map(|&i| m.vertices[i as usize].color).collect();
        assert_eq!(colors[0], [255, 0, 0, 255]);
        assert_eq!(colors[6], [0, 255, 0, 255]);
        let second = m.group("Second").unwrap();
        assert_eq!(m.vertices[m.indices[second.start as usize] as usize].color, [128, 0, 0, 128], "premultiplied");
        assert_eq!(second.end as usize, m.indices.len());
    }

    #[test]
    fn a_broken_image_is_an_error() {
        assert!(Mesh::from_svg("<html>404</html>").is_err());
        assert!(Mesh::from_svg("").is_err());
    }
}
