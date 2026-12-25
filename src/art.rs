//! Loads Rho's head, paws and flame straight out of the prototype SVG, so edits to the
//! drawing show up in the cursor. Only the body is procedural (see `rig`).

use resvg::tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, Path, Point, RadialGradient, Shader, SpreadMode, Stroke, Transform,
};
use resvg::usvg;
use std::collections::HashMap;
use std::rc::Rc;

pub const SVG: &str = include_str!("../rho-prototype.svg");

#[derive(Clone)]
pub enum Ink {
    Fill(FillRule),
    Line(Stroke),
}

/// One painted path, in prototype coordinates.
#[derive(Clone)]
pub struct Shape {
    pub id: String,
    pub path: Rc<Path>,
    pub paint: Paint<'static>,
    pub ink: Ink,
}

pub struct Art {
    /// Shapes in paint order, keyed by the id of the top-level element that holds them.
    parts: HashMap<String, Vec<Shape>>,
}

impl Art {
    pub fn load() -> Art {
        let tree = usvg::Tree::from_str(SVG, &usvg::Options::default(), &usvg::Resolvers::default()).expect("rho-prototype.svg is valid");
        // The viewBox maps to a 2x page; undo that so everything stays in prototype units.
        let undo = Transform::from_row(0.5, 0.0, 0.0, 0.5, 88.0, 16.0);
        let mut art = Art { parts: HashMap::new() };
        art.walk(tree.root(), None, undo);
        art
    }

    fn walk(&mut self, g: &usvg::Group, part: Option<&str>, undo: Transform) {
        const PARTS: [&str; 7] = ["tail-flame", "far-horn", "face", "near-horn", "golden-flame-ornament", "far-paw", "near-paw"];
        for node in g.children() {
            match node {
                usvg::Node::Group(sub) => {
                    let known = PARTS.iter().copied().find(|p| *p == sub.id()).or((sub.id() == "sparks").then_some("sparks"));
                    self.walk(sub, known.or(part), undo);
                }
                usvg::Node::Path(p) => {
                    // The mane is three loose paths at the top level.
                    let part = part.unwrap_or(match p.id() {
                        "path35" | "path36" | "path37" => "mane",
                        _ => "other",
                    });
                    let ts = undo.pre_concat(p.abs_transform());
                    let Some(path) = p.data().clone().transform(ts) else { continue };
                    let path = Rc::new(path);
                    // The face outline ends in a throat line that only fits the resting neck, so it
                    // is split off as its own shape, "throat".
                    let split = (p.id() == "path49").then(|| split_last_segment(&path)).flatten();
                    let pieces = match split {
                        Some((face, throat)) => vec![(p.id().to_string(), Rc::new(face)), ("throat".to_string(), Rc::new(throat))],
                        None => vec![(p.id().to_string(), path)],
                    };
                    let out = self.parts.entry(part.to_string()).or_default();
                    let mut push = |paint: &usvg::Paint, opacity: f32, ink: Ink| {
                        if let Some(paint) = convert(paint, opacity, ts) {
                            for (id, path) in &pieces {
                                out.push(Shape { id: id.clone(), path: path.clone(), paint: paint.clone(), ink: ink.clone() });
                            }
                        }
                    };
                    if let Some(f) = p.fill() {
                        let rule = if f.rule() == usvg::FillRule::EvenOdd { FillRule::EvenOdd } else { FillRule::Winding };
                        push(f.paint(), f.opacity().get(), Ink::Fill(rule));
                    }
                    if let Some(s) = p.stroke() {
                        let mut st = s.to_tiny_skia();
                        st.width *= ts.get_scale().0;
                        push(s.paint(), s.opacity().get(), Ink::Line(st));
                    }
                }
                _ => {}
            }
        }
    }

    pub fn part(&self, name: &str) -> &[Shape] {
        self.parts.get(name).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

pub fn solid(rgb: u32, a: f32) -> Paint<'static> {
    let c = |s: u32| ((rgb >> s) & 255) as f32 / 255.0;
    paint(Shader::SolidColor(Color::from_rgba(c(16), c(8), c(0), a.clamp(0.0, 1.0)).unwrap()))
}

pub fn paint(shader: Shader<'static>) -> Paint<'static> {
    Paint { shader, anti_alias: true, ..Paint::default() }
}

fn split_last_segment(p: &Path) -> Option<(Path, Path)> {
    use resvg::tiny_skia::{PathBuilder, PathSegment::*};
    let segs: Vec<_> = p.segments().collect();
    let end = |s: &_| match *s {
        MoveTo(a) | LineTo(a) | QuadTo(_, a) | CubicTo(_, _, a) => Some(a),
        Close => None,
    };
    let add = |pb: &mut PathBuilder, s: &_| match *s {
        MoveTo(a) => pb.move_to(a.x, a.y),
        LineTo(a) => pb.line_to(a.x, a.y),
        QuadTo(a, b) => pb.quad_to(a.x, a.y, b.x, b.y),
        CubicTo(a, b, c) => pb.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y),
        Close => pb.close(),
    };
    let (last, rest) = segs.split_last()?;
    let from = end(rest.last()?)?;
    let (mut a, mut b) = (PathBuilder::new(), PathBuilder::new());
    rest.iter().for_each(|s| add(&mut a, s));
    b.move_to(from.x, from.y);
    add(&mut b, last);
    Some((a.finish()?, b.finish()?))
}

fn convert(p: &usvg::Paint, opacity: f32, ts: Transform) -> Option<Paint<'static>> {
    let stops = |s: &[usvg::Stop]| -> Vec<GradientStop> {
        s.iter()
            .map(|s| {
                let c = s.color();
                let a = s.opacity().get() * opacity;
                GradientStop::new(s.offset().get(), Color::from_rgba(c.red as f32 / 255.0, c.green as f32 / 255.0, c.blue as f32 / 255.0, a).unwrap())
            })
            .collect()
    };
    let shader = match p {
        usvg::Paint::Color(c) => Shader::SolidColor(Color::from_rgba(c.red as f32 / 255.0, c.green as f32 / 255.0, c.blue as f32 / 255.0, opacity)?),
        usvg::Paint::LinearGradient(g) => LinearGradient::new(
            Point::from_xy(g.x1(), g.y1()),
            Point::from_xy(g.x2(), g.y2()),
            stops(g.stops()),
            SpreadMode::Pad,
            ts.pre_concat(g.transform()),
        )?,
        usvg::Paint::RadialGradient(g) => RadialGradient::new(
            Point::from_xy(g.fx(), g.fy()),
            g.fr().get(),
            Point::from_xy(g.cx(), g.cy()),
            g.r().get(),
            stops(g.stops()),
            SpreadMode::Pad,
            ts.pre_concat(g.transform()),
        )?,
        usvg::Paint::Pattern(_) => return None,
    };
    Some(paint(shader))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_part_is_found_where_the_prototype_puts_it() {
        let art = Art::load();
        for (p, n) in [("mane", 3), ("far-horn", 3), ("face", 9), ("near-horn", 4), ("golden-flame-ornament", 5), ("near-paw", 3), ("far-paw", 3), ("tail-flame", 4), ("sparks", 3)] {
            assert!(art.part(p).len() >= n, "{p}: {}", art.part(p).len());
        }
        let eye = art.part("face").iter().find(|s| s.id == "ellipse50").unwrap().path.bounds();
        assert!((eye.left() + eye.right() - 2.0 * 381.2).abs() < 2.0 && (eye.top() + eye.bottom() - 2.0 * 162.2).abs() < 2.0, "{eye:?}");
    }
}
